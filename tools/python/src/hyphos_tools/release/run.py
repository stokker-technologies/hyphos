# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Prepare, Rehearse, Tag And Publish Releases From The Conventional Commit History"""

# === Imports === #

# Standard Library Imports
import argparse
import base64
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy, temporary
from ..build import paths, screenshots
from ..package import product
from ..package.changelog import notes
from ..process import spawn_flags
from ..test import archive
from . import compliance, layout, pins, registry, signing, supply, text, version

# Type Checking Imports

# === Public Exports === #

# === Constants === #

STABLE = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
# Both Registry Identities Belong To The Protected Native Release Workflow.
RELEASE_WORKFLOW = "release.yml"
SCREENSHOTS_BRANCH = "chore/release-screenshots"
VERBS = [
    "prepare",
    "review",
    "show",
    "rehearse",
    "key",
    "tag",
    "crates",
    "stage",
    "sign",
    "publish",
    "python",
    "finalize",
    "verify",
    "verify-nightly",
]

# release.run's Exit Status When Nothing Warrants A Release, So Refreshing The Standing Review Skips Instead Of Failing.
NOTHING_TO_RELEASE = 3

# === Types === #

# === Classes === #


class NothingToRelease(policy.ToolError):
    """No Conventional Commit Since The Last Release Tag Warrants A New Version."""


# === Public Functions === #


def continuous_integration() -> bool:
    """Whether A CI Runner Executes This Process."""
    return any(os.environ.get(name, "").lower() in {"1", "true"} for name in ("CI", "GITHUB_ACTIONS"))


def release_tag(directory: Path) -> str:
    """The Stable Tag Of The Prepared Version: `v` Plus `[version] value`."""
    value = policy.policy(directory, "version").get("value")
    if not isinstance(value, str) or re.fullmatch(STABLE, value) is None:
        raise policy.ToolError("version.value must declare a stable MAJOR.MINOR.PATCH version")
    return "v" + value


def native_target(settings: dict) -> str:
    selected = paths.target()
    if selected not in settings.get("targets", []):
        raise policy.ToolError(f"native target {selected} is not one of release.targets")
    return selected


def assets(directory: Path, settings: dict, selected: str, version: str, profile: str) -> list[dict]:
    """The Release Downloads Of One Target, From Its Existing Package Of The Profile."""
    declared = [
        {key: item[key].format(profile=profile, target=selected, product=settings["product"], version=version) for key in ("name", "path")}
        for item in settings.get("assets", [])
        if item["target"] == selected
    ]
    declared += product.packaged(directory, profile, selected, version)
    reserved = {layout.SUMS, layout.SIGNATURE, *layout.RESERVED}
    for item in declared:
        if item["name"] in reserved or re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", item["name"]) is None:
            raise policy.ToolError(f"invalid release asset name: {item['name']}")
        source = policy.inside(directory, item["path"])
        if not source.is_file() or source.is_symlink():
            raise policy.ToolError(f"missing regular release asset: {source}")
    return declared


def stage(directory: Path, settings: dict, version: str, targets: list[str], profile: str, *, complete: bool) -> list[dict]:
    """Copy Each Target's Release Downloads Into target/release-assets/<target>/; Compliance, SHA256SUMS And The Changelog Into any/."""
    root = _root(directory)
    # Only the staged targets and the shared files are replaced; another target's staging stays untouched.
    for owned in [*targets, layout.SHARED]:
        destination = policy.inside(root, owned)
        if destination == root or destination.is_symlink():
            raise policy.ToolError("unsafe release staging target")
        if destination.exists():
            shutil.rmtree(destination)
    shared = root / layout.SHARED
    shared.mkdir(parents=True)
    files = []
    with temporary.directory() as evidence:
        # Notices cover every shipped ABI: each host target's executables and the firmware's.
        triples = [layout.triple(directory, selected) for selected in targets]
        triples += sorted({layout.FIRMWARE_TRIPLE} - set(triples))
        compliance.generate(directory, settings["product"], triples, evidence)
        found = compliance.evidence(directory, settings, version, profile, evidence, complete=complete)
        for selected in targets:
            # Only the native target's executables can run here; other targets arrive verified by their Package jobs.
            if selected == paths.target():
                product.verify(directory, profile, selected)
            (root / selected).mkdir(parents=True)
            for asset in assets(directory, settings, selected, version, profile):
                # Downloads publish side by side, so a name must be unique across every target.
                if any(item["name"].casefold() == asset["name"].casefold() for item in files):
                    raise policy.ToolError(f"release download names collide across targets: {asset['name']}")
                destination = policy.inside(root / selected, asset["name"])
                shutil.copyfile(policy.inside(directory, asset["path"]), destination)
                compliance.archive(evidence / compliance.LICENSES, destination)
                files.append(layout.describe(directory, destination))
        bundle = shared / f"{settings['product']}-compliance-{version}.zip"
        compliance.package(evidence, bundle)
        files.append(layout.describe(directory, bundle))
    (shared / layout.CHANGELOG).write_text(text.changelog(notes(directory, "v" + version), found), encoding="utf-8", newline="\n")
    (shared / layout.SUMS).write_text("".join(f"{item['sha256']}  {item['name']}\n" for item in files), encoding="utf-8", newline="\n")
    files.append(layout.describe(directory, shared / layout.SUMS))
    layout.upload_manifest(directory, version, files)
    return files


