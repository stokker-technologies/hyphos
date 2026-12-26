# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Skip Only A Complete Published Nightly Of The Current Commit."""

# === Imports === #

# Standard Library Imports
import os
import sys
from pathlib import Path

# Third Party Imports

# Local Imports
from .. import policy
from ..package.product import wheel_inventory
from ..release import layout, nightly, registry, run

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #


def fresh(settings: dict, version: str, release: dict, tagged: str | None, sha: str) -> bool:
    """Whether The Published Nightly Is This Commit's And Carries Every Download A Nightly Stages."""
    if release.get("draft", True) or not release.get("prerelease") or tagged != sha:
        return False
    if f"/commit/{sha})" not in release.get("body", ""):
        return False
    assets = {item["name"] for item in release.get("assets", []) if item.get("state") == "uploaded" and item.get("size", 0) > 0}
    product = settings["product"]
    required = {run.INDEX, run.SUMS, f"{product}-compliance-{version}.zip"}
    required |= {
        item["name"].format(product=product, version=version, target=item.get("target", ""))
        for item in settings.get("assets", [])
        if "name" in item
    }
    if not required <= assets:
        return False
    executables = set()
    for name in assets:
        try:
            kind = layout.classify(settings, name)
        except policy.ToolError:
            continue
        if kind["kind"] == "cli" and name.startswith(f"{product}-cli-{version}-"):
            executables.add(f"{kind['os']}-{kind['arch']}")
    if not set(settings["targets"]) <= executables:
        return False
    try:
        wheel_inventory(sorted(assets), settings["targets"], version)
    except ValueError:
        return False
    return True


def main() -> None:
    directory = policy.root()
    settings = policy.policy(directory, "release")
    version = policy.policy(directory, "version")["value"]
    sha = os.environ["GITHUB_SHA"]
    # Read The Published Release; A Tag Alone Does Not Establish Publication. Only A Missing Release Answers None.
    release = registry.document(settings, f"releases/tags/{nightly.TAG}")
    build = release is None or not fresh(settings, version, release, registry.remote_tag(settings, nightly.TAG), sha)

    # Workflow Concurrency Serializes Duplicate Runs; A Queued Run Cannot Suppress This One.
    destination = Path(os.environ["GITHUB_OUTPUT"])
    destination.write_text(f"build={str(build).lower()}\n", encoding="utf-8")
    print("Build Nightly" if build else "Published Nightly Is Current")


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    try:
        main()
    except policy.ToolError as error:
        print(f"nightly freshness: restore access to the nightly release before retrying: {error}", file=sys.stderr)
        raise SystemExit(1) from error
