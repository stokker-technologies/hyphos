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
        if verb == "sync":
            sections = re.split(r"(?m)(^\[.+?\]\s*$)", text)
            for index in range(1, len(sections), 2):
                if sections[index].strip() in ["[package]", "[project]", "[workspace.package]"]:
                    sections[index + 1] = re.sub(
                        r'(?m)^(version\s*=\s*)["\'][^"\']+["\']',
                        lambda match: match.group(1) + json.dumps(target),
                        sections[index + 1],
                    )
            text = "".join(sections)
            if versions(text) != [target] * len(current):
                raise policy.ToolError(f"could not synchronize version: {name}")
            pending.append((path, text))
    for path, text in pending:
        path.write_text(text, encoding="utf-8", newline="")
    sibling_pins(directory, verb, target)


def sibling_pins(directory: Path, verb: str, target: str) -> None:
    """Synchronize Exact Local Sibling Requirements, Including Renames And Target Tables."""
    if not (directory / "Cargo.toml").is_file():
        return
    metadata = json.loads(policy.execute(directory, ["cargo", "metadata", "--no-deps", "--format-version", "1"], capture=True))
    members = set(metadata["workspace_members"])
    siblings = {item["name"]: Path(item["manifest_path"]).resolve() for item in metadata["packages"] if item["id"] in members}
    manifests = set(siblings.values())
    manifests.add((directory / "Cargo.toml").resolve())
    pending = []
    for manifest in sorted(manifests):
        if not manifest.is_relative_to(directory.resolve()):
            raise policy.ToolError("workspace manifest must stay inside the repository")
        text = manifest.read_text(encoding="utf-8", newline="")
        document = tomllib.loads(text)
        sections = re.split(r"(?m)(^\[[^\r\n]+\][ \t]*(?:#[^\r\n]*)?\r?$)", text)
        for index in range(1, len(sections), 2):
            header = sections[index].strip()
            if header.startswith("[["):
                continue
            # Let TOML parse quoted target predicates and quoted dependency aliases.
            keys = _table_keys(header)
            table = document
            for key in keys:
                table = table[key]
            inline = keys[-1] in {"dependencies", "dev-dependencies", "build-dependencies"}
            separate = len(keys) > 1 and keys[-2] in {"dependencies", "dev-dependencies", "build-dependencies"}
            if not inline and not separate:
                continue
            for alias, dependency in table.items() if inline else [(keys[-1], table)]:
                literal = isinstance(dependency, str)
                if literal:
                    dependency = {"version": dependency}
                if not isinstance(dependency, dict) or "git" in dependency or "registry" in dependency:
                    continue
                sibling = siblings.get(dependency.get("package", alias))
                if "path" in dependency:
                    sibling = (manifest.parent / dependency["path"] / "Cargo.toml").resolve()
                pin = dependency.get("version", "")
                if sibling not in manifests or not isinstance(pin, str) or not pin:
                    continue
                exact = pin.startswith("=")
                if not exact and pin != policy.policy(directory, "version").get("value"):
                    continue
                expected = ("=" if exact else "") + target
                if verb == "check" and exact and pin != expected:
                    raise policy.ToolError(f"{manifest.relative_to(directory)}: sibling {alias} pin {pin} differs from {expected}")
                if verb != "sync":
                    continue
                body = sections[index + 1]
                alias_pattern = "(?:" + re.escape(alias) + '|"' + re.escape(alias) + '"|\\x27' + re.escape(alias) + r"\x27)"
                if literal:
                    pattern = r"(?m)^([ \t]*" + alias_pattern + r'\s*=\s*)["\x27][^"\x27]*["\x27]'
                    body, count = re.subn(pattern, lambda match, expected=expected: match[1] + json.dumps(expected), body)
                elif inline:
                    pattern = (
                        r"(?ms)^([ \t]*(?:"
                        + re.escape(alias)
                        + r'|"'
                        + re.escape(alias)
                        + r'"|\x27'
                        + re.escape(alias)
                        + r"\x27)\s*=\s*\{)(.*?)(\})"
                    )

                    def replace(match, expected=expected):
                        updated = re.sub(
                            r'(\bversion\s*=\s*)["\x27][^"\x27]*["\x27]', lambda value: value[1] + json.dumps(expected), match[2]
                        )
                        return match[1] + updated + match[3]

                    body, count = re.subn(pattern, replace, body)
                else:
                    body, count = re.subn(
                        r'(?m)^(version\s*=\s*)["\x27][^"\x27]*["\x27]',
                        lambda match, expected=expected: match[1] + json.dumps(expected),
                        body,
                    )
                if count != 1:
                    raise policy.ToolError(f"could not synchronize sibling pin {alias} in {manifest}")
                sections[index + 1] = body
        pending.append((manifest, "".join(sections)))
    if verb == "sync":
        for path, text in pending:
            path.write_text(text, encoding="utf-8", newline="")


# === Private Functions === #


def _table_keys(header: str) -> list[str]:
    parsed = tomllib.loads(header + "\n__release_pin_marker__ = true")
    keys = []
    while "__release_pin_marker__" not in parsed:
        key = next(iter(parsed))
        keys.append(key)
        parsed = parsed[key]
    return keys


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(policy.main("version", ["check", "sync"], run))
