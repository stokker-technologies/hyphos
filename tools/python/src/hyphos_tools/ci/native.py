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
import argparse
import contextlib
import ctypes
import hashlib
import http.client
import json
import os
import random
import runpy
import shlex
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

# Third Party Imports
# Local Imports
# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Mise Has Not Installed the Tools Package Yet, So Load the Shared Process Policy by Path.
spawn_flags = runpy.run_path(str(Path(__file__).resolve().parents[1] / "process/__init__.py"))["spawn_flags"]

ZSTD_URL = "https://github.com/facebook/zstd/releases/download/v1.5.7/zstd-v1.5.7-win64.zip"
ZSTD_SHA256 = "acb4e8111511749dc7a3ebedca9b04190e37a17afeb73f55d4425dbf0b90fad9"
MISE_URL = "https://github.com/jdx/mise/releases/download/v2026.11.2/mise-v2026.11.2-windows-x64.zip"
MISE_SHA256 = "07a552fd755664057bc58cd4fabb8a9fedde77d6b68fcbc81b23714ac0ca034a"
DOWNLOAD_ATTEMPTS = 6
DOWNLOAD_TIMEOUT = 120
EXPORTED = {}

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
    EXPORTED.update(values)
    os.environ.update(values)
    if destination := os.environ.get("GITHUB_ENV"):
        with Path(destination).open("a", encoding="utf-8") as stream:
            for name, value in values.items():
                if "\n" in value or "\r" in value:
                    raise ValueError(f"invalid environment value: {name}")
                stream.write(f"{name}={value}\n")


def download(url, checksum, destination, opener=urllib.request.urlopen, sleep=time.sleep):
    """Fetch A Pinned Archive, Retrying Transient Release CDN Failures With Bounded Backoff."""
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.is_file() and hashlib.sha256(destination.read_bytes()).hexdigest() == checksum:
        return
    cause = None
    for attempt in range(1, DOWNLOAD_ATTEMPTS + 1):
        try:
            with opener(url, timeout=DOWNLOAD_TIMEOUT) as response:
                payload = response.read()
            break
        except urllib.error.HTTPError as error:
            if error.code < 500 and error.code != 429:
                raise RuntimeError(f"bootstrap archive download failed: {url}: HTTP {error.code}; check the pinned URL") from error
            cause = f"HTTP {error.code}"
        except (urllib.error.URLError, TimeoutError, ssl.SSLError, ConnectionError, http.client.HTTPException) as error:
            cause = f"{type(error).__name__}: {error}"
        if attempt == DOWNLOAD_ATTEMPTS:
            raise RuntimeError(
                f"bootstrap archive download failed after {attempt} attempts: {url}: {cause}; "
                "GitHub release downloads are degraded, rerun the job"
            )
        wait = 2**attempt + random.uniform(0, 1)
        print(f"bootstrap archive download attempt {attempt} failed: {url}: {cause}; retrying in {wait:.1f} s", flush=True)
        sleep(wait)
    if hashlib.sha256(payload).hexdigest() != checksum:
        raise ValueError(f"pinned bootstrap archive checksum mismatch: {url}")
    with tempfile.NamedTemporaryFile(dir=destination.parent, prefix=destination.name, suffix=".partial", delete=False) as stream:
        stream.write(payload)
    Path(stream.name).replace(destination)