def release_text(directory: Path, settings: dict, tag: str) -> str:
    """The Release Text Of The Staged Uploads Under One Tag."""
    changes = (_root(directory) / layout.SHARED / layout.CHANGELOG).read_text(encoding="utf-8")
    names = [item["name"] for item in layout.uploads(directory)]
    return text.body(settings, tag, layout.version(directory), names, changes)


def next_version(directory: Path) -> str:
    """The Version A Nightly's Files Carry: The Next Release's, So They Never Share A Name With A Published One."""
    current = release_tag(directory)[1:]
    try:
        return planned_version(directory, current)
    except NothingToRelease:
        major, minor, patch = current.split(".")
        return f"{major}.{minor}.{int(patch) + 1}"


def planned_version(directory: Path, current: str) -> str:
    """The Current Version Before Its First Tag, Else git-cliff's Configured Automatic Version."""
    if not policy.execute(directory, ["git", "tag", "--list", "v" + current], capture=True).strip():
        return current
    # Every planned release bumps the patch, as tools/config/cliff.toml [bump] declares.
    command = ["git-cliff", "--config", "tools/config/cliff.toml", "--bumped-version"]
    planned = policy.execute(directory, command, capture=True).strip().removeprefix("v")
    if planned == current:
        since = policy.execute(directory, ["git", "log", "--format=%h %s", f"v{current}..HEAD"], capture=True).strip()
        listing = "\n".join("  " + line for line in since.splitlines()) or "  (no commits)"
        raise NothingToRelease(f"v{current} is released and no Conventional Commit since warrants a new version; commits since:\n{listing}")
    return planned


def prepare(directory: Path, settings: dict) -> None:
    """Bump Every Version Carrier And Regenerate Release Inputs In The Working Tree."""
    if policy.execute(directory, ["git", "status", "--porcelain"], capture=True).strip():
        raise policy.ToolError("prepare requires clean committed source")
    _require_publication(directory, settings)
    current = release_tag(directory)[1:]
    planned = planned_version(directory, current)
    if re.fullmatch(STABLE, planned) is None:
        raise policy.ToolError(f"the next version is not a stable version: {planned}")
    version.run(directory, "sync", value=planned)
    _policy_version(directory, planned)
    # tools/project.toml declares every lock file's refresh; nothing is guessed from tracked files.
    for command in settings.get("lock_commands", []):
        policy.execute(directory, policy.command(command, "release.lock_commands"))
    print(f"Prepared v{planned}; review the changes, or let Release / Prepare refresh the standing release review")


def review(directory: Path, settings: dict) -> None:
    """Commit The Prepared Tree To release/v<version> And Open Or Refresh Its Review Into dev With The Release Token.

    The Review Stays Open Until A Maintainer Merges It; That Merge Is The Release.
    """
    token = os.environ.get("RELEASE_TOKEN", "")
    if not continuous_integration() or not token:
        raise policy.ToolError("the release review opens from Release / Prepare with the RELEASE_TOKEN secret")
    tag = release_tag(directory)
    version.run(directory, "check")
    branch = registry.RELEASE_BRANCH + tag
    os.environ["GH_TOKEN"] = token
    title = f"chore(release): prepare {tag}"
    current = None
    for open_review in registry.open_releases(settings):
        if open_review["head"]["ref"] == branch:
            current = open_review
            continue
        # A Newer Version Supersedes The Standing Review Of An Older One.
        registry.close_review(settings, open_review)
        registry.delete_branch(settings, open_review["head"]["ref"])
    policy.execute(directory, ["git", "add", "--all"])
    _commit_review(directory, settings, branch, title)
    _open_review(directory, settings, current, branch, title, notes(directory, tag, tagged=False))


