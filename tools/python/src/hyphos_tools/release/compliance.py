# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Assemble The Compliance Archive: Licenses, Component Lists, The Dependency Audit And The Test Summary"""

# === Imports === #

# Standard Library Imports
import hashlib
import io
import json
import shutil
import stat
import tarfile
import zipfile
from pathlib import Path
from xml.etree import ElementTree

# Third Party Imports
# Local Imports
from .. import policy, temporary
from . import supply

# Type Checking Imports

# === Public Exports === #

# === Constants === #

NOTICES = ("NOTICE", "THIRD-PARTY-NOTICES")
LICENSES = "licenses"

# === Types === #

# === Classes === #

# === Public Functions === #


def generate(directory: Path, product: str, triples: list[str], output: Path) -> None:
    """Inventory Cargo's Locked Graph For Each Shipped ABI And Collect Every Selected Package's License Text."""
    selected_packages: dict[str, dict] = {}
    for abi in triples:
        command = ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", abi]
        metadata = json.loads(policy.execute(directory, command, capture=True))
        nodes = metadata["resolve"]["nodes"]
        selected = {node["id"] for node in nodes}
        references = {
            item["id"]: f"cargo:{item['name']}@{item['version']}:"
            + hashlib.sha256((item.get("source") or "workspace").encode()).hexdigest()[:12]
            for item in metadata["packages"]
            if item["id"] in selected
        }
        components = []
        for item in sorted(metadata["packages"], key=lambda entry: entry["id"]):
            if item["id"] not in selected:
                continue
            selected_packages.setdefault(item["id"], item)
            component = {"type": "library", "bom-ref": references[item["id"]], "name": item["name"], "version": item["version"]}
            if (item.get("source") or "").startswith("registry+"):
                component["purl"] = f"pkg:cargo/{item['name']}@{item['version']}"
            if item.get("license"):
                component["licenses"] = [{"expression": item["license"]}]
            components.append(component)
        document = {
            "bomFormat": "CycloneDX",
            "specVersion": "1.5",
            "version": 1,
            "metadata": {
                "component": {
                    "type": "application",
                    "name": product,
                    "properties": [
                        {
                            "name": f"{product}:inventory-scope",
                            "value": f"Conservative locked Cargo source graph for {abi}; includes build and development dependencies",
                        }
                    ],
                }
            },
            "components": components,
            "dependencies": [
                {"ref": references[node["id"]], "dependsOn": [references[dependency] for dependency in node["dependencies"]]}
                for node in nodes
            ],
        }
        policy.write_json(output / "components" / f"{abi}.cdx.json", document)
    notices = ["Rust Locked Dependency Notices (Including Build and Development Tools)"]
    for item in sorted(selected_packages.values(), key=lambda entry: (entry["name"], entry["version"])):
        if not (item.get("source") or "").startswith("registry+"):
            continue
        notices.extend([f"{item['name']} {item['version']}", item.get("license") or "See Package License"])
        root = Path(item["manifest_path"]).parent
        sources = {
            path for path in root.iterdir() if path.is_file() and path.name.lower().startswith(("license", "licence", "notice", "copying"))
        }
        if item.get("license_file"):
            sources.add(root / item["license_file"])
        notices.extend(source.read_text(encoding="utf-8", errors="replace") for source in sorted(sources))
    licenses = output / LICENSES
    licenses.mkdir(parents=True)
    for name in ("LICENSE", "NOTICE"):
        shutil.copyfile(directory / name, licenses / name)
    (licenses / "THIRD-PARTY-NOTICES").write_text("\n\n".join(notices) + "\n", encoding="utf-8", newline="\n")