def windows(workspace):
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    installation = subprocess.check_output(
        [
            str(vswhere),
            "-latest",
            "-products",
            "*",
            "-requires",
            "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
            "-property",
            "installationPath",
        ],
        text=True,
        creationflags=spawn_flags(),
    ).strip()
    if not installation:
        raise RuntimeError("the Windows image requires Visual Studio C++ tools")
    vcvars = Path(installation) / "VC/Auxiliary/Build/vcvars64.bat"
    # Preserve Cmd Quoting Through CreateProcess.
    output = subprocess.check_output(f'cmd.exe /d /s /c ""{vcvars}" >nul && set"', text=True, creationflags=spawn_flags())
    values = dict(line.split("=", 1) for line in output.splitlines() if "=" in line and not line.startswith("="))
    export({name.upper(): value for name, value in values.items() if name.upper() in {"PATH", "INCLUDE", "LIB", "LIBPATH"}})

    archive = workspace / ".cache/bootstrap/zstd-1.5.7/zstd.zip"
    download(ZSTD_URL, ZSTD_SHA256, archive)
    with zipfile.ZipFile(archive) as bundle:
        bundle.extractall(archive.parent)
    compressor = archive.parent / "zstd-v1.5.7-win64"
    candidates = [Path(item.strip('"')) / "tar.exe" for item in os.environ["PATH"].split(os.pathsep)]
    git = shutil.which("git")
    if git:
        candidates += [Path(git).parent.parent / "usr/bin/tar.exe"]
    tar = next(
        (
            path
            for path in candidates
            if path.is_file()
            and "GNU tar"
            in subprocess.run([str(path), "--version"], capture_output=True, text=True, check=False, creationflags=spawn_flags()).stdout
        ),
        None,
    )
    if tar is None:
        raise RuntimeError("GNU tar is required from the standard Git image")
    compiler = shutil.which("cl")
    if compiler is None:
        raise RuntimeError("MSVC compiler is required")
    export({"PATH": os.pathsep.join([str(Path(compiler).parent), str(compressor), str(tar.parent), os.environ["PATH"]])})
    if not shutil.which("cl") or not shutil.which("link"):
        raise RuntimeError("MSVC compiler and linker are required")

    if shutil.which("mise") is None:
        archive = workspace / ".cache/bootstrap/mise-2026.10.17/mise.zip"
        download(MISE_URL, MISE_SHA256, archive)
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(archive.parent)
        binary = archive.parent / "mise/bin"
        export({"PATH": os.pathsep.join([str(binary), os.environ["PATH"]])})
        subprocess.run(["mise", "--version"], check=True, stdout=sys.stderr, creationflags=spawn_flags())

    if sys.platform == "win32" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted" and ctypes.windll.shell32.IsUserAnAdmin():
        exclusions = [
            str(workspace),
            str(Path(os.environ.get("CARGO_TARGET_DIR", str(workspace / "target"))).resolve()),
            os.environ["CARGO_HOME"],
            os.environ["MISE_DATA_DIR"],
        ]
        # The Runner-Owned Temporary Root Holds Every Lane's Scratch And Test Store; Excluding It
        # Whole Avoids Wildcard Exclusions Defender Does Not Honour On Every Volume.
        temporary_roots = native_temporary_paths()
        exclusions.extend(str(root) for root in temporary_roots)
        print("Native Scanner Exclusions: " + json.dumps(exclusions), flush=True)
        script = (
            "$paths = @("
            + ",".join("'" + path.replace("'", "''") + "'" for path in exclusions)
            + "); Add-MpPreference -ExclusionPath $paths -ErrorAction Stop; "
            "$actual = (Get-MpPreference -ErrorAction Stop).ExclusionPath; "
            "foreach ($path in $paths) { if ($actual -notcontains $path) { throw ('Native scanner exclusion was not applied: ' + $path) } }"
        )
        # Hosted Image Provisioning Is The Only Place That Changes Defender Policy.
        subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", script], check=True, stdout=sys.stderr, creationflags=spawn_flags()
        )
        verify_temporary_exclusions(temporary_roots)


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


def native_temporary_paths():
    if sys.platform != "win32":
        raise OSError("native temporary paths are Windows-only")
    buffer = ctypes.create_unicode_buffer(32768)
    length = ctypes.windll.kernel32.GetTempPath2W(len(buffer), buffer)
    if not length or length >= len(buffer):
        raise OSError("native temporary directory lookup failed")
    roots = (Path(buffer.value), Path(tempfile.gettempdir()))
    return list(dict.fromkeys(candidate for root in roots for candidate in (root, root.resolve())))


def scanner_status():
    output = subprocess.check_output(
        [
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-MpComputerStatus | Select-Object AMRunningMode, RealTimeProtectionEnabled, OnAccessProtectionEnabled | ConvertTo-Json",
        ],
        text=True,
        creationflags=spawn_flags(),
    )
    return json.loads(output)


def verify_temporary_exclusions(roots):
    status = scanner_status()
    print("Native Scanner Status: " + json.dumps(status), flush=True)
    # A Scanner That Does Not Scan On Access Has Nothing To Exclude, And Its Exclusion Check Reports Nothing Excluded.
    if status.get("RealTimeProtectionEnabled") is False or status.get("OnAccessProtectionEnabled") is False:
        print("Native Scanner Check: on-access scanning is off; the exclusions take effect if it is enabled", flush=True)
        return
    scanner = Path(os.environ["ProgramFiles"]) / "Windows Defender/MpCmdRun.exe"
    for root in roots:
        for prefix in ("dokime-exclusion-", ".tmp", "project-tmp-"):
            with (
                tempfile.TemporaryDirectory(dir=root, prefix=prefix) as directory,
                tempfile.NamedTemporaryFile(dir=root, prefix=prefix, delete_on_close=False) as file,
            ):
                file.close()
                nested = Path(directory) / "probe.sqlite"
                nested.write_bytes(b"")
                for path in (Path(directory), nested, Path(file.name)):
                    print(f"Native Scanner Check: {path}", flush=True)
                    checked = subprocess.run(
                        [str(scanner), "-CheckExclusion", "-Path", str(path)],
                        check=False,
                        stdout=sys.stderr,
                        creationflags=spawn_flags(),
                    )
                    if checked.returncode:
                        # Show What Defender Holds Next To The Refused Probe.
                        subprocess.run(
                            ["powershell", "-NoProfile", "-NonInteractive", "-Command", "(Get-MpPreference).ExclusionPath"],
                            check=False,
                            stdout=sys.stderr,
                            creationflags=spawn_flags(),
                        )
                        raise RuntimeError(f"native scanner exclusion does not cover {path} under {root}")