def show(directory: Path, settings: dict) -> None:
    """Bring The Published Release's Freshly Drawn Screenshots To dev In Their Own Small Review."""
    token = os.environ.get("RELEASE_TOKEN", "")
    if not continuous_integration() or not token:
        raise policy.ToolError("the screenshots review opens from Release / Screenshots with the RELEASE_TOKEN secret")
    tag = release_tag(directory)
    registry.require_tag(directory, tag)
    screenshots.check(directory)
    os.environ["GH_TOKEN"] = token
    title = f"chore(release): show {tag} in the screenshots"
    # One Branch Serves Every Release, So An Unmerged Review Of An Older One Is Refreshed In Place.
    current = next(iter(registry.open_reviews(settings, SCREENSHOTS_BRANCH)), None)
    policy.execute(directory, ["git", "add", "--all", "--", screenshots.OUTPUT])
    _commit_review(directory, settings, SCREENSHOTS_BRANCH, title)
    body = f"The node screens and command output as {tag} draws them, taken by Release / Screenshots after its publication.\n"
    _open_review(directory, settings, current, SCREENSHOTS_BRANCH, title, body)


def stage_packages(
    directory: Path, settings: dict, *, profile: str, targets: list[str], channel: str = "stable", complete: bool = False
) -> None:
    """Stage Every Target's Packages Like A Release And Run The Native Download From Them."""
    version.run(directory, "check")
    name = next_version(directory) if channel == "nightly" else release_tag(directory)[1:]
    root = _root(directory)
    missing = [selected for selected in targets if not (directory / "target/package" / profile / selected).is_dir()]
    if missing:
        raise policy.ToolError(f"{profile} packages are missing for release targets: {', '.join(missing)}")
    stage(directory, settings, name, targets, profile, complete=complete)
    files = layout.uploads(directory, staged=True)
    _checksums(root / layout.SHARED / layout.SUMS, {item["name"]: item for item in files})
    native = paths.target()
    if native in targets:
        # The staged bytes themselves run, from an isolated directory, exactly as a user's download would.
        product.verify(directory, profile, native, root / native, name)
    print(f"staged {len(files) - 1} download(s) and {layout.SUMS} for {', '.join(targets)} in {root.relative_to(directory)}")


def stage_release(directory: Path, settings: dict) -> None:
    """Stage Every Target From The Protected Release Tag, Ready To Sign And Publish."""
    registry.require_tag(directory, release_tag(directory))
    pins.check(directory)
    _refuse_overrides(directory)
    targets = list(settings.get("targets", []))
    if not targets:
        raise policy.ToolError("release.targets must declare the required OS/architecture targets")
    stage_packages(directory, settings, profile=policy.profile(), targets=targets, complete=True)


def publish(directory: Path, settings: dict) -> None:
    """Draft The Release With Exactly The Staged Downloads From The Protected Release Tag."""
    tag = release_tag(directory)
    sha = _revision(directory)
    registry.require_tag(directory, tag)
    files = layout.uploads(directory, staged=True)
    names = {item["name"] for item in files}
    if layout.version(directory) != tag[1:]:
        raise policy.ToolError("the staged downloads belong to another version")
    if signing.public_key(settings) is not None and layout.SIGNATURE not in names:
        raise policy.ToolError(f"{layout.SUMS} is not signed; run release:publish:sign first")
    state = {"sha": sha, "tag": tag, "name": tag, "files": {}}
    release = registry.draft(settings, tag, sha, release_text(directory, settings, tag))
    state["release_id"] = release["id"]
    destination = _root(directory) / layout.SHARED / layout.STATE
    for item in files:
        data = _bytes(directory, item)
        state["files"][item["name"]] = {**item, "endpoint": registry.upload(settings, release["id"], item, data)}
        policy.write_json(destination, state)
    policy.write_json(destination, state)


