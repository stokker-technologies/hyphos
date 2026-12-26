# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Run One Command With Every Rust Compilation Going Through the Job's Compiler Cache."""

# === Imports === #

# Standard Library Imports
import os
import socket
import subprocess
import sys
from pathlib import Path

# Third Party Imports

# Local Imports
from ..process import spawn_flags

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# The Setup Action Restores and Saves This Directory.
STORE = Path(".cache/sccache")

# === Types === #

# === Classes === #

# === Public Functions === #


def main() -> int:
    command = sys.argv[1:]
    if not command:
        raise SystemExit("ci:build: pass the command to run")
    # A Port of Its Own Keeps This Server Apart From One the Workstation Already Runs.
    with socket.create_server(("127.0.0.1", 0)) as reserved:
        port = reserved.getsockname()[1]
    environment = os.environ | {
        "RUSTC_WRAPPER": "sccache",
        "SCCACHE_DIR": str(STORE.resolve()),
        "SCCACHE_CACHE_SIZE": "8G",
        "SCCACHE_IDLE_TIMEOUT": "0",
        "SCCACHE_SERVER_PORT": str(port),
    }
    if os.name == "nt":
        # MSVC link.exe Stamps Each Proc-Macro DLL With a Fresh Timestamp and PDB GUID; Every Crate Hashing That DLL as
        # an --extern Input Then Misses. /Brepro Makes the Link Output Content-Derived. LINK Is Not a Hashed Input.
        environment["LINK"] = " ".join(filter(None, ("/Brepro", environment.get("LINK"))))
    _run(["sccache", "--start-server"], environment, check=True)
    try:
        return _run(command, environment)
    finally:
        # Stopping the Server Prints Its Statistics and Finishes Pending Cache Writes.
        _run(["sccache", "--stop-server"], environment)


# === Private Functions === #


def _run(command: list[str], environment: dict[str, str], *, check: bool = False) -> int:
    return subprocess.run(
        command,
        env=environment,
        stdin=sys.stdin,
        stdout=sys.stdout,
        stderr=sys.stderr,
        creationflags=spawn_flags(),
        check=check,
    ).returncode


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(main())
