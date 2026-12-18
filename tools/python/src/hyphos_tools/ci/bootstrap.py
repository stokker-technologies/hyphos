# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Install Selected Native CI Prerequisites Before the Tools Package Exists."""

# === Imports === #

# Standard Library Imports
import argparse
import os
import runpy
import shutil
import subprocess
import sys
from pathlib import Path

# Third Party Imports

# Local Imports

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Mise Runs This Before Project Preparation, So Load the Shared Process Policy by Path.
spawn_flags = runpy.run_path(str(Path(__file__).resolve().parents[1] / "process/__init__.py"))["spawn_flags"]

# The Pinned elf2uf2-rs Serial Feature Links Against libudev on Linux.
FIRMWARE_PACKAGES = ("libudev-dev", "pkg-config")

# === Types === #

# === Classes === #

# === Public Functions === #


def packages(selected: list[str]) -> None:
    """Install Debian Packages on Linux; Other Platforms Need None."""
    if not selected or not sys.platform.startswith("linux"):
        return
    if shutil.which("apt-get") is None:
        raise RuntimeError("provide native CI prerequisites through the declared image")
    elevate = [] if os.geteuid() == 0 else ["sudo", "-n"]
    subprocess.run([*elevate, "apt-get", "update"], check=True, stdout=sys.stderr, creationflags=spawn_flags())
    subprocess.run(
        [*elevate, "apt-get", "install", "--yes", "--no-install-recommends", *selected],
        check=True,
        stdout=sys.stderr,
        creationflags=spawn_flags(),
    )


def main(arguments: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--firmware", action="store_true", help="Install the Firmware Converter's Native Libraries")
    options = parser.parse_args(arguments)
    packages(list(FIRMWARE_PACKAGES) if options.firmware else [])


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    main()
