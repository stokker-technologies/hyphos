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
import io
import json
import re
import stat
import tarfile
import urllib.parse
import zipfile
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


def triple(directory: Path, settings: dict, target: str) -> str:
    """Resolve A Product's Actual ABI From Its Declarations, Never From Its Name."""
    candidates = {
        item["targets"][target] for item in policy.config(directory).get("package", {}).get("executables", []) if target in item["targets"]
    }
    candidates.update(item["targets"][target] for item in settings.get("plugins", []) if target in item.get("targets", {}))
    declared = settings.get("target_triples", {}).get(target)
    if declared:
        candidates.add(declared)
    if len(candidates) != 1:
        raise policy.ToolError(f"declare one release.target_triples entry or executable ABI for {target}")
    value = candidates.pop()
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+){2,}", value):
        raise policy.ToolError("invalid release Rust target triple")
    return value


def asset_name(directory: Path, settings: dict, definition: dict, selected: str, tag: str, source: Path) -> str | None:
    """Accept Only The Locked Download Kinds; Product Examples And Registry Artifacts Stay Out."""
    if source.suffix == ".whl":
        return source.name
    parts = source.relative_to(directory).parts
    extension = settings.get("plugin_extension")
    plugin_bundle = extension is not None and source.suffix == f".{extension}"
    if source.suffix.lower() == ".sig" or plugin_bundle or "python" in parts or "examples" in parts:
        return None
    kind = definition.get("kind", "installer")
    if kind not in {"installer", "tool", "distribution"}:
        raise policy.ToolError(f"unsupported release asset kind: {kind}")
    name = definition.get("name", source.name)
    substitutions = {"product": settings["product"], "version": tag[1:], "target": selected}
    if kind == "distribution":
        if source.suffix != ".zip":
            raise policy.ToolError("distribution input must be a ZIP")
        return f"{settings['product']}-distribution-{tag[1:]}-{triple(directory, settings, selected)}.zip"
    name = name.format(**substitutions)
    if kind == "tool":
        return name
    if source.suffix.lower() in {".deb", ".rpm"}:
        return name
    if source.suffix.lower() not in {".exe", ".msi", ".msix", ".appimage", ".dmg", ".pkg"}:
        raise policy.ToolError(f"unsupported release asset; declare distribution ZIPs with kind = 'distribution': {source.name}")
    suffix = "-setup.exe" if source.name.endswith("-setup.exe") else source.suffix
    return f"{settings['product']}-{tag[1:]}-{triple(directory, settings, selected)}{suffix}"


def plugins(directory: Path, settings: dict, tag: str, targets: list[str], profile: str) -> list[dict]:
    """Resolve Explicit Shipped Bundles Into Shared Archives And Version-Less Members."""
    declarations = settings.get("plugins", [])
    if not declarations:
        return []
    extension = settings.get("plugin_extension")
    if not isinstance(extension, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", extension):
        raise policy.ToolError("release.plugin_extension must declare the bundle extension without a dot")
    requirement_key = f"requires_{settings['product']}"
    result = []
    names = set()
    for declaration in declarations:
        package = declaration["package"]
        if not isinstance(package, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}", package):
            raise policy.ToolError("invalid shipped plugin package")
        if package.casefold() in names:
            raise policy.ToolError("shipped plugin names collide")
        names.add(package.casefold())
        kind = declaration.get("kind")
        if kind not in {"sidecar", "guest"}:
            raise policy.ToolError("shipped plugin kind must be sidecar or guest")
        requirement = declaration.get(requirement_key)
        if not isinstance(requirement, str) or not requirement.strip() or len(requirement) > 256:
            raise policy.ToolError(f"plugin {requirement_key} must declare its host requirement")
        if kind == "guest" and "targets" in declaration:
            raise policy.ToolError("guest plugins are target-independent; omit targets")
        declared = declaration.get("targets") if kind == "sidecar" else {"any": "any"}
        if (
            not isinstance(declared, dict)
            or not declared
            or not set(declared) <= set(settings["targets"] if kind == "sidecar" else ["any"])
        ):
            raise policy.ToolError("sidecar targets must map declared release targets to Rust ABIs")
        for target in targets if kind == "sidecar" else ["any"]:
            abi = declared.get(target)
            if abi is None:
                continue
            if kind == "sidecar" and abi != triple(directory, settings, target):
                raise policy.ToolError("plugin target differs from the declared release ABI")
            relative = declaration["path"].format(profile=profile, target=target, version=tag[1:], package=package)
            source = policy.inside(directory, relative)
            if source.suffix != f".{extension}" or not source.is_file() or source.is_symlink():
                raise policy.ToolError(f"missing regular shipped plugin bundle: {relative}")
            suffix = ".zip" if target == "any" or target.startswith("windows-") else ".tar.gz"
            name = f"{settings['product']}-{kind}s-{tag[1:]}" + ("" if target == "any" else f"-{abi}") + suffix
            result.append(
                {
                    "package": package,
                    "kind": kind,
                    "requires": requirement,
                    "archive": name,
                    "member": f"{package}.{extension}",
                    "path": relative,
                    "target": target,
                    "triple": abi,
                }
            )
    return result


def plugin_feed(settings: dict, tag: str, bundles: list[dict]) -> dict:
    entries = {}
    for bundle in bundles:
        entry = entries.setdefault(
            bundle["package"],
            {
                "name": bundle["package"],
                "kind": bundle["kind"],
                "version": tag[1:],
                f"requires_{settings['product']}": bundle["requires"],
                "targets": {},
            },
        )
        entry["targets"][bundle["triple"]] = {key: bundle[key] for key in ("archive", "member", "sha256")}
    return {"format_version": 2, "plugins": [entries[name] for name in sorted(entries)]}


def plugin_archives(directory: Path, root: Path, bundles: list[dict]) -> list[Path]:
    """Archive Bundle Bytes Once Per Kind And Target, Hashing The Exact Member Bytes."""
    groups = {}
    for bundle in bundles:
        groups.setdefault((bundle["target"], bundle["archive"]), []).append(bundle)
    outputs = []
    for (target, name), members in sorted(groups.items()):
        destination = policy.inside(root, f"{target}/{name}")
        destination.parent.mkdir(parents=True, exist_ok=True)
        if destination.exists():
            raise policy.ToolError(f"release download names collide: {name}")
        if name.endswith(".zip"):
            with zipfile.ZipFile(destination, "x", compression=zipfile.ZIP_DEFLATED) as archive:
                for bundle in sorted(members, key=lambda item: item["member"]):
                    data = policy.inside(directory, bundle["path"]).read_bytes()
                    bundle["sha256"] = hashlib.sha256(data).hexdigest()
                    # Record A Regular-File Mode; The Default Omits The File Type And Installers Reject The Member.
                    entry = zipfile.ZipInfo(bundle["member"])
                    entry.compress_type = zipfile.ZIP_DEFLATED
                    entry.external_attr = (stat.S_IFREG | 0o644) << 16
                    archive.writestr(entry, data)
        else:
            with tarfile.open(destination, "x:gz") as archive:
                for bundle in sorted(members, key=lambda item: item["member"]):
                    data = policy.inside(directory, bundle["path"]).read_bytes()
                    bundle["sha256"] = hashlib.sha256(data).hexdigest()
                    metadata = tarfile.TarInfo(bundle["member"])
                    metadata.size = len(data)
                    metadata.mode = 0o644
                    archive.addfile(metadata, io.BytesIO(data))
        outputs.append(destination)
    return outputs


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
