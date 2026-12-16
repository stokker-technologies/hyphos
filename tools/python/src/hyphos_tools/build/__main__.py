# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Build Native Host Artifacts, Wheels And Linux Firmware For One Profile."""

# === Imports === #

# Standard Library Imports
import argparse
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import process, temporary
from . import cargo, paths, storage

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[5]
TARGET = "thumbv6m-none-eabi"

# === Types === #

# === Classes === #

# === Public Functions === #


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--profile", choices=("dev", "release"), default="dev")
    parser.add_argument("--hardware-unknown", action="store_true")
    options = parser.parse_args()
    profile = options.profile
    if options.hardware_unknown and profile != "dev":
        parser.error("hardware diagnostics use the development profile")

    environment = dict(os.environ, CARGO_BUILD_WARNINGS="deny")
    storage.preflight(ROOT)

    destination = paths.output(ROOT, "build", profile)
    messages = destination / "product/compiler.json"
    messages.parent.mkdir(parents=True, exist_ok=True)
    arguments = [
        "--locked",
        "--profile",
        profile,
        "--package",
        "hyphos-cli",
    ]
    command = ["cargo", "build", *arguments, "--message-format=json-render-diagnostics"]
    with messages.open("w", encoding="utf-8") as output:
        subprocess.run(
            command,
            creationflags=process.spawn_flags(),
            stdin=sys.stdin,
            stderr=sys.stderr,
            env=environment,
            cwd=ROOT,
            stdout=output,
            check=True,
        )
    executable = "hyphos.exe" if os.name == "nt" else "hyphos"
    with temporary.directory() as staging:
        binary = None
        for event in cargo.artifacts(ROOT, messages):
            if event.get("target", {}).get("name") == "hyphos":
                binary = event.get("executable") or binary
        if binary is None:
            raise ValueError("Product Build did not produce the native CLI")
        shutil.copy2(binary, staging / executable)
        paths.replace(ROOT, staging, destination / "bin", origin=staging)
    cargo.record_target(ROOT, messages, profile)

    wheels = destination / "python"
    if wheels.exists():
        shutil.rmtree(wheels)
    wheels.mkdir(parents=True)
    command = [
        "maturin",
        "build",
        "--locked",
        "--profile",
        profile,
        "--manifest-path",
        "crates/system/hyphos-python/Cargo.toml",
        "--out",
        str(wheels),
    ]
    subprocess.run(
        command,
        creationflags=process.spawn_flags(),
        stdin=sys.stdin,
        stdout=sys.stdout,
        stderr=sys.stderr,
        env=environment,
        cwd=ROOT,
        check=True,
    )

    if platform.system() == "Linux":
        arguments = [
            "--locked",
            "--profile",
            profile,
            "--target",
            TARGET,
            "--package",
            "hyphos-node-*",
            "--features",
            "firmware",
        ]
        if options.hardware_unknown:
            arguments[-1] = "firmware,hyphos-board-feather-rp2040/hardware-unknown"
        command = ["cargo", "build", *arguments]
        subprocess.run(
            command,
            creationflags=process.spawn_flags(),
            stdin=sys.stdin,
            stdout=sys.stdout,
            stderr=sys.stderr,
            env=environment,
            cwd=ROOT,
            check=True,
        )
        directory = "debug" if profile == "dev" else profile
        with temporary.directory() as staging:
            for node in ("blink", "gateway", "rotator", "sidecar"):
                source = ROOT / "target" / TARGET / directory / f"hyphos-node-{node}"
                shutil.copy2(source, staging / source.name)
            paths.replace(ROOT, staging, destination / "firmware", origin=staging)


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    main()
