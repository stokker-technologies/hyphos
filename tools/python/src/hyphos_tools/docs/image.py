# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Unpack the Built Documentation Archive into the Site Image's Content"""

# === Imports === #

# Standard Library Imports
import argparse
import json
import shutil
import sys
import zipfile
from pathlib import Path

# Third Party Imports

# Local Imports
from .. import policy
from . import site

# Type Checking Imports

# === Public Exports === #

# === Constants === #

OUTPUT = "target/docs/image"

# === Types === #

# === Classes === #

# === Public Functions === #


def assemble(directory: Path, archive: Path, output: Path, *, release: bool = False) -> dict:
    """Unpack the Archive of This Checkout's Version and Return Its Stamp."""
    source = zipfile.ZipFile(archive)
    try:
        stamp = json.loads(source.read(site.STAMP))
        _current(directory, stamp, release=release)
        if output.exists():
            shutil.rmtree(output)
        output.mkdir(parents=True)
        _extract(source, output)
    finally:
        source.close()
    return stamp


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Assemble the Documentation Site Image")
    parser.add_argument("--release", action="store_true", help="Expect the Current Release Instead of Development")
    options = parser.parse_args(arguments)
    directory = policy.root()
    try:
        archive = policy.inside(directory, f"{site.OUTPUT}/{site.ARCHIVE}")
        if not archive.is_file():
            raise policy.ToolError("Assemble Documentation: Build the Site With mise run docs:build -- --archive")
        output = policy.inside(directory, OUTPUT)
        assemble(directory, archive, output, release=options.release)
        print(output)
    except (policy.ToolError, OSError, ValueError, KeyError, zipfile.BadZipFile) as error:
        print(f"Documentation Image: {error}", file=sys.stderr)
        return 1
    return 0


# === Private Functions === #


def _current(directory: Path, stamp: dict, *, release: bool) -> None:
    """Refuse a Built Entry That Is Not the One This Checkout Describes."""
    expected = site.entry(directory, release=release)
    if release:
        # A Release Publishes the Archive Its Review Built, Whose Revision Is Not the Tag's.
        matches = stamp["version"] == policy.policy(directory, "version")["value"]
    else:
        matches = stamp["revision"] == policy.execute(directory, ["git", "rev-parse", "HEAD"], capture=True).strip()
    if stamp["entry"] != expected or stamp.get("base") != site.BASE or not matches:
        arguments = "--release --archive" if release else "--archive"
        raise policy.ToolError(f"Assemble Documentation: Rebuild the Site With mise run docs:build -- {arguments}")


def _extract(source: zipfile.ZipFile, destination: Path) -> None:
    for member in source.infolist():
        target = (destination / member.filename).resolve()
        if not target.is_relative_to(destination.resolve()) or member.filename.startswith("/") or "\\" in member.filename:
            raise policy.ToolError(f"Assemble Documentation: Unsafe Archive Member {member.filename}")
    source.extractall(destination)


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(main())
