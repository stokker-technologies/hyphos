# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Publish A Nightly Run's Existing Packages To The Mutable Nightly Prerelease."""

# === Imports === #

# Standard Library Imports
import json
import os
import re
import sys
import tomllib
import urllib.parse
from datetime import UTC, datetime
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy
from . import layout, registry, run

# Type Checking Imports


# === Public Exports === #

# === Constants === #

TAG = "nightly"
TITLE = "Nightly"
PROFILE = "release"
SUMMARY = (
    "Release-profile build of the `dev` branch, replaced by each scheduled or manual nightly run. "
    "Not a release: unsigned, may change or break at any time."
)
# GitHub Release Immutability Freezes Tags And Assets, Which A Mutable Channel Cannot Survive.
IMMUTABLE = (
    "the nightly release is immutable; the repository owner must disable "
    "Settings > General > Releases > Enable release immutability before nightly can publish"
)

# === Types === #

# === Classes === #

# === Public Functions === #


def publish(directory: Path) -> None:
    settings = policy.policy(directory, "release")
    if settings.get(TAG) is not True:
        raise policy.ToolError(f"release.{TAG} must opt in to channel publication")

    sha, identifier, url = _source()
    if not re.fullmatch(r"[0-9a-f]{40,64}", sha) or not identifier.isdecimal() or run._revision(directory) != sha:
        raise policy.ToolError(f"{TAG} checkout must match the source CI commit")

    source_run = f"[{identifier}]({url})"
    previous = registry.document(settings, f"releases/tags/{TAG}")
    previous_notes = (previous or {}).get("body", "")

    with policy.credential_free(settings, profile=PROFILE):
        run._refuse_overrides(directory)
        content = _notes(directory, settings, sha, source_run, previous_notes)
        run.stage_packages(
            directory, settings, profile=PROFILE, targets=list(settings.get("targets", [])), release_notes=content, channel=TAG
        )

    files = layout.uploads(directory, staged=True)
    notes = json.loads((directory / run.ASSETS / run.SHARED / run.INDEX).read_text(encoding="utf-8"))["notes"]
    _github(directory, settings, files, sha, identifier, notes)


# === Private Functions === #


def _source() -> tuple[str, str, str]:
    """The Commit, Run Identifier And Run URL Of A Scheduled Or Dispatched Run On `dev`."""
    event = os.environ.get("GITHUB_EVENT_NAME")
    if event not in ("schedule", "workflow_dispatch") or os.environ.get("GITHUB_REF") != "refs/heads/dev":
        raise policy.ToolError("nightly publishes only scheduled or dispatched runs on dev")
    identifier = os.environ["GITHUB_RUN_ID"]
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    url = f"{server}/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{identifier}"
    return os.environ["GITHUB_SHA"], identifier, url


def _superseded(release: dict | None, identifier: str, field: str) -> bool:
    previous = re.search(r"(?m)^\| CI Run \| \[([0-9]+)\]", (release or {}).get(field, ""))
    return previous is not None and int(previous[1]) > int(identifier)


