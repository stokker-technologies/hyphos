# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Assemble CLI, Firmware And Wheel Packages From The Selected Build."""

# === Imports === #

# Standard Library Imports
import argparse
import io
import os
import platform
import re
import stat
import subprocess
import sys
import tarfile
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

# Third Party Imports
# Local Imports
from .. import policy, temporary
from ..build import paths
from ..process import spawn_flags
from . import changelog

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[5]

# === Types === #

# === Classes === #

# === Public Functions === #


def wheel_inventory(names: list[str], targets: list[str], version: str | None = None) -> dict[str, str]:
    """Require Exactly One Stable-ABI Wheel Per Target At One Shared Version."""
    wheels = [name for name in names if name.endswith(".whl")]
    if len(wheels) != len(targets):
        raise ValueError("run the matching Product Builds to produce exactly one wheel per target")
    if version is None:
        version = wheels[0].split("-")[1] if wheels and "-" in wheels[0] else ""
    platform_tags = {
        "linux-x86_64": r"manylinux_2_[0-9]+_x86_64(?:\.manylinux2014_x86_64)?",
        "windows-x86_64": "win_amd64",
    }
    result = {}
    for selected in targets:
        pattern = rf"hyphos-{re.escape(version)}-cp310-abi3-{platform_tags[selected]}\.whl"
        matches = [name for name in wheels if re.fullmatch(pattern, name)]
        if len(matches) != 1:
            raise ValueError(f"rebuild the Python wheel for {selected} with CPython 3.10+ ABI3 and a portable platform tag")
        result[selected] = matches[0]
    return result


def wheel(directory: Path, selected: str, version: str) -> Path:
    """Resolve The Matching Build's Wheel Using The Shared Inventory Contract."""
    inventory = wheel_inventory([path.name for path in directory.glob("*.whl")], [selected], version)
    source = directory / inventory[selected]
    if source.is_symlink():
        raise ValueError(f"rebuild the Python wheel as a regular file: {source}")
    return source


def definitions(directory: Path, target: str, version: str | None = None) -> list[dict]:
    """Resolve Declared Products, Named With The Project's Version Unless Another Is Given."""
    config = policy.config(directory)
    version = version or config.get("version", {}).get("value")
    result = []
    for item in config.get("package", {}).get("executables", []):
        triple = item["targets"].get(target)
        if triple is None:
            continue
        if not version or not re.fullmatch(r"[a-zA-Z0-9_.-]+", version):
            raise policy.ToolError("executable packages require version.value")
        extension = ".exe" if "-windows-" in triple else ""
        archive = ".zip" if extension else ".tar.gz"
        name = f"{item['name']}-{version}-{triple}{archive}"
        result.append({**item, "language": "rust", "output": name, "triple": triple, "binary": item["command"] + extension})
    names = [item["output"].casefold() for item in result]
    if len(names) != len(set(names)):
        raise policy.ToolError("package output names collide")
    for item in result:
        name = item["output"]
        if re.fullmatch(r"[A-Za-z0-9_.-]+", name) is None or name in {".", "..", "SHA256SUMS", "platform.json"}:
            raise policy.ToolError("unsafe or reserved package output name")
    return result


def packaged(directory: Path, profile: str, target: str, version: str) -> list[dict]:
    """The Shipped Tools As Packaged, With Their Names In A Release Of This Version."""
    root = paths.output(directory, "package", profile, target)
    return [
        {
            "target": target,
            "path": (root / item["language"] / item["output"]).relative_to(directory).as_posix(),
            "name": published["output"],
        }
        for item, published in zip(definitions(directory, target), definitions(directory, target, version), strict=True)
        if item["release"]
    ]


