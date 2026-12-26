# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Check And Synchronize Declared Static Package Versions"""

# === Imports === #

# Standard Library Imports
import json
import re
import tomllib
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy

# Type Checking Imports

# === Public Exports === #

# === Constants === #

VERSION = r"[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?"

# === Types === #

# === Classes === #

# === Public Functions === #


def versions(text: str) -> list[str]:
    value = tomllib.loads(text)
    tables = [value.get("package", {}), value.get("project", {}), value.get("workspace", {}).get("package", {})]
    return [table["version"] for table in tables if isinstance(table.get("version"), str)]


def stale_pins(text: str, target: str) -> list[str]:
    """Workspace Dependencies On Local Crates That Do Not Require Exactly The Target Version."""
    dependencies = tomllib.loads(text).get("workspace", {}).get("dependencies", {})
    return [
        name
        for name, dependency in dependencies.items()
        if isinstance(dependency, dict) and "path" in dependency and dependency.get("version") != "=" + target
    ]


def run(directory: Path, verb: str, *, value: str | None = None) -> None:
    settings = policy.policy(directory, "version")
    target = value or settings.get("value")
    if not isinstance(target, str) or re.fullmatch(VERSION, target) is None:
        raise policy.ToolError("version.value must declare a semantic version")
    paths = settings.get("files", ["Cargo.toml"])
    pending = []
    for name in paths:
        path = policy.inside(directory, name)
        text = path.read_text(encoding="utf-8", newline="")
        current = versions(text)
        if not current:
            raise policy.ToolError(f"no static version found: {name}")
        if verb == "check" and any(value != target for value in current):
            raise policy.ToolError(f"{name}: versions {current} differ from {target}")
        if verb == "check" and (stale := stale_pins(text, target)):
            raise policy.ToolError(f"{name}: pin workspace crates to ={target}: {', '.join(stale)}")
        if verb == "sync":
            sections = re.split(r"(?m)(^\[.+?\]\s*$)", text)
            for index in range(1, len(sections), 2):
                if sections[index].strip() in ["[package]", "[project]", "[workspace.package]"]:
                    sections[index + 1] = re.sub(
                        r'(?m)^(version\s*=\s*)["\'][^"\']+["\']',
                        lambda match: match.group(1) + json.dumps(target),
                        sections[index + 1],
                    )
            # Workspace crates release together, so each requires its siblings at exactly this version.
            text = re.sub(
                r'(?m)^(\S+\s*=\s*\{.*\bpath\s*=.*\bversion\s*=\s*)"[^"]*"',
                lambda match: match.group(1) + json.dumps("=" + target),
                "".join(sections),
            )
            if stale := stale_pins(text, target):
                raise policy.ToolError(f"{name}: could not pin workspace crates to ={target}: {', '.join(stale)}")
            if versions(text) != [target] * len(current):
                raise policy.ToolError(f"could not synchronize version: {name}")
            pending.append((path, text))
    for path, text in pending:
        path.write_text(text, encoding="utf-8", newline="")


# === Private Functions === #


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(policy.main("version", ["check", "sync"], run))