def unix():
    tools = os.environ.get("MISE_ENABLE_TOOLS", "rust,node").split(",")
    compiler = "rust" in tools or any(tool.startswith("cargo:") for tool in tools)
    required = ["tar", "zstd", "unzip", "zip"] + (["cc", "c++", "make", "pkg-config"] if compiler else [])
    missing = any(shutil.which(tool) is None for tool in required)
    if compiler and shutil.which("pkg-config"):
        missing |= subprocess.run(["pkg-config", "--exists", "openssl"], check=False, creationflags=spawn_flags()).returncode != 0
    atomic = "node" in tools or any(tool.startswith("npm:") for tool in tools)
    if atomic:
        missing |= not atomic_available()
    if missing:
        elevate = [] if getattr(os, "geteuid", lambda: 0)() == 0 else ["sudo", "-n"]
        if shutil.which("apt-get"):
            packages = (
                ["tar", "zstd", "unzip", "zip"]
                + (["build-essential", "pkg-config", "libssl-dev"] if compiler else [])
                + (["libatomic1"] if atomic else [])
            )
            subprocess.run([*elevate, "apt-get", "update"], check=True, creationflags=spawn_flags())
            subprocess.run(
                [*elevate, "apt-get", "install", "-y", "--no-install-recommends", *packages], check=True, creationflags=spawn_flags()
            )
        elif shutil.which("apk"):
            packages = (
                ["tar", "zstd", "unzip", "zip"]
                + (["build-base", "pkgconf", "openssl-dev"] if compiler else [])
                + (["libatomic"] if atomic else [])
            )
            subprocess.run([*elevate, "apk", "add", "--no-cache", *packages], check=True, creationflags=spawn_flags())
        else:
            raise RuntimeError("provide native CI prerequisites through the declared image or bootstrap")
    if "GNU tar" not in subprocess.check_output(["tar", "--version"], text=True, creationflags=spawn_flags()):
        raise RuntimeError("GNU tar is required")


def atomic_available():
    if shutil.which("ldconfig"):
        result = subprocess.run(["ldconfig", "-p"], check=False, capture_output=True, text=True, creationflags=spawn_flags())
        if "libatomic.so.1" in result.stdout:
            return True
    directories = [Path(path) for path in ("/lib", "/lib64", "/usr/lib", "/usr/lib64")]
    return any((directory / "libatomic.so.1").is_file() or any(directory.glob("*/libatomic.so.1")) for directory in directories)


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
    if kind not in {"coverage", "tests", "bench"}:
        raise ValueError(f"unknown compiler cache kind: {kind}")

    product = caches["sccache"]
    prefix, toolchain, dependencies = product["key"].rsplit("-", 2)
    if kind == "bench":
        prefix = prefix.rsplit("-", 1)[0] + "-bench"
    prefix = f"{prefix}-{kind}-{toolchain}-"
    restore = [prefix, product["key"], *product["restore-keys"].splitlines()]
    compiler = product | {"key": prefix + dependencies, "restore-keys": "\n".join(restore)}
    return caches | {"sccache": compiler}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--platform", choices=("unix", "windows"), default=os.environ.get("SETUP_PLATFORM", "windows" if os.name == "nt" else "unix")
    )
    parser.add_argument("--roots-only", action="store_true")
    parser.add_argument("--emit-shell", action="store_true")
    options = parser.parse_args()
    workspace = Path.cwd()
    if options.platform == "windows":
        temporary_root(workspace)
    with group("Toolchain Roots"):
        export(roots(os.environ, workspace, Path.home(), options.platform))
        export({name: os.environ[name] for name in ("COMPILER_CACHE_BACKEND", "COMPILER_CACHE_MODE") if os.environ.get(name)})
        rustup()
        if destination := os.environ.get("GITHUB_OUTPUT"):
            with Path(destination).open("a", encoding="utf-8") as stream:
                caches = cache_plan(json.loads(os.environ.get("CACHE_PLAN", "{}")), os.environ)
                for name, cache in caches.items():
                    for field in ("path", "key", "restore-keys"):
                        value = cache.get(field, "")
                        for variable in ("MISE_DATA_DIR", "MISE_ROOT_ID", "MISE_TOOLS_ID", "WORKSPACE_ROOT_ID", "RUNNER_IMAGE_ID"):
                            value = value.replace("<" + variable + ">", os.environ[variable])
                        if field == "path" and not value.strip():
                            raise ValueError(f"cache path is empty: {name}")
                        stream.write(f"{name}-{field}<<CACHE_VALUE\n{value}\nCACHE_VALUE\n")
    if options.roots_only:
        return
    with group("Native Prerequisites"):
        windows(workspace) if options.platform == "windows" else unix()
    subprocess.run(["zstd", "--version"], check=True, stdout=sys.stderr, creationflags=spawn_flags())


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    if "--emit-shell" in sys.argv:
        with contextlib.redirect_stdout(sys.stderr):
            main()
        for name, value in EXPORTED.items():
            if os.name == "nt":
                escaped = value.replace("'", "''")
                print(f"$env:{name}='{escaped}'")
            else:
                print(f"export {name}={shlex.quote(value)}")
    else:
        main()
