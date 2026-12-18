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


def classify(settings: dict, name: str) -> dict:
    """Read Kind, OS, Architecture And Format Back From The Asset Names This Tooling Produces."""
    product = re.escape(settings["product"])
    for family in ("compliance", "docs", "reports"):
        if re.fullmatch(rf"{product}-{family}-.+\.zip", name):
            return {"kind": family, "os": "any", "arch": "any", "format": "zip"}
    match = re.fullmatch(rf"{product}-firmware-.+-(thumbv[0-9a-z]+)-none-[a-z]+\.zip", name)
    if match:
        return {"kind": "firmware", "os": "none", "arch": match[1], "format": "zip"}
    match = re.fullmatch(rf"{product}-cli-.+-(x86_64|aarch64)-[a-z0-9_]+-(linux|windows|darwin)[a-z0-9_-]*(\.zip|\.tar\.gz)", name)
    if match:
        return {"kind": "cli", "os": {"darwin": "macos"}.get(match[2], match[2]), "arch": match[1], "format": match[3][1:]}
    match = re.fullmatch(r"[a-z0-9_]+-[0-9][^-]*-cp[0-9]+-abi3-(.+)\.whl", name)
    if match:
        os_name = "windows" if match[1].startswith("win") else "macos" if match[1].startswith("macosx") else "linux"
        arch = "x86_64" if match[1].endswith(("x86_64", "amd64")) else "aarch64" if match[1].endswith(("aarch64", "arm64")) else "any"
        return {"kind": "sdk-python", "os": os_name, "arch": arch, "format": "whl"}
    raise policy.ToolError(
        f"unsupported release download: {name}; declare it in release.assets with a name the download manifest classifies"
    )


def downloads(settings: dict, *, version: str, channel: str, tag: str, published: str, files: list[dict], sums: str) -> dict:
    """The Download Manifest: Every Staged Upload Classified, Linked Under Its Tag, Hashed From SHA256SUMS."""
    digests = {}
    for line in sums.splitlines():
        digest, separator, name = line.partition("  ")
        if not separator or name in digests:
            raise policy.ToolError("invalid or duplicate SHA256SUMS entry")
        digests[name] = digest
    artifacts = []
    for item in sorted(files, key=lambda entry: entry["name"]):
        digest = digests.get(item["name"])
        if digest is None:
            raise policy.ToolError(f"SHA256SUMS does not list {item['name']}")
        artifacts.append(
            {
                **classify(settings, item["name"]),
                "name": item["name"],
                "url": download_url(settings, tag, item["name"]),
                "size": item["size"],
                "sha256": digest,
            }
        )
    return {"version": version, "channel": channel, "tag": tag, "pub_date": published, "artifacts": artifacts}


def upload_manifest(directory: Path, root: Path, files: list[dict]) -> None:
    entries = [{**item, "path": (root / item["path"]).relative_to(directory).as_posix()} for item in files]
    policy.write_json(root / "upload.json", {"format_version": 1, "assets": entries})


def uploads(directory: Path, *, staged: bool = False) -> list[dict]:
    """Read The Exact Publication Inventory, Refusing Unsafe Names, Paths And Changed Bytes."""
    path = policy.inside(directory, "target/release-assets/upload.json")
    if not path.is_file() or path.is_symlink():
        raise policy.ToolError("release upload.json manifest is missing or linked")
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(manifest, dict) or manifest.get("format_version") != 1 or not isinstance(manifest.get("assets"), list):
        raise policy.ToolError("unsupported release upload manifest")
    names = set()
    for item in manifest["assets"]:
        if not isinstance(item, dict) or set(item) != {"name", "path", "sha256", "size"}:
            raise policy.ToolError("invalid release upload entry")
        name, relative, digest, size = (item[key] for key in ("name", "path", "sha256", "size"))
        if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9_.-]+", name) or name in {".", "..", "upload.json", "published.json"}:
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

# === Entry Point === #