def _notes(directory: Path, settings: dict, sha: str, source_run: str, previous: str) -> str:
    repository = settings.get("repository") or os.environ.get("GITHUB_REPOSITORY")
    project = f"https://github.com/{repository}"
    commit = f"{project}/commit/{sha}"
    subject = policy.execute(directory, ["git", "log", "-1", "--format=%s", sha], capture=True).strip().replace("|", "\\|")
    version = policy.policy(directory, "version")["value"]
    lines = [
        SUMMARY,
        "",
        "| | |",
        "|---|---|",
        f"| Commit | [`{sha[:8]}`]({commit}) {subject} |",
        f"| Version | {version} ({PROFILE} profile) |",
    ]
    manifest = directory / "Cargo.toml"
    if manifest.is_file():
        cargo = tomllib.loads(manifest.read_text(encoding="utf-8"))
        dependencies = {
            **cargo.get("workspace", {}).get("dependencies", {}),
            **cargo.get("dependencies", {}),
        }
        for name, dependency in sorted(dependencies.items()):
            if isinstance(dependency, dict) and "git" in dependency:
                url = dependency["git"].removesuffix(".git")
                revision = dependency.get("rev")
                pin = (
                    f"[`{revision[:8]}`]({url}/commit/{revision})" if revision else dependency.get("tag", dependency.get("branch", "HEAD"))
                )
                lines.append(f"| {name.replace('-', ' ').title()} | {pin} (git) |")
    lines.extend(
        [
            f"| Built | {datetime.now(UTC):%Y-%m-%d %H:%M UTC} |",
            f"| CI Run | {source_run} |",
            "",
            "### Use It",
            "",
        ]
    )
    lines.extend(
        [
            "Tools through mise:",
            "",
            "```toml",
            f'[tools."github:{repository}"]',
            f'version = "{TAG}"',
            "```",
            "",
        ]
    )
    dependency = settings["product"] + ' = { git = "' + project + '", branch = "dev" }'
    lines.extend(["Libraries through Cargo:", "", "```toml", dependency, "```", ""])
    previous_commit = re.search(r"/commit/([0-9a-f]{40,64})\)", previous)
    if previous_commit and previous_commit[1] != sha:
        revision = previous_commit[1]
        try:
            present = policy.execute(
                directory,
                ["git", "rev-parse", "--verify", "--quiet", revision + "^{commit}"],
                capture=True,
            )
        except policy.ToolError:
            present = ""
        if present.strip() == revision:
            changes = policy.execute(
                directory,
                ["git", "log", "--format=- %s", "-20", f"{revision}..{sha}"],
                capture=True,
            )
            lines.extend(["### Changes Since The Previous Build", "", changes.strip(), ""])
    lines.append("The tag and source archives identify this build; use the commit link for its permanent revision.")
    return "\n".join(lines) + "\n"


def _github(
    directory: Path,
    settings: dict,
    files: list[dict],
    sha: str,
    identifier: str,
    notes: str,
) -> None:
    previous = registry.document(settings, f"releases/tags/{TAG}")
    if _superseded(previous, identifier, "body"):
        print("nightly superseded by a newer published run")
        return
    if previous and previous.get("immutable"):
        raise policy.ToolError(IMMUTABLE)
    # The Job Token Cannot Create A Ref Whose Workflows Differ From Dev's Without The Workflows Permission.
    if _workflows_moved(settings, sha):
        print(f"{TAG} superseded by a dev workflow change; the next nightly publishes")
        return

    # Stage A Complete Replacement As A Separate Draft; The Published Channel Stays Untouched Until The Swap.
    staged = registry.document(
        settings,
        "releases",
        "POST",
        {
            "tag_name": f"{TAG}-{identifier}",
            "target_commitish": sha,
            "name": TITLE,
            "body": notes,
            "prerelease": True,
            "draft": True,
            "make_latest": "false",
        },
    )
    endpoint = f"releases/{staged['id']}"
    try:
        for item in files:
            _upload(directory, settings, endpoint, item)
        _verify_assets(settings, endpoint, files, "upload inventory is incomplete")
    except Exception:
        _discard(settings, staged["id"])
        raise

    # Swap: Move The Tag, Release It From The Previous Channel, Then Publish The Staged Draft.
    # Updating A Ref Across Workflow Changes Needs The Workflows Permission The Job Token Cannot Hold;
    # Recreating The Tag Does Not.
    reference = registry.document(settings, f"git/ref/tags/{TAG}")
    original = (reference or {}).get("object", {}).get("sha")
    try:
        _point_tag(settings, original, sha)
        if previous:
            registry.document(settings, f"releases/{previous['id']}", "PATCH", {"draft": True})
        registry.document(
            settings,
            endpoint,
            "PATCH",
            {"tag_name": TAG, "target_commitish": sha, "draft": False},
        )
        published = registry.document(settings, f"releases/tags/{TAG}")
        if (
            not published
            or published.get("id") != staged["id"]
            or published.get("tag_name") != TAG
            or published.get("target_commitish") != sha
            or published.get("draft") is not False
            or published.get("prerelease") is not True
        ):
            raise policy.ToolError(f"{TAG} publication could not be verified at releases/tags/{TAG}")
        _verify_assets(settings, f"releases/{published['id']}", files, "published asset inventory differs from the staged downloads")
    except Exception:
        _restore(settings, staged["id"], previous, original)
        raise
    if published.get("immutable"):
        raise policy.ToolError(IMMUTABLE)

    # Retire The Replaced Release And Every Draft Interrupted Runs Left Behind.
    for release in registry.pages(settings, "releases"):
        if release.get("id") != staged["id"] and (release.get("draft") is True and release.get("name") == TITLE):
            registry.request(settings, f"releases/{release['id']}", "DELETE")