def finalize(directory: Path, settings: dict) -> None:
    """Verify Every Manifest Download Before Making The Release Visible."""
    root = _root(directory)
    state = json.loads((root / layout.SHARED / layout.STATE).read_text(encoding="utf-8"))
    if state.get("sha") != _revision(directory) or state.get("tag") != release_tag(directory):
        raise policy.ToolError("the staged publication belongs to another revision or version")
    inventory = {item["name"]: item for item in layout.uploads(directory, staged=True)}
    if set(inventory) != set(state["files"]) or any(
        any(entry.get(key) != value for key, value in inventory[name].items()) for name, entry in state["files"].items()
    ):
        raise policy.ToolError("publication state differs from upload.json")
    for item in state["files"].values():
        registry.verify_download(settings, item["endpoint"], item)
    if registry.remote_tag(settings, state["tag"]) != state["sha"]:
        raise policy.ToolError("the release tag is absent or identifies another revision")
    current = registry.document(settings, f"releases/{state['release_id']}")
    if not isinstance(current, dict) or not current.get("draft") or current.get("tag_name") != state["tag"]:
        raise policy.ToolError("the release is no longer the staged draft; verify it manually")
    listed = {item["name"] for item in registry.pages(settings, f"releases/{state['release_id']}/assets")}
    if listed != set(inventory):
        raise policy.ToolError("draft assets differ from upload.json")
    registry.document(settings, f"releases/{state['release_id']}", "PATCH", {"draft": False})
    visible = registry.document(settings, "releases/tags/" + _quote(state["tag"]))
    if not isinstance(visible, dict) or visible.get("draft") or visible.get("prerelease"):
        raise policy.ToolError("published release visibility cannot be verified")


def verify(directory: Path, settings: dict, *, tag: str | None = None) -> None:
    """After Publication: Download Every Published Asset, Match SHA256SUMS, Install On This Platform."""
    tag = release_tag(directory) if tag is None else tag
    sha = _revision(directory)
    if registry.remote_tag(settings, tag) != sha:
        raise policy.ToolError(f"{tag} does not identify the checked-out revision")
    inventory = {item["name"]: item for item in layout.uploads(directory)}
    remote = registry.document(settings, "releases/tags/" + _quote(tag))
    if not isinstance(remote, dict) or remote.get("draft") or bool(remote.get("prerelease")) != (tag == "nightly"):
        raise policy.ToolError("release is not published")
    downloads = {item["name"]: f"releases/assets/{item['id']}" for item in registry.pages(settings, f"releases/{remote['id']}/assets")}
    if set(downloads) != set(inventory):
        raise policy.ToolError("published downloads differ from upload.json")
    with temporary.directory() as root:
        for name, item in inventory.items():
            data = registry.verify_download(settings, downloads[name], item)
            policy.inside(root, name).write_bytes(data)
        _checksums(root / layout.SUMS, inventory)
        if tag != "nightly":
            signing.verify(directory, settings, root)
        native = native_target(settings)
        product.installed(directory, {**settings, "tag": tag}, root, native, layout.version(directory))
    policy.write_json(directory / "target/state/release-publication.json", {"sha": sha, "tag": tag, "verified": True})


def crates(directory: Path, settings: dict) -> None:
    """Publish Crates From The Protected Tag Job."""
    registry.publish_crates(directory)


def tag(directory: Path, settings: dict) -> None:
    """Tag An Exactly Validated Merged Release Review, Then Fast-Forward main."""
    sha = _revision(directory)
    _tag_event(directory, settings, sha)
    pins.check(directory)
    review = registry.release_review(settings, sha, registry.RELEASE_BRANCH + release_tag(directory))
    if review is None:
        raise policy.ToolError("the revision has no merged release review")
    name = release_tag(directory)
    existing = registry.remote_tag(settings, name)
    if existing and existing != sha:
        raise policy.ToolError(f"{name} already identifies another revision; never move a release tag")
    registry.validated(directory, settings, review, sha)
    token = os.environ.get("RELEASE_TOKEN", "")
    if not token:
        raise policy.ToolError("tagging requires the workflow-triggering RELEASE_TOKEN secret")
    # Reject known divergence before any immutable tag or registry publication can occur.
    remote = _push_remote(settings, token)
    _run(directory, ["git", "fetch", "--quiet", remote, "refs/heads/main"], token)
    if subprocess.run(
        ["git", "merge-base", "--is-ancestor", "FETCH_HEAD", sha],
        stdin=sys.stdin,
        stdout=sys.stdout,
        stderr=sys.stderr,
        creationflags=spawn_flags(),
        cwd=directory,
        check=False,
    ).returncode:
        raise policy.ToolError(f"main is not an ancestor of {name}; it must only ever fast-forward to release tags")
    if existing is None:
        # The release token's tag push starts the tag pipeline; the native job token's would not.
        registry.create_tag(settings, name, sha)
    if registry.remote_tag(settings, name) != sha:
        raise policy.ToolError(f"{name} was not created at {sha}")
    registry.publish_crates(directory)
    # main is the last released commit: a fast-forward to the tag, never a merge or a force.
    _run(directory, ["git", "push", remote, f"{sha}:refs/heads/main"], token)
    print(f"{name}: tagged at {sha}; main fast-forwarded")
    branch = registry.RELEASE_BRANCH + name
    if registry.delete_branch(settings, branch):
        print(f"{branch}: deleted after its merge")