def evidence(directory: Path, settings: dict, version: str, profile: str, output: Path, *, complete: bool) -> list[dict]:
    """Add The Audit, The Test Summary And The README; Returns The Vulnerabilities The Audit Found."""
    security = output / "security"
    security.mkdir()
    report = supply.audit(directory)
    found = supply.findings(report, supply.exceptions(directory))
    policy.write_json(security / "audit.json", report)
    shutil.copyfile(directory / supply.EXCEPTIONS, security / "accepted-exceptions.toml")
    shutil.copyfile(directory / ".github/SECURITY.md", security / "SECURITY.md")
    summary, missing = tests(directory, settings, profile)
    if missing and complete:
        raise policy.ToolError(f"the release has no passing test report for: {', '.join(missing)}")
    (output / "tests").mkdir()
    (output / "tests/summary.md").write_text(summary, encoding="utf-8", newline="\n")
    accepted = sum(item["exception"] is not None for item in found)
    state = f"{len(found)} known vulnerabilities, {accepted} of them accepted" if found else "no known vulnerabilities"
    lines = [
        f"# {settings['product'].title()} {version} Compliance",
        "",
        "| Folder | Contents |",
        "| --- | --- |",
        "| `licenses/` | The license, the trademark notice, and the licenses of every dependency |",
        "| `components/` | One CycloneDX component list per Rust target, including build and development dependencies |",
        f"| `security/` | The dependency audit ({state}), the accepted exceptions, and how to report a problem |",
        "| `tests/` | The automated test results |",
        "",
        "## Left Out",
        "",
        "- The audit covers the Rust dependencies. The Python package has no dependencies of its own.",
        "- Radios, wiring and flashing are tested by hand on real boards, not in these results.",
    ]
    if missing:
        lines.append(f"- No passing result was available when this archive was made for: {', '.join(missing)}.")
    (output / "README.md").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return found


def tests(directory: Path, settings: dict, profile: str) -> tuple[str, list[str]]:
    """Count Every Release Lane's JUnit Report Per Target, Naming The Lanes Without A Passing One."""
    lines = ["# Test Summary", "", "| Tests | System | Passed | Failed | Skipped |", "| --- | --- | --- | --- | --- |"]
    missing = []
    for lane in settings["tests"]:
        for target in settings["targets"]:
            path = directory / "target/tests" / profile / target / lane / "junit.xml"
            if not path.is_file():
                lines.append(f"| {lane} | {target} | No result | | |")
                missing.append(f"{lane} on {target}")
                continue
            cases = list(ElementTree.fromstring(path.read_bytes()).iter("testcase"))
            failed = sum(case.find("failure") is not None or case.find("error") is not None for case in cases)
            skipped = sum(case.find("skipped") is not None for case in cases)
            passed = len(cases) - failed - skipped
            lines.append(f"| {lane} | {target} | {passed} | {failed} | {skipped} |")
            if failed or not passed:
                missing.append(f"{lane} on {target}")
    return "\n".join(lines) + "\n", missing


def package(source: Path, destination: Path) -> None:
    """Archive The Generated Notices And Inventories Under Their Relative Paths."""
    with zipfile.ZipFile(destination, "x", compression=zipfile.ZIP_DEFLATED) as archive:
        for path in sorted(source.rglob("*")):
            if path.is_file():
                _write(archive, path.relative_to(source).as_posix(), path.read_bytes(), 0o644)


def archive(notices: Path, source: Path) -> None:
    """Add The Notices To A Download Archive Before Release Hashing, Preserving Every Other Member And Mode."""
    contents = {name: (notices / name).read_bytes() for name in NOTICES}
    with temporary.directory() as scratch:
        result = scratch / source.name
        if source.name.endswith(".zip"):
            with zipfile.ZipFile(source) as original, zipfile.ZipFile(result, "w", compression=zipfile.ZIP_DEFLATED) as output:
                for entry in original.infolist():
                    if entry.filename not in contents:
                        output.writestr(entry, original.read(entry))
                for name, data in contents.items():
                    _write(output, name, data, 0o644)
        elif source.name.endswith(".tar.gz"):
            with tarfile.open(source, "r:gz") as original, tarfile.open(result, "w:gz") as output:
                for entry in original.getmembers():
                    if entry.name in contents:
                        continue
                    stream = original.extractfile(entry) if entry.isfile() else None
                    try:
                        output.addfile(entry, stream)
                    finally:
                        if stream is not None:
                            stream.close()
                for name, data in contents.items():
                    info = tarfile.TarInfo(name)
                    info.size = len(data)
                    info.mode = 0o644
                    output.addfile(info, io.BytesIO(data))
        else:
            raise policy.ToolError(f"notices can only join ZIP or tar.gz downloads: {source.name}")
        shutil.copyfile(result, source)


# === Private Functions === #


def _write(archive: zipfile.ZipFile, name: str, data: bytes, mode: int) -> None:
    info = zipfile.ZipInfo(name)
    info.create_system = 3
    info.external_attr = (stat.S_IFREG | mode) << 16
    info.compress_type = zipfile.ZIP_DEFLATED
    archive.writestr(info, data)


# === Entry Point === #
