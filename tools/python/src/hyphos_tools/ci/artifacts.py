# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Transport Required Declared Job Artifacts"""

# === Imports === #

# Standard Library Imports
import argparse
import glob
import json
import os
import tarfile
from compression.zstd import CompressionParameter
from pathlib import Path, PurePosixPath

# Third Party Imports
# Local Imports
from ..build.paths import target

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #


def pack(directory: Path, archive: Path, patterns: list[str], profile: str, native: str) -> None:
    root = directory.resolve()
    owned = root / "target"
    if not archive.resolve().is_relative_to(owned / "ci"):
        raise ValueError("artifact archive escapes its owned transport directory")
    selected: set[str] = set()
    for pattern in patterns:
        pattern = pattern.replace("{profile}", profile).replace("{target}", native)
        if not pattern.startswith("target/") or any(part in (".", "..") for part in pattern.split("/")) or "\\" in pattern:
            raise ValueError("unsafe artifact path")
        matches = glob.glob(pattern.rstrip("/"), root_dir=root, recursive=True)
        if not matches:
            raise ValueError(f"required artifact output is missing: {pattern}")
        for name in matches:
            path = root / name
            if not path.resolve().is_relative_to(owned):
                raise ValueError("artifact path escapes the repository")
            for child in [path] if path.is_file() else [path, *path.rglob("*")]:
                if child.is_symlink() and not child.resolve().is_relative_to(owned):
                    raise ValueError("artifact link escapes the repository")
            selected.add(Path(name).as_posix())
    if not selected:
        raise ValueError("artifact has no required outputs")
    archive.parent.mkdir(parents=True, exist_ok=True)
    # Every Core Compresses; Level Three Is The zstd Default.
    options: dict[int, int] = {CompressionParameter.compression_level: 3, CompressionParameter.nb_workers: os.cpu_count() or 1}
    with tarfile.open(archive, "w:zst", options=options) as output:
        for name in sorted(selected):
            output.add(root / name, name)


def extract(directory: Path, archive: Path) -> None:
    root = directory.resolve()
    if not archive.resolve().is_relative_to(root / "target/ci"):
        raise ValueError("artifact archive escapes its owned transport directory")
    with tarfile.open(archive, "r:zst") as source:
        source.extractall(root, filter=_member)
    archive.unlink()


def main() -> None:
    parser = argparse.ArgumentParser(description="Transport Declared Job Artifacts")
    parser.add_argument("operation", choices=("pack", "extract"))
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--paths")
    parser.add_argument("--profile", choices=("dev", "release"), default="dev")
    parser.add_argument("--target", choices=("native", "any"), default="native")
    options = parser.parse_args()
    if options.operation == "pack":
        patterns = json.loads(bytes.fromhex(options.paths).decode())
        pack(
            Path.cwd(),
            options.archive,
            patterns,
            options.profile,
            "any" if options.target == "any" else target(),
        )
    else:
        extract(Path.cwd(), options.archive)


# === Private Functions === #


def _member(member: tarfile.TarInfo, destination: str) -> tarfile.TarInfo:
    root = Path(destination).resolve()
    owned = root / "target"
    name = PurePosixPath(member.name)
    if name.is_absolute() or not name.parts or name.parts[0] != "target" or any(part == ".." for part in name.parts) or "\\" in member.name:
        raise ValueError("artifact member escapes target outputs")
    if not (root / member.name).resolve().is_relative_to(owned):
        raise ValueError("artifact member escapes target outputs")
    if member.issym() or member.islnk():
        link = PurePosixPath(member.linkname)
        origin = root / member.name if member.issym() else root / "anchor"
        resolved = origin.parent / member.linkname
        if link.is_absolute() or "\\" in member.linkname or not resolved.resolve().is_relative_to(owned):
            raise ValueError("artifact link escapes target outputs")
    result = tarfile.data_filter(member, destination)
    if result is None:
        raise ValueError("artifact contains a disallowed member")
    return result


# === Entry Point === #

if __name__ == "__main__":
    main()