def rehearse(directory: Path, settings: dict, *, target: str | None = None, profile: str = "release", channel: str = "stable") -> None:
    """Stage Selected Local Packages Or Every Hosted Target And Dry-Run Every Registry, Without Publishing Credentials."""
    hosted = continuous_integration()
    if profile not in {"dev", "release"}:
        raise policy.ToolError("rehearsal profile must be dev or release")
    if hosted and profile != "release":
        raise policy.ToolError("hosted rehearsal requires complete release-profile verification")
    if hosted and target not in (None, "all"):
        raise policy.ToolError("hosted rehearsal requires all declared release targets")
    target = target or ("all" if hosted else "native")
    selected = native_target(settings) if target == "native" else target
    if selected != "all" and selected not in settings.get("targets", []):
        raise policy.ToolError(f"undeclared release target: {selected}")
    targets = list(settings.get("targets", [])) if selected == "all" else [selected]
    with policy.credential_free(settings, profile=profile):
        _refuse_overrides(directory)
        if channel == "stable":
            supply.check(directory)
        stage_packages(directory, settings, profile=profile, targets=targets, channel=channel, complete=hosted and channel == "stable")
        signing.rehearse(directory, settings)
        print(release_text(directory, settings, "nightly" if channel == "nightly" else release_tag(directory)))
        registry.rehearse_crates(directory, channel=channel)
        registry.python(directory, dry_run=True)
    print(f"release rehearsal passed using staged {profile}-profile packages on the {channel} channel")


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("verb", choices=VERBS)
    parser.add_argument("--target", help="Rehearse native, one declared release target, or all targets; hosted runs require all.")
    parser.add_argument("--profile", choices=("dev", "release"), help="Local rehearsal package profile; defaults to release.")
    parser.add_argument("--channel", choices=("stable", "nightly"), default="stable", help="Rehearsal release channel.")
    parser.add_argument("--review", action="store_true", help="After preparing, open or refresh the standing release review.")
    options = parser.parse_args(arguments)
    if options.review and options.verb != "prepare":
        parser.error("--review requires prepare")
    try:
        run(policy.root(), options.verb, target=options.target, profile=options.profile, channel=options.channel)
        if options.review:
            run(policy.root(), "review")
    except NothingToRelease as error:
        print(f"release: {error}", file=sys.stderr)
        if options.review:
            print("Nothing warrants a release since the last tag; the release review is left as it is", flush=True)
            return 0
        return NOTHING_TO_RELEASE
    except (policy.ToolError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"release: {error}", file=sys.stderr)
        return 1
    return 0


def run(directory: Path, verb: str, *, target: str | None = None, profile: str | None = None, channel: str = "stable") -> None:
    if verb != "rehearse" and (target is not None or profile is not None or channel != "stable"):
        raise policy.ToolError("--target, --profile and --channel are supported only by rehearsal")
    settings = policy.policy(directory, "release")
    operations = {
        "prepare": prepare,
        "review": review,
        "show": show,
        "rehearse": lambda directory, settings: rehearse(directory, settings, target=target, profile=profile or "release", channel=channel),
        "key": signing.check,
        "tag": tag,
        "crates": crates,
        "stage": stage_release,
        "sign": signing.sign,
        "publish": publish,
        "python": lambda directory, settings: registry.python(directory, dry_run=False),
        "finalize": finalize,
        "verify": verify,
        "verify-nightly": lambda directory, settings: verify(directory, settings, tag="nightly"),
    }
    operations[verb](directory, settings)


