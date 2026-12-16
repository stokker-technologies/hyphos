# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Check Noncanonical Rust Feature Combinations Locally"""

# === Imports === #

# Standard Library Imports
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import cargo

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[6]

# === Types === #

# === Classes === #

# === Public Functions === #


def main() -> None:
    compiler_profile = "test"
    configurations = [
        ["--workspace", "--exclude", "hyphos-node-*", "--all-targets", "--all-features"],
        ["--workspace", "--exclude", "hyphos-node-*", "--all-targets", "--no-default-features"],
        ["--package", "hyphos", "--all-targets", "--all-features"],
        ["--package", "hyphos", "--all-targets", "--no-default-features"],
        ["--package", "hyphos-node-*", "--lib", "--all-features"],
        ["--package", "hyphos-node-*", "--bins", "--target", "thumbv6m-none-eabi", "--all-features"],
    ]
    for configuration in configurations:
        if cargo.focused(ROOT, "check", ["--locked", "--profile", compiler_profile, *configuration]):
            raise SystemExit("compatibility: a feature combination failed to compile")


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    main()
