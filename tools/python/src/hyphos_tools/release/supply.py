# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Audit The Locked Dependencies Against The RustSec Advisories, Applying Only Reviewed Exceptions"""

# === Imports === #

# Standard Library Imports
import json
import subprocess
import sys
import tomllib
from datetime import UTC, date, datetime
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy
from ..process import spawn_flags

# Type Checking Imports

# === Public Exports === #

# === Constants === #

EXCEPTIONS = "tools/config/supply-chain-exceptions.toml"
FIELDS = {"id": str, "package": str, "version": str, "reason": str, "owner": str, "expires": date}

# === Types === #

# === Classes === #

# === Public Functions === #


def exceptions(directory: Path) -> list[dict]:
    """The Accepted Advisories, Each With Its Reason, Owner And End Date."""
    document = tomllib.loads((directory / EXCEPTIONS).read_text(encoding="utf-8"))
    if unknown := set(document) - {"advisory"}:
        raise policy.ToolError(f"{EXCEPTIONS}: unknown tables: {', '.join(sorted(unknown))}")
    entries = document.get("advisory", [])
    for entry in entries:
        for field, kind in FIELDS.items():
            if not entry.get(field) or not isinstance(entry[field], kind):
                raise policy.ToolError(f"{EXCEPTIONS}: {entry.get('id', 'an exception')} needs {field}")
    return entries


def audit(directory: Path) -> dict:
    """The Report Of cargo-audit On Cargo.lock; Finding A Vulnerability Is A Result, Not A Failure."""
    result = subprocess.run(
        ["cargo", "audit", "--json"],
        creationflags=spawn_flags(),
        cwd=directory,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    try:
        report = json.loads(result.stdout)
        found = report["vulnerabilities"]["list"]
    except (ValueError, KeyError, TypeError) as error:
        raise policy.ToolError(f"cargo audit failed with exit code {result.returncode}: {result.stderr}") from error
    if result.returncode and not found:
        raise policy.ToolError(f"cargo audit failed with exit code {result.returncode}: {result.stderr}")
    return report


def findings(report: dict, accepted: list[dict], *, today: date | None = None) -> list[dict]:
    """Every Vulnerability With The Unexpired Exception For That Advisory In That Exact Version, If Any."""
    today = datetime.now(UTC).date() if today is None else today
    result = []
    for item in report["vulnerabilities"]["list"]:
        advisory, package = item["advisory"], item["package"]
        identity = (advisory["id"], package["name"], package["version"])
        matches = [
            entry for entry in accepted if (entry["id"], entry["package"], entry["version"]) == identity and entry["expires"] >= today
        ]
        result.append(
            {
                "id": advisory["id"],
                "title": advisory["title"],
                "url": f"https://rustsec.org/advisories/{advisory['id']}",
                "package": package["name"],
                "version": package["version"],
                "exception": matches[0] if matches else None,
            }
        )
    return result


def check(directory: Path) -> None:
    """Refuse A Known Vulnerability Without An Accepted, Unexpired Exception."""
    found = findings(audit(directory), exceptions(directory))
    refused = []
    for item in found:
        entry = item["exception"]
        subject = f"{item['id']} in {item['package']} {item['version']}: {item['title']}"
        if entry is None:
            refused.append(f"  {subject} ({item['url']})")
        else:
            print(f"accepted until {entry['expires']} by {entry['owner']}: {subject}; {entry['reason']}")
    if refused:
        raise policy.ToolError(
            "known vulnerabilities; update the dependency, or record a reviewed exception in " + EXCEPTIONS + ":\n" + "\n".join(refused)
        )
    print(
        f"audit passed: {len(found)} known vulnerabilities, each with an accepted exception"
        if found
        else "audit passed: no known vulnerabilities"
    )


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    try:
        check(policy.root())
    except (policy.ToolError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"audit: {error}", file=sys.stderr)
        raise SystemExit(1) from error