# === Private Functions === #


def _open_review(directory: Path, settings: dict, current: dict | None, branch: str, title: str, content: str) -> None:
    """Open The Pushed Branch's Review Into dev, Or Refresh The One Already Open."""
    if current is not None:
        registry.update_review(settings, current, title, content)
        print(f"{branch}: refreshed the open review")
        return
    body = policy.inside(directory, "target/release-notes.md")
    body.parent.mkdir(parents=True, exist_ok=True)
    body.write_text(content, encoding="utf-8")
    command = ["gh", "pr", "create", "--base", "dev", "--head", branch, "--title", title, "--body-file", str(body)]
    if subprocess.run(
        command,
        stdin=sys.stdin,
        stdout=sys.stdout,
        stderr=sys.stderr,
        creationflags=spawn_flags(),
        cwd=directory,
        env={**os.environ, "GH_TOKEN": os.environ["RELEASE_TOKEN"]},
        check=False,
    ).returncode:
        raise policy.ToolError(f"opening the review failed; {branch} is pushed and can be reviewed by hand")


def _checksums(path: Path, inventory: dict) -> None:
    expected = {name: item["sha256"] for name, item in inventory.items() if name not in {layout.SUMS, layout.SIGNATURE}}
    actual = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        digest, separator, name = line.partition("  ")
        if not separator or name in actual:
            raise policy.ToolError("invalid or duplicate SHA256SUMS entry")
        actual[name] = digest
    if actual != expected:
        raise policy.ToolError("SHA256SUMS differs from upload.json")


def _tag_event(directory: Path, settings: dict, sha: str) -> None:
    workflow = f"{settings['repository']}/.github/workflows/{RELEASE_WORKFLOW}@refs/heads/dev"
    event_sha = os.environ.get("GITHUB_SHA", "")
    if (
        os.environ.get("GITHUB_EVENT_NAME") not in {"workflow_run", "workflow_dispatch"}
        or os.environ.get("GITHUB_REF") != "refs/heads/dev"
        or not event_sha
        or os.environ.get("GITHUB_WORKFLOW_REF") != workflow
    ):
        raise policy.ToolError("run Release / Tag from a dev validation completion or dispatch in release.yml")
    # dev May Have Moved Past The Merged Release Review; The Tagged Revision Must Still Be On dev.
    if sha != event_sha:
        policy.execute(directory, ["git", "merge-base", "--is-ancestor", sha, event_sha])
    if os.environ.get("RELEASE_TARGET_SHA", sha) != sha:
        raise policy.ToolError("the checkout differs from the release mode's target revision")


def _commit_review(directory: Path, settings: dict, branch: str, title: str) -> None:
    """Create The Preparation Commit Through The GitHub API, Signed By GitHub."""
    head = _revision(directory)
    changed = policy.execute(directory, ["git", "diff", "--cached", "--name-status", "--no-renames", "-z", "HEAD"], capture=True)
    entries = changed.rstrip("\0").split("\0") if changed else []
    additions, deletions = [], []
    for status, name in zip(entries[::2], entries[1::2], strict=True):
        if status == "D":
            deletions.append({"path": name})
            continue
        path = policy.inside(directory, name)
        if status not in {"A", "M"} or path.is_symlink() or not path.is_file():
            raise policy.ToolError(f"unsupported release file change: {status} {name}")
        additions.append({"path": name, "contents": base64.b64encode(path.read_bytes()).decode("ascii")})
    name = urllib.parse.quote(branch, safe="/")
    if registry.document(settings, "git/ref/heads/" + name) is None:
        registry.document(settings, "git/refs", "POST", {"ref": "refs/heads/" + branch, "sha": head})
    else:
        # Refreshing The Standing Review Restarts Its Branch From dev.
        registry.document(settings, "git/refs/heads/" + name, "PATCH", {"sha": head, "force": True})
    payload = {
        "query": "mutation($input: CreateCommitOnBranchInput!) { createCommitOnBranch(input: $input) { commit { oid signature { isValid } } } }",
        "variables": {
            "input": {
                "branch": {
                    "repositoryNameWithOwner": settings.get("repository", os.environ.get("GITHUB_REPOSITORY")),
                    "branchName": branch,
                },
                "expectedHeadOid": head,
                "message": {"headline": title},
                "fileChanges": {"additions": additions, "deletions": deletions},
            }
        },
    }
    response = json.loads(registry.request(settings, "graphql", "POST", json.dumps(payload).encode(), graphql=True) or b"{}")
    if response.get("errors"):
        raise policy.ToolError("createCommitOnBranch failed: " + json.dumps(response["errors"]))
    commit = response.get("data", {}).get("createCommitOnBranch", {}).get("commit", {})
    if not (commit.get("signature") or {}).get("isValid"):
        raise policy.ToolError("preparation API commit is not verified")


