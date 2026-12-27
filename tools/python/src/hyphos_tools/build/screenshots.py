# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Draw The Example Nodes' Screens And The hyphos Command Into docs/screenshots."""

# === Imports === #

# Standard Library Imports
import argparse
import json
import re
import struct
import sys
from datetime import UTC, datetime
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy, temporary
from . import cargo, paths

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[5]
OUTPUT = "docs/screenshots"
MANIFEST = "manifest.json"
THEMES = ("light", "dark")

# === Types === #

# === Classes === #

# === Public Functions === #


def draw(directory: Path) -> None:
    """Replace The Pictures With What The Current Code Draws; A Failure Leaves The Committed Set Alone."""
    revision = policy.execute(directory, ["git", "rev-parse", "HEAD"], capture=True).strip()
    with temporary.directory() as staging:
        # The drawing runs the `hyphos` command built beside it, and `cargo run` builds only its own package.
        status = cargo.focused(directory, "build", ["--locked", "--package", "hyphos-cli"]) or cargo.focused(
            directory, "run", ["--locked", "--package", "hyphos-screenshots", "--", str(staging)]
        )
        if status:
            raise policy.ToolError(f"drawing the screenshots failed with exit code {status}")
        captured = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
        entries = [{**entry, "revision": revision, "captured_at": captured} for entry in pictures(staging)]
        if not entries:
            raise policy.ToolError("no screenshots were drawn")
        policy.write_json(staging / MANIFEST, entries)
        paths.replace(directory, staging, directory / OUTPUT, origin=staging)


def pictures(folder: Path) -> list[dict]:
    """The Scene, Theme And Pixel Size Of Every Picture, From Its Name And PNG Header."""
    result = []
    for path in sorted(folder.glob("*.png")):
        scene, _, theme = path.stem.rpartition("-")
        header = path.read_bytes()[:24]
        if not scene or theme not in THEMES or len(header) < 24 or not header.startswith(b"\x89PNG\r\n\x1a\n"):
            raise policy.ToolError(f"not a <scene>-<light|dark>.png picture: {path.name}")
        width, height = struct.unpack(">II", header[16:24])
        result.append({"scene": scene, "theme": theme, "image": path.name, "size": {"width": width, "height": height}})
    return result


def check(directory: Path) -> None:
    """Require The Committed Pictures And Their Manifest To Describe The Same Set."""
    folder = directory / OUTPUT
    entries = json.loads((folder / MANIFEST).read_text(encoding="utf-8"))
    listed = []
    for entry in entries:
        revision, captured = entry.pop("revision"), datetime.fromisoformat(entry.pop("captured_at"))
        if re.fullmatch(r"[0-9a-f]{40}", revision) is None or captured.tzinfo is None:
            raise policy.ToolError(f"{OUTPUT}/{MANIFEST} needs full revisions and capture times with a time zone")
        listed.append(entry)
    if not listed or listed != pictures(folder):
        raise policy.ToolError(f"{OUTPUT} differs from its {MANIFEST}; run mise run screenshots")


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="Check The Committed Set Instead Of Drawing It")
    options = parser.parse_args(arguments)
    try:
        (check if options.check else draw)(ROOT)
    except (policy.ToolError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"screenshots: {error}", file=sys.stderr)
        return 1
    return 0


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(main())
