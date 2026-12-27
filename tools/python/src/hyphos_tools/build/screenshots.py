# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Draw The Example Nodes' Screens Into docs/screenshots."""

# === Imports === #

# Standard Library Imports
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

# === Types === #

# === Classes === #

# === Public Functions === #


def draw(directory: Path) -> None:
    """Replace The Pictures With What The Current Code Draws; Pictures It No Longer Draws Disappear."""
    with temporary.directory() as staging:
        status = cargo.focused(directory, "run", ["--locked", "--package", "hyphos-screenshots", "--", str(staging)])
        if status:
            raise policy.ToolError(f"drawing the screenshots failed with exit code {status}")
        paths.replace(directory, staging, directory / OUTPUT, origin=staging)


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    draw(ROOT)
