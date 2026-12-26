# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Decide Whether Release Tags, Refreshes The Standing Release Review, Or Skips."""

# === Imports === #

# Standard Library Imports
import os
from pathlib import Path

# Third Party Imports

# Local Imports
from . import review

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #


def main() -> None:
    result = review.release_mode()
    output = Path(os.environ.get("GITHUB_OUTPUT", "target/ci/release-mode.env"))
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("a", encoding="utf-8", newline="\n") as stream:
        stream.write("".join(f"{key}={value}\n" for key, value in result.items()))
    print(f"mode={result['mode']} sha={result['sha']}")


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    print("::group::Release / Mode", flush=True)
    try:
        main()
    finally:
        print("::endgroup::", flush=True)
