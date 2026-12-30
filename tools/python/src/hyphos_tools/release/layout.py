# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Resolve Product-Owned Release Downloads"""

# === Imports === #

# Standard Library Imports
import hashlib
import json
import re
import urllib.parse
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Staged Downloads Live Under <target>/; Whatever Spans Targets Lives Under any/.
ASSETS = "target/release-assets"
SHARED = "any"
MANIFEST = "upload.json"
STATE = "published.json"
CHANGELOG = "changelog.md"
RESERVED = frozenset({MANIFEST, STATE, CHANGELOG})
SUMS = "SHA256SUMS"
SIGNATURE = "SHA256SUMS.minisig"
# The Firmware Images Ship For This ABI Whatever Host Builds Them.
FIRMWARE_TRIPLE = "thumbv6m-none-eabi"

# === Types === #

# === Classes === #

# === Public Functions === #


def triple(directory: Path, target: str) -> str:
    """Resolve A Target's Actual ABI From The Declared Executables, Never From Its Name."""
    candidates = {
        item["targets"][target] for item in policy.config(directory).get("package", {}).get("executables", []) if target in item["targets"]
    }
    if len(candidates) != 1:
        raise policy.ToolError(f"declare one executable ABI for {target}")
    return candidates.pop()


def download_url(settings: dict, tag: str, name: str) -> str:
    """The Public GitHub Download Of One Release Asset Under Its Tag."""
    quoted = f"{urllib.parse.quote(tag, safe='')}/{urllib.parse.quote(name, safe='')}"
    return f"https://github.com/{settings['repository']}/releases/download/{quoted}"


def describe(directory: Path, path: Path) -> dict:
    """One Upload Entry: Name, Repository Path, Digest And Size."""
    data = path.read_bytes()
    relative = path.relative_to(directory).as_posix()
    return {"name": path.name, "path": relative, "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}


def upload_manifest(directory: Path, version: str, files: list[dict]) -> None:
    policy.write_json(directory / ASSETS / MANIFEST, {"format_version": 1, "version": version, "assets": files})


def append(directory: Path, path: Path) -> None:
    """Add One Staged File To The Uploads, Replacing An Earlier Entry Of The Same Name."""
    files = [item for item in uploads(directory) if item["name"] != path.name]
    upload_manifest(directory, version(directory), [*files, describe(directory, path)])


def version(directory: Path) -> str:
    """The Version In The Names Of The Staged Uploads; A Nightly Uses The Next Release's."""
    value = _manifest(directory).get("version")
    if not isinstance(value, str) or re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", value) is None:
        raise policy.ToolError("release upload manifest names no version")
    return value


def uploads(directory: Path, *, staged: bool = False) -> list[dict]:
    """Read The Exact Publication Inventory, Refusing Unsafe Names, Paths And Changed Bytes."""
    manifest = _manifest(directory)
    names = set()
    for item in manifest["assets"]:
        if not isinstance(item, dict) or set(item) != {"name", "path", "sha256", "size"}:
            raise policy.ToolError("invalid release upload entry")
        name, relative, digest, size = (item[key] for key in ("name", "path", "sha256", "size"))
        if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.-]+", name) or name in {".", "..", *RESERVED}:
            raise policy.ToolError("unsafe release upload name")
        if name.casefold() in names:
            raise policy.ToolError("release upload names collide")
        names.add(name.casefold())
        if not isinstance(relative, str) or not re.fullmatch(r"target/release-assets/[A-Za-z0-9_-]+/" + re.escape(name), relative):
            raise policy.ToolError("unsafe release upload path")
        if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest) or type(size) is not int or size < 0:
            raise policy.ToolError("invalid release upload digest or size")
        if staged:
            source = policy.inside(directory, relative)
            if not source.is_file() or source.is_symlink():
                raise policy.ToolError(f"missing staged upload: {name}")
            data = source.read_bytes()
            if len(data) != size or hashlib.sha256(data).hexdigest() != digest:
                raise policy.ToolError(f"staged upload changed: {name}")
    if "sha256sums" not in names:
        raise policy.ToolError("release upload manifest has no SHA256SUMS")
    return manifest["assets"]


# === Private Functions === #


def _manifest(directory: Path) -> dict:
    path = policy.inside(directory, f"{ASSETS}/{MANIFEST}")
    if not path.is_file() or path.is_symlink():
        raise policy.ToolError("release upload.json manifest is missing or linked")
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(manifest, dict) or manifest.get("format_version") != 1 or not isinstance(manifest.get("assets"), list):
        raise policy.ToolError("unsupported release upload manifest")
    return manifest


# === Entry Point === #
