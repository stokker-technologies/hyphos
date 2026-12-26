# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Generate Locked Source Inventories And License Notices For Release Downloads"""

# === Imports === #

# Standard Library Imports
import hashlib
import io
import json
import shutil
import stat
import tarfile
import zipfile
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy, temporary

# Type Checking Imports

# === Public Exports === #

# === Constants === #

NOTICES = ("NOTICE", "THIRD-PARTY-NOTICES")

# === Types === #

# === Classes === #

# === Public Functions === #


def generate(directory: Path, product: str, triples: list[str], output: Path) -> None:
    """Inventory Cargo's Locked Graph For Each Shipped ABI And Collect Every Selected Package's License Text."""
    selected_packages: dict[str, dict] = {}
    for abi in triples:
        command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", abi]
        metadata = json.loads(policy.execute(directory, command, capture=True))
        nodes = metadata["resolve"]["nodes"]
        selected = {node["id"] for node in nodes}
        references = {
            item["id"]: f"cargo:{item['name']}@{item['version']}:"
            + hashlib.sha256((item.get("source") or "workspace").encode()).hexdigest()[:12]
            for item in metadata["packages"]
            if item["id"] in selected
        }
        components = []
        for item in sorted(metadata["packages"], key=lambda entry: entry["id"]):
            if item["id"] not in selected:
                continue
            selected_packages.setdefault(item["id"], item)
            component = {"type": "library", "bom-ref": references[item["id"]], "name": item["name"], "version": item["version"]}
            if (item.get("source") or "").startswith("registry+"):
                component["purl"] = f"pkg:cargo/{item['name']}@{item['version']}"
            if item.get("license"):
                component["licenses"] = [{"expression": item["license"]}]
            components.append(component)
        document = {
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "version": 1,
            "metadata": {
                "component": {
                    "type": "application",
                    "name": product,
                    "properties": [
                        {
                            "name": f"{product}:inventory-scope",
                            "value": f"Conservative locked Cargo source graph for {abi}; includes build and development dependencies",
                        }
                    ],
                }
            },
            "components": components,
            "dependencies": [
                {"ref": references[node["id"]], "dependsOn": [references[dependency] for dependency in node["dependencies"]]}
                for node in nodes
            ],
        }
        policy.write_json(output / "crates" / abi / "workspace.cdx.json", document)
    notices = ["Rust Locked Dependency Notices (Including Build and Development Tools)"]
    for item in sorted(selected_packages.values(), key=lambda entry: (entry["name"], entry["version"])):
        if not (item.get("source") or "").startswith("registry+"):
            continue
        notices.extend([f"{item['name']} {item['version']}", item.get("license") or "See Package License"])
        root = Path(item["manifest_path"]).parent
        sources = {
            path for path in root.iterdir() if path.is_file() and path.name.lower().startswith(("license", "licence", "notice", "copying"))
        }
        if item.get("license_file"):
            sources.add(root / item["license_file"])
        notices.extend(source.read_text(encoding="utf-8", errors="replace") for source in sorted(sources))
    (output / "NOTICE").write_text((directory / "LICENSE").read_text(encoding="utf-8"), encoding="utf-8", newline="\n")
    (output / "THIRD-PARTY-NOTICES").write_text("\n\n".join(notices) + "\n", encoding="utf-8", newline="\n")


def package(source: Path, destination: Path) -> None:
    """Archive The Generated Notices And Inventories Under Their Relative Paths."""
    with zipfile.ZipFile(destination, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(source.rglob("*")):
            if path.is_file():
                _write(archive, path.relative_to(source).as_posix(), path.read_bytes(), 0o644)


def archive(notices: Path, source: Path) -> None:
    """Add The Notices To A Download Archive Before Release Hashing, Preserving Every Other Member And Mode."""
    contents = {name: (notices / name).read_bytes() for name in NOTICES}
    with temporary.directory() as scratch:
        result = scratch / source.name
        if source.name.endswith(".zip"):
            with zipfile.ZipFile(source) as original, zipfile.ZipFile(result, "w", compression=zipfile.ZIP_DEFLATED) as output:
                for entry in original.infolist():
                    if entry.filename not in contents:
                        output.writestr(entry, original.read(entry))
                for name, data in contents.items():
                    _write(output, name, data, 0o644)
        elif source.name.endswith(".tar.gz"):
            with tarfile.open(source, "r:gz") as original, tarfile.open(result, "w:gz") as output:
                for entry in original.getmembers():
                    if entry.name in contents:
                        continue
                    stream = original.extractfile(entry) if entry.isfile() else None
                    try:
                        output.addfile(entry, stream)
                    finally:
                        if stream is not None:
                            stream.close()
                for name, data in contents.items():
                    info = tarfile.TarInfo(name)
                    info.size = len(data)
                    info.mode = 0o644
                    output.addfile(info, io.BytesIO(data))
        else:
            raise policy.ToolError(f"notices can only join ZIP or tar.gz downloads: {source.name}")
        shutil.copyfile(result, source)


# === Private Functions === #


def _write(archive: zipfile.ZipFile, name: str, data: bytes, mode: int) -> None:
    info = zipfile.ZipInfo(name)
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | mode) << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    archive.writestr(info, data)


# === Entry Point === #