def _bytes(root: Path, item: dict) -> bytes:
    data = policy.inside(root, item["path"]).read_bytes()
    if hashlib.sha256(data).hexdigest() != item["sha256"]:
        raise policy.ToolError(f"staged release bytes changed: {item['name']}")
    return data


def _policy_version(directory: Path, value: str) -> None:
    """Write `[version] value` In The Project Policy, Keeping Every Other Line."""
    path = directory / "tools/project.toml"
    text = path.read_text(encoding="utf-8")
    match = re.search(r"(?ms)(^\[version\]\s*\n)(.*?)(?=^\[|\Z)", text)
    if match is None:
        raise policy.ToolError("prepare requires [version] policy")
    body = re.sub(r"(?m)^value\s*=.*$", f'value = "{value}"', match.group(2), count=1)
    path.write_text(text[: match.start()] + match.group(1) + body + text[match.end() :], encoding="utf-8")


def _push_remote(settings: dict, token: str) -> str:
    """An Authenticated Push URL For The Release Identity, Which The main Ruleset Admits."""
    repository = settings.get("repository", os.environ.get("GITHUB_REPOSITORY"))
    return f"https://x-access-token:{token}@github.com/{repository}.git"


def _quote(value: str) -> str:
    """A Single Path Segment Of A Provider Endpoint."""
    return urllib.parse.quote(value, safe="")


def _refuse_overrides(directory: Path) -> None:
    """Published Bytes Never Come From Unpublished Local Dependency Checkouts."""
    if not (directory / "Cargo.toml").is_file():
        return
    metadata = json.loads(policy.execute(directory, ["cargo", "metadata", "--locked", "--format-version", "1"], capture=True))
    outside = [
        package["name"]
        for package in metadata["packages"]
        if package["source"] is None and not Path(package["manifest_path"]).resolve().is_relative_to(directory.resolve())
    ]
    if outside:
        raise policy.ToolError(f"unpublished local dependency override: {', '.join(sorted(outside))}")


def _require_publication(directory: Path, settings: dict) -> None:
    """Refuse A Release Whose Crates Cannot Publish: A First Publication Needs The Bootstrap Token."""
    if not (directory / "Cargo.toml").is_file():
        return
    missing = [name for name in registry.publishable(directory) if not registry.crate_published(name)]
    if not missing:
        return
    available = os.environ.get("CRATES_BOOTSTRAP_AVAILABLE") == "true" or bool(os.environ.get("CARGO_REGISTRY_TOKEN"))
    message = f"crates not yet on crates.io need the bootstrap token for their first publication: {', '.join(missing)}"
    if continuous_integration() and not available:
        raise policy.ToolError(message + "; configure the [release] crates_bootstrap_secret environment secret before preparing")
    if not available:
        print("warning: " + message)


def _revision(directory: Path) -> str:
    sha = archive.revision(directory)
    if not sha:
        raise policy.ToolError("release operations require a committed HEAD")
    return sha


def _root(directory: Path) -> Path:
    return policy.inside(directory, layout.ASSETS)


def _run(directory: Path, command: list[str], secret: str) -> str:
    """Run A Command That Carries A Credential, Never Echoing It; Returns Its Scrubbed Standard Output."""
    result = subprocess.run(
        command,
        creationflags=spawn_flags(),
        cwd=directory,
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    scrub = (lambda text: text.replace(secret, "***")) if secret else (lambda text: text)
    print(scrub(result.stderr or ""), end="", file=sys.stderr)
    if result.returncode:
        raise policy.ToolError(f"{command[0]} {command[1]} failed with exit code {result.returncode}")
    return scrub(result.stdout or "")


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(main())