def binary_bytes(source: Path, name: str) -> bytes:
    """Read Only The Declared Root Binary, Without Extracting Archive Paths."""
    if source.name.endswith(".zip"):
        with ZipFile(source) as archive:
            matches = [entry for entry in archive.infolist() if entry.filename == name]
            if len(matches) != 1 or matches[0].is_dir():
                raise policy.ToolError("tool archive must contain one declared binary")
            return archive.read(matches[0])
    with tarfile.open(source, "r:gz") as archive:
        matches = [entry for entry in archive.getmembers() if entry.name == name]
        if len(matches) != 1 or not matches[0].isfile() or not matches[0].mode & 0o111:
            raise policy.ToolError("tool archive must contain one executable regular binary")
        stream = archive.extractfile(matches[0])
        if stream is None:
            raise policy.ToolError("tool archive binary has no file content")
        try:
            return stream.read()
        finally:
            stream.close()


def verify(directory: Path, profile: str, target: str, root: Path | None = None, version: str | None = None) -> None:
    """Execute Packaged Native Bytes, Or Those Staged In root Under version, In An Isolated Installation Directory."""
    for item in definitions(directory, target, version):
        # Staged release downloads hold only the executables that ship.
        if root is not None and not item["release"]:
            continue
        source = (root / item["output"]) if root else paths.output(directory, "package", profile, target) / "rust" / item["output"]
        if not source.is_file() or source.is_symlink():
            raise policy.ToolError("missing packaged executable")
        with temporary.directory() as install:
            executable = install / item["binary"]
            executable.write_bytes(binary_bytes(source, item["binary"]))
            executable.chmod(0o755)
            subprocess.run(
                [str(executable), *item["verify"]],
                stdin=sys.stdin,
                stdout=sys.stdout,
                stderr=sys.stderr,
                creationflags=spawn_flags(),
                cwd=install,
                check=True,
            )


def installed(directory: Path, settings: dict, root: Path, target: str, version: str) -> None:
    """Install Every Shipped Executable Through mise From The Published Assets And Compare Its Exact Bytes."""
    release = settings["tag"].removeprefix("v")
    environment = {name: value for name, value in os.environ.items() if name != "MISE_ENABLE_TOOLS"}
    for item in definitions(directory, target, version):
        if not item["release"]:
            continue
        tool = f"github:{settings['repository']}[asset_pattern={item['output']},bin={item['binary']}]@{release}"
        with temporary.directory() as install:
            subprocess.run(
                ["mise", "install-into", tool, str(install)],
                stdin=sys.stdin,
                stdout=sys.stdout,
                stderr=sys.stderr,
                creationflags=spawn_flags(),
                cwd=install.parent,
                env=environment,
                check=True,
            )
            matches = list(install.rglob(item["binary"]))
            if len(matches) != 1 or not matches[0].is_file():
                raise policy.ToolError("mise did not install the declared executable")
            if matches[0].read_bytes() != binary_bytes(root / item["output"], item["binary"]):
                raise policy.ToolError("mise did not install the exact published asset")
            subprocess.run(
                [str(matches[0]), *item["verify"]],
                stdin=sys.stdin,
                stdout=sys.stdout,
                stderr=sys.stderr,
                creationflags=spawn_flags(),
                cwd=install,
                check=True,
            )


def archive_executable(source: Path, binary: str, output: Path) -> None:
    """Archive One Executable With Its License, README And Release Notes, The Layout Dokime And Harmos Ship."""
    version = policy.config(ROOT)["version"]["value"]
    contents = [
        (source.read_bytes(), binary, 0o755),
        ((ROOT / "LICENSE").read_bytes(), "LICENSE", 0o644),
        ((ROOT / "README.md").read_bytes(), "README.md", 0o644),
        (changelog.notes(ROOT, "v" + version).encode(), "CHANGELOG.md", 0o644),
    ]
    if output.name.endswith(".zip"):
        with ZipFile(output, "x") as archive:
            for data, name, mode in contents:
                info = ZipInfo(name)
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | mode) << 16
                info.compress_type = ZIP_DEFLATED
                archive.writestr(info, data)
        return
    with tarfile.open(output, "x:gz") as archive:
        for data, name, mode in contents:
            info = tarfile.TarInfo(name)
            info.size = len(data)
            info.mode = mode
            archive.addfile(info, io.BytesIO(data))


