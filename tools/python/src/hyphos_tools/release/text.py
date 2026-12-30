# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Write The Release Text: A Downloads Table From The Published Files, Then The Changelog"""

# === Imports === #

# Standard Library Imports
import html
import re

# Third Party Imports
# Local Imports
from .. import policy
from . import layout

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Column Order Follows This Table; Only Systems With A File Get A Column.
SYSTEMS = {
    "x86_64-pc-windows-msvc": "Windows x64",
    "x86_64-unknown-linux-gnu": "Linux x64",
}
ROWS = {"cli": "Command Line", "firmware": "Firmware", "checksums": "Checksums", "compliance": "Compliance"}
NOTHING = "None to report."

# === Types === #

# === Classes === #

# === Public Functions === #


def table(settings: dict, tag: str, version: str, names: list[str]) -> str:
    """One Column Per System And Processor, One Row Per Kind Of Download; A File For No Single System Spans All Columns."""
    cells: dict[str, dict[str | None, list[tuple[str, str]]]] = {row: {} for row in ROWS}
    for name in sorted(names):
        row, target, label = _classify(settings["product"], version, name)
        cells[row].setdefault(target, []).append((label, layout.download_url(settings, tag, name)))
    columns = [target for target in SYSTEMS if any(target in row for row in cells.values())]
    lines = ["<table>", "<tr><th></th>" + "".join(f"<th>{SYSTEMS[target]}</th>" for target in columns) + "</tr>"]
    for row, files in cells.items():
        if not files:
            continue
        line = f'<tr><th align="left">{ROWS[row]}</th>'
        if None in files:
            line += f'<td align="center" colspan="{max(len(columns), 1)}">{_links(files[None])}</td>'
        else:
            line += "".join(f'<td align="center">{_links(files.get(target, []))}</td>' for target in columns)
        lines.append(line + "</tr>")
    return "\n".join([*lines, "</table>"])


def changelog(notes: str, found: list[dict]) -> str:
    """The Notes Without Their Version Heading, Naming Under Security Every Vulnerability That Is Still Open."""
    notes = re.sub(r"\A## .*\n+", "", notes).strip()
    if not notes.startswith("### Security\n"):
        raise policy.ToolError("release notes must open with a Security section")
    if not found:
        return notes + "\n"
    entries = []
    for item in found:
        reason = f" {item['exception']['reason']}" if item["exception"] else ""
        entries.append(f"- Still open: {item['title']} in {item['package']} {item['version']} ([{item['id']}]({item['url']})).{reason}")
    security, separator, rest = notes.partition("\n### ")
    fixed = security.removeprefix("### Security\n").replace(NOTHING, "").strip()
    section = "\n".join(["### Security", "", *([fixed] if fixed else []), *entries])
    return section + (f"\n\n### {rest}" if separator else "") + "\n"


def body(settings: dict, tag: str, version: str, names: list[str], changes: str) -> str:
    return f"## Downloads\n\n{table(settings, tag, version, names)}\n\n## Changelog\n\n{changes}"


# === Private Functions === #


def _classify(product: str, version: str, name: str) -> tuple[str, str | None, str]:
    """The Row, System And Link Text Of One Published File, Read From Its Name."""
    if name == layout.SUMS:
        return "checksums", None, name
    if name == layout.SIGNATURE:
        return "checksums", None, ".minisig"
    match = re.fullmatch(rf"{re.escape(product)}-([a-z]+)-{re.escape(version)}(?:-([a-z0-9_-]+))?(\.zip|\.tar\.gz)", name)
    if match is None or match[1] not in ROWS:
        raise policy.ToolError(f"{name} does not follow <product>-<part>-<version>-<target>.<extension>")
    part, target, extension = match.groups()
    if target in SYSTEMS:
        if extension != (".zip" if "-windows-" in target else ".tar.gz"):
            raise policy.ToolError(f"{name}: Windows downloads are .zip and the others .tar.gz")
        return part, target, extension
    if target not in (None, layout.FIRMWARE_TRIPLE) or extension != ".zip":
        raise policy.ToolError(f"{name}: declare its system in the downloads table")
    return part, None, extension


def _links(files: list[tuple[str, str]]) -> str:
    return "<br>".join(f'<a href="{html.escape(url)}">{html.escape(label)}</a>' for label, url in files)


# === Entry Point === #
