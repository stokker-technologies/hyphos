# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Prepare Native Tools And Stable Toolchain Roots Before Mise."""

# === Imports === #

# Standard Library Imports
import contextlib
import hashlib
import json
import os
import runpy
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# Third Party Imports
# Local Imports
# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Mise Has Not Installed the Tools Package Yet, So Load the Shared Process Policy by Path.
spawn_flags = runpy.run_path(str(Path(__file__).resolve().parents[1] / "process/__init__.py"))["spawn_flags"]


# === Types === #

# === Classes === #

# === Public Functions === #


@contextlib.contextmanager
def group(title):
    print(f"::group::{title}", flush=True)
    try:
        yield
    finally:
        print("::endgroup::", flush=True)


def roots(environment, workspace, home, platform):
    """Keep Installation Identity Independent Of The Runner's Per-Job Temp Directory."""
    temporary = Path(tempfile.gettempdir()).resolve()
    default_data = temporary / "mise" if platform == "windows" else home / ".local/share/mise"
    data = Path(environment.get("MISE_DATA_DIR") or default_data)
    if platform == "windows" and data.resolve().drive.casefold() != temporary.drive.casefold():
        raise RuntimeError("mise installation and temporary extraction must use the same volume")
    cargo = Path(environment.get("CARGO_HOME") or home / ".cargo")
    rustup = Path(environment.get("RUSTUP_HOME") or home / ".rustup")
    return {
        "MISE_DATA_DIR": str(data),
        "CARGO_HOME": str(cargo),
        "RUSTUP_HOME": str(rustup),
        "MISE_RUSTUP_HOME": str(rustup),
        "MISE_CARGO_HOME": str(cargo),
        "MISE_ROOT_ID": hashlib.sha256(str(data.resolve()).encode()).hexdigest(),
        "WORKSPACE_ROOT_ID": hashlib.sha256(str(workspace.resolve()).encode()).hexdigest(),
        "RUNNER_IMAGE_ID": environment.get("ImageOS", os.name) + "-" + environment.get("ImageVersion", "self"),
        # Jobs Enable Different Tools, So Each Tool Set Keeps Its Own Installation Cache; the Prefix Keeps Its Family Apart When Pruning.
        "MISE_TOOLS_ID": "tools"
        + hashlib.sha256(",".join(sorted(environment.get("MISE_ENABLE_TOOLS", "").split(","))).encode()).hexdigest()[:16],
    }


def export(values):
    os.environ.update(values)
    if destination := os.environ.get("GITHUB_ENV"):
        with Path(destination).open("a", encoding="utf-8") as stream:
            for name, value in values.items():
                if "\n" in value or "\r" in value:
                    raise ValueError(f"invalid environment value: {name}")
                stream.write(f"{name}={value}\n")


def temporary_root(workspace):
    """Keep Scratch On The Workspace Volume: Hosted Images Put TEMP On The IOPS-Capped OS Disk."""
    workspace = workspace.resolve()
    current = Path(tempfile.gettempdir()).resolve()
    if current.is_relative_to(workspace):
        raise RuntimeError(f"temporary directory must stay outside the checkout: {current}")
    if current.drive.casefold() != workspace.drive.casefold():
        runner = os.environ.get("RUNNER_TEMP")
        runner = Path(runner).resolve() if runner else None
        current = runner if runner and runner.drive.casefold() == workspace.drive.casefold() else Path(workspace.anchor) / "tmp"
        if current.is_relative_to(workspace):
            raise RuntimeError(f"temporary directory must stay outside the checkout: {current}")
        current.mkdir(parents=True, exist_ok=True)
        export({"TEMP": str(current), "TMP": str(current)})
        tempfile.tempdir = None
    free = shutil.disk_usage(current).free / 2**30
    print(f"Temporary Directory: {current} ({free:.1f} GiB Free)", flush=True)


def rustup():
    # Mise Reuses The Existing Rustup Installation Instead Of Bootstrapping A Competing One.
    proxies = Path(os.environ["CARGO_HOME"]) / "bin"
    located = shutil.which("rustup")
    if not (proxies / ("rustup.exe" if os.name == "nt" else "rustup")).is_file() and located:
        existing = Path(located).resolve()
        proxies.mkdir(parents=True, exist_ok=True)
        for name in ("rustup", "cargo", "rustc", "rustdoc", "rustfmt", "cargo-clippy", "clippy-driver"):
            filename = name + (".exe" if os.name == "nt" else "")
            destination = proxies / filename
            if not destination.exists():
                shutil.copy2(existing, destination)
    rustup = proxies / ("rustup.exe" if os.name == "nt" else "rustup")
    if rustup.is_file() and not (Path(os.environ["RUSTUP_HOME"]) / "settings.toml").is_file():
        subprocess.run([str(rustup), "set", "profile", "default"], check=True, stdout=sys.stderr, creationflags=spawn_flags())
    export({"PATH": os.pathsep.join([str(proxies), os.environ["PATH"]])})


def cache_plan(caches, environment):
    """Fall Back to the Newest Cache of Each Prefix, and Give Each Compiler Use Its Own Cache Before Product Fallbacks."""
    # Keys End in the Digest of Their Inputs; Without an Exact Match, Restore the Newest Entry Sharing Everything Before It.
    caches = {name: {"restore-keys": cache["key"].rsplit("-", 1)[0] + "-"} | cache for name, cache in caches.items()}
    # A Job Without the Tool Would Save a Stale Fallback Under a New Key Before the Jobs That Fill It.
    tools = set(environment.get("MISE_ENABLE_TOOLS", "").split(","))
    unused = {"sccache"} - tools | ({"cargo_downloads"} if "rust" not in tools else set())
    caches = {name: cache for name, cache in caches.items() if name not in unused}
    kind = environment.get("COMPILER_CACHE_KIND", "product")
    if kind == "product" or "sccache" not in caches:
        return caches
    if kind not in {"coverage", "tests"}:
        raise ValueError(f"unknown compiler cache kind: {kind}")

    product = caches["sccache"]
    prefix, toolchain, dependencies = product["key"].rsplit("-", 2)
    prefix = f"{prefix}-{kind}-{toolchain}-"
    restore = [prefix, product["key"], *product["restore-keys"].splitlines()]
    compiler = product | {"key": prefix + dependencies, "restore-keys": "\n".join(restore)}
    return caches | {"sccache": compiler}


def main():
    platform = "windows" if os.name == "nt" else "unix"
    workspace = Path.cwd()
    if platform == "windows":
        temporary_root(workspace)
    with group("Toolchain Roots"):
        export(roots(os.environ, workspace, Path.home(), platform))
        rustup()
        if destination := os.environ.get("GITHUB_OUTPUT"):
            with Path(destination).open("a", encoding="utf-8") as stream:
                caches = cache_plan(json.loads(os.environ["CACHE_PLAN"]) if os.environ.get("RESTORE_CACHES") == "true" else {}, os.environ)
                for name, cache in caches.items():
                    for field in ("path", "key", "restore-keys"):
                        value = cache.get(field, "")
                        for variable in ("MISE_DATA_DIR", "MISE_ROOT_ID", "MISE_TOOLS_ID", "WORKSPACE_ROOT_ID", "RUNNER_IMAGE_ID"):
                            value = value.replace("<" + variable + ">", os.environ[variable])
                        if field == "path" and not value.strip():
                            raise ValueError(f"cache path is empty: {name}")
                        stream.write(f"{name}-{field}<<CACHE_VALUE\n{value}\nCACHE_VALUE\n")


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    main()