def protocol_version() -> int:
    """The Wire Protocol Version The Firmware Speaks, Read From Its Single Definition."""
    source = (ROOT / "crates/common/hyphos-protocol/src/wire.rs").read_text(encoding="utf-8")
    match = re.search(r"pub const PROTOCOL_VERSION: u8 = ([0-9]+);", source)
    if match is None:
        raise policy.ToolError("the wire protocol version is not declared in hyphos-protocol")
    return int(match[1])


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--profile", choices=("dev", "release"), default="dev")
    parser.add_argument("--language", choices=("rust", "python"), required=True)
    parser.add_argument("--firmware-converter")
    options = parser.parse_args()
    product = paths.output(ROOT, "build", options.profile)
    destination = paths.output(ROOT, "package", options.profile) / options.language
    if options.language == "python":
        version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
        wheel(product / "python", paths.target(), version)
        paths.replace(ROOT, product / "python", destination)
        return

    with temporary.directory() as staging:
        for item in definitions(ROOT, paths.target()):
            archive_executable(product / "bin" / item["binary"], item["binary"], staging / item["output"])
        if platform.system() == "Linux":
            if not options.firmware_converter:
                raise ValueError("Linux firmware packaging requires the pinned converter selection")
            environment = dict(os.environ)
            environment.pop("MISE_ENABLE_TOOLS", None)
            converter = subprocess.check_output(
                ["mise", "which", "elf2uf2-rs", "--tool", options.firmware_converter],
                env=environment,
                text=True,
                creationflags=spawn_flags(),
            ).strip()
            if not Path(converter).is_file():
                raise ValueError(f"the prepared firmware converter is missing: {options.firmware_converter}")
            firmware = staging / "firmware"
            firmware.mkdir()
            entries: dict[str, bytes] = {}
            entries["LICENSE"] = (ROOT / "LICENSE").read_bytes()
            for node in ("blink", "gateway", "rotator", "sidecar"):
                source = product / "firmware" / f"hyphos-node-{node}"
                image = firmware / f"hyphos-node-{node}.uf2"
                subprocess.run(
                    [converter, str(source), str(image)],
                    creationflags=spawn_flags(),
                    stdin=sys.stdin,
                    stdout=sys.stdout,
                    stderr=sys.stderr,
                    cwd=ROOT,
                    check=True,
                )
                entries[image.name] = image.read_bytes()
                entries[f"debug/{source.name}.elf"] = source.read_bytes()
            entries["README.txt"] = (
                "Hyphos Firmware - Feather RP2040\n\n"
                f"Version: {tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']}\n"
                f"Wire Protocol: {protocol_version()}\n"
                f"Build Profile: {options.profile}\n"
                "Standard Hardware: Feather RP2040 with RFM95 radio and the declared FeatherWing.\n"
                "Gateway: TFT FeatherWing V2. Rotator: Motor FeatherWing. Sidecar: OLED FeatherWing.\n\n"
                "Extract this archive, then select the UF2 matching the board's attached hardware.\n"
                "Hold BOOTSEL while connecting USB, then copy that UF2 to the RPI-RP2 volume.\n"
                "Flash one board at a time. The debug directory holds the matching ELF images.\n"
                "\n"
                "Use host software and firmware from the same revision and wire protocol version.\n"
                "Attach suitable antennas before powering radio firmware. Read the board safety guide:\n"
                "https://github.com/stokker-technologies/hyphos/blob/dev/"
                "docs/explanation/hardware-safety.md\n"
            ).encode()
            packaged = ZipFile(firmware / "hyphos-firmware-feather-rp2040.zip", "w")
            try:
                for name, content in sorted(entries.items()):
                    info = ZipInfo(name)
                    info.create_system = 3
                    info.external_attr = 0o100644 << 16
                    info.compress_type = ZIP_DEFLATED
                    packaged.writestr(info, content)
            finally:
                packaged.close()
        paths.replace(ROOT, staging, destination, origin=staging)


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    main()