def _workflows_moved(settings: dict, sha: str) -> bool:
    """Whether Dev's Head Now Carries Different Workflow Files Than The Build Commit."""
    head = registry.document(settings, "git/ref/heads/dev")["object"]["sha"]
    return head != sha and _workflows(settings, head) != _workflows(settings, sha)


def _workflows(settings: dict, revision: str) -> str | None:
    entries = registry.document(settings, f"contents/.github?ref={revision}") or []
    return next((entry["sha"] for entry in entries if entry["name"] == "workflows" and entry["type"] == "dir"), None)


def _upload(directory: Path, settings: dict, endpoint: str, item: dict) -> None:
    """Upload One Download, Replacing A Partial Asset Of The Same Name Left By A Failed Attempt."""
    path = policy.inside(directory, item["path"])
    name = urllib.parse.quote(item["name"], safe="")
    for attempt in range(1, registry.RETRY_ATTEMPTS + 1):
        try:
            registry.request(
                settings,
                f"{endpoint}/assets?name={name}",
                "POST",
                path.read_bytes(),
                binary=True,
                upload=True,
            )
            return
        except policy.ToolError:
            if attempt == registry.RETRY_ATTEMPTS:
                raise
            for asset in registry.pages(settings, f"{endpoint}/assets"):
                if asset["name"] == item["name"]:
                    registry.request(settings, f"releases/assets/{asset['id']}", "DELETE")


def _verify_assets(settings: dict, endpoint: str, files: list[dict], failure: str) -> None:
    assets = registry.pages(settings, f"{endpoint}/assets")
    actual = {asset["name"]: asset["size"] for asset in assets}
    expected = {item["name"]: item["size"] for item in files}
    if (
        len(assets) != len(files)
        or actual != expected
        or "SHA256SUMS" not in actual
        or any(asset.get("state") != "uploaded" for asset in assets)
    ):
        raise policy.ToolError(f"{TAG} {failure}")
    digests = {item["name"]: "sha256:" + item["sha256"] for item in files}
    if any(asset.get("digest") not in (None, digests[asset["name"]]) for asset in assets):
        raise policy.ToolError(f"{TAG} upload digest differs")


def _point_tag(settings: dict, current: str | None, sha: str) -> None:
    if current == sha:
        return
    if current is not None:
        registry.request(settings, f"git/refs/tags/{TAG}", "DELETE")
    registry.document(settings, "git/refs", "POST", {"ref": f"refs/tags/{TAG}", "sha": sha})


def _discard(settings: dict, release: int) -> None:
    try:
        registry.request(settings, f"releases/{release}", "DELETE")
    except policy.ToolError as error:
        print(f"nightly: the staged draft remains for the next run to retire: {error}", file=sys.stderr)


def _restore(settings: dict, staged: int, previous: dict | None, original: str | None) -> None:
    """Return The Channel To The Previous Release After A Failed Swap; Report What Could Not Be Undone."""
    steps = [lambda: registry.document(settings, f"releases/{staged}", "PATCH", {"draft": True})]
    if original is not None:
        steps.append(lambda: _point_tag(settings, _tag(settings), original))
    if previous:
        steps.append(
            lambda: registry.document(
                settings,
                f"releases/{previous['id']}",
                "PATCH",
                {"tag_name": TAG, "draft": False},
            )
        )
    steps.append(lambda: _discard(settings, staged))
    for step in steps:
        try:
            step()
        except policy.ToolError as error:
            print(f"nightly: restoring the previous channel failed: {error}", file=sys.stderr)


def _tag(settings: dict) -> str | None:
    reference = registry.document(settings, f"git/ref/tags/{TAG}")
    return (reference or {}).get("object", {}).get("sha")


# === Entry Point === #

if __name__ == "__main__":
    try:
        publish(policy.root())
    except (policy.ToolError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"nightly: {error}", file=sys.stderr)
        raise SystemExit(1) from error
