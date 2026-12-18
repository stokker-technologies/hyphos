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
from datetime import UTC, datetime
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import policy, temporary
from ..build import paths
from ..package import product
from ..package.changelog import notes
from ..process import spawn_flags
from ..test import archive
from . import compliance, layout, pins, registry, version

# Type Checking Imports

# === Public Exports === #

# === Constants === #

STABLE = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
SUMS = "SHA256SUMS"
INDEX = "release.json"
# The Firmware Images Ship For This ABI Whatever Host Builds Them.
FIRMWARE_TRIPLE = "thumbv6m-none-eabi"
STATE = "published.json"
# Staged downloads live under <target>/; compliance, release.json, SHA256SUMS and the publication state span targets and live under any/.
ASSETS = "target/release-assets"
SHARED = "any"
# Both Registry Identities Belong To The Protected Native Release Workflow.
RELEASE_WORKFLOW = "release.yml"
VERBS = [
    "prepare",
    "review",
    "rehearse",
    "identity",
    "tag",
    "crates",
    "publish",
    "python",
    "finalize",
    "verify",
    "verify-nightly",
    "guard",
    "assets",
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
    return any(os.environ.get(name, "").lower() in {"1", "true"} for name in ("CI", "GITHUB_ACTIONS", "GITLAB_CI"))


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


def assets(directory: Path, settings: dict, selected: str, tag: str, profile: str | None = None, *, signed: bool = False) -> list[dict]:
    """The Declared Release Downloads Of One Target, From Its Existing Package Of The Profile."""
    profile = policy.profile() if profile is None else profile
    result = []
    tools = [{**item, "kind": "tool"} for item in product.packaged(directory, profile, selected)]
    wheel = product.wheel(directory / "target/package" / profile / selected / "python", selected, tag[1:])
    declared = settings.get("assets", []) + tools + [{"path": wheel.relative_to(directory).as_posix(), "target": selected}]
    for definition in declared:
        profiles = definition.get("profiles", ["dev", "release"])
        if (
            not isinstance(profiles, list)
            or not profiles
            or any(profile not in ("dev", "release") for profile in profiles)
            or len(set(profiles)) != len(profiles)
        ):
            raise policy.ToolError("release.assets.profiles must be a nonempty array of distinct dev or release values")
        signed_only = definition.get("signed_only", False)
        if not isinstance(signed_only, bool):
            raise policy.ToolError("release.assets.signed_only must be a boolean")
        if definition.get("target") != selected or profile not in profiles:
            continue
        if signed_only and not signed:
            continue
        relative = definition["path"].format(profile=profile, target=selected, product=settings["product"], version=tag[1:])
        source = policy.inside(directory, relative)
        name = layout.asset_name(directory, settings, definition, selected, tag, source)
        if name is None:
            continue
        reserved = {SUMS, STATE, INDEX, "upload.json", ".", ".."}
        if Path(name).name != name or name in reserved or "\\" in name or any(ord(character) < 32 for character in name):
            raise policy.ToolError(f"invalid release asset name: {name}")
        if not source.is_file() or source.is_symlink():
            raise policy.ToolError(f"missing regular release asset: {source}")
        result.append({"name": name, "path": relative, "target": selected})
    return result


def stage(
    directory: Path,
    settings: dict,
    tag: str,
    targets: list[str],
    profile: str | None = None,
    *,
    signed: bool = False,
    release_notes: str | None = None,
    channel: str = "stable",
) -> list[dict]:
    """Copy Each Target's Release Downloads Into target/release-assets/<target>/; Compliance, release.json And SHA256SUMS Into any/."""
    profile = policy.profile() if profile is None else profile
    root = _root(directory)
    # Only the staged targets and the shared checksums are replaced; another target's staging stays untouched.
    for owned in [*targets, SHARED]:
        destination = policy.inside(root, owned)
        if destination == root or destination.is_symlink():
            raise policy.ToolError("unsafe release staging target")
        if destination.exists():
            shutil.rmtree(destination)
    shared = root / SHARED
    shared.mkdir(parents=True)
    files = []
    plugins = layout.plugins(directory, settings, tag, targets, profile)
    with temporary.directory() as inventories:
        # Notices cover every shipped ABI: each host target's executables and wheels, and the firmware's.
        triples = [layout.triple(directory, settings, selected) for selected in targets]
        triples += sorted({FIRMWARE_TRIPLE} - set(triples))
        compliance.generate(directory, settings["product"], triples, inventories)
        for selected in targets:
            # Only the native target's executables can run here; other targets arrive verified by their Package jobs.
            if selected == paths.target():
                product.verify(directory, profile, selected)
            (root / selected).mkdir(parents=True)
            declared = assets(directory, settings, selected, tag, profile, signed=signed)
            for asset in declared:
                # Downloads publish side by side, so a name must be unique across every target.
                if any(item["name"].casefold() == asset["name"].casefold() for item in files):
                    raise policy.ToolError(f"release download names collide across targets: {asset['name']}")
                destination = policy.inside(root / selected, asset["name"])
                shutil.copyfile(policy.inside(directory, asset["path"]), destination)
                if destination.name.startswith(f"{settings['product']}-cli-"):
                    compliance.archive(inventories, destination)
                files.append(_describe(root, destination))
        for destination in layout.plugin_archives(directory, root, plugins):
            compliance.archive(inventories, destination)
            if any(item["name"].casefold() == destination.name.casefold() for item in files):
                raise policy.ToolError(f"release download names collide across targets: {destination.name}")
            files.append(_describe(root, destination))
        bundle = shared / f"{settings['product']}-compliance-{tag[1:]}.zip"
        compliance.package(inventories, bundle)
        files.append(_describe(root, bundle))
    content = notes(directory, tag) if release_notes is None else release_notes
    manifest = layout.downloads(
        settings,
        version=tag[1:],
        channel=channel,
        tag=tag if channel == "stable" else channel,
        published=datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        files=files,
        sums="".join(f"{item['sha256']}  {item['name']}\n" for item in files),
    )
    document = {"notes": content, "pub_date": manifest["pub_date"], "downloads": manifest}
    if plugins:
        document["plugins"] = layout.plugin_feed(settings, tag, plugins)
    policy.write_json(shared / INDEX, document)
    files.append(_describe(root, shared / INDEX))
    (shared / SUMS).write_text("".join(f"{item['sha256']}  {item['name']}\n" for item in files), encoding="utf-8")
    files.append(_describe(root, shared / SUMS))
    layout.upload_manifest(directory, root, files)
    return files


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
    if settings["provider"] == "github":
        os.environ["GH_TOKEN"] = token
    title = f"chore(release): prepare {tag}"
    current = None
    for open_review in registry.open_releases(settings):
        if registry.review_branch(settings, open_review) == branch:
            current = open_review
            continue
        # A Newer Version Supersedes The Standing Review Of An Older One.
        registry.close_review(settings, open_review)
        registry.delete_branch(settings, registry.review_branch(settings, open_review))
    policy.execute(directory, ["git", "add", "--all"])
    _commit_review(directory, settings, branch, title)
    body = policy.inside(directory, "target/release-notes.md")
    body.parent.mkdir(parents=True, exist_ok=True)
    body.write_text(notes(directory, tag, tagged=False), encoding="utf-8")
    if current is not None:
        registry.update_review(settings, current, title, body.read_text(encoding="utf-8"))
        print(f"{branch}: refreshed the standing release review")
        return
    if settings["provider"] == "github":
        command = ["gh", "pr", "create", "--base", "dev", "--head", branch, "--title", title, "--body-file", str(body)]
        environment = {**os.environ, "GH_TOKEN": token}
    else:
        command = [
            "glab",
            "mr",
            "create",
            "--source-branch",
            branch,
            "--target-branch",
            "dev",
            "--title",
            title,
            "--description",
            body.read_text(encoding="utf-8"),
            "--squash-before-merge",
            "--remove-source-branch",
            "--yes",
        ]
        environment = {**os.environ, "GITLAB_TOKEN": token}
    if subprocess.run(
        command,
        stdin=sys.stdin,
        stdout=sys.stdout,
        stderr=sys.stderr,
        creationflags=spawn_flags(),
        cwd=directory,
        env=environment,
        check=False,
    ).returncode:
        raise policy.ToolError(f"opening the release review failed; {branch} is pushed and can be reviewed by hand")


def stage_packages(
    directory: Path, settings: dict, *, profile: str, targets: list[str], release_notes: str | None = None, channel: str = "stable"
) -> None:
    """Stage Every Target's Packages Like A Release And Run The Native Download From Them, Offline."""
    tag = release_tag(directory)
    version.run(directory, "check")
    root = _root(directory)
    missing = [selected for selected in targets if not (directory / "target/package" / profile / selected).is_dir()]
    if missing:
        raise policy.ToolError(f"{profile} packages are missing for release targets: {', '.join(missing)}")
    stage(directory, settings, tag, targets, profile=profile, release_notes=release_notes, channel=channel)
    files = layout.uploads(directory, staged=True)
    _checksums(root / SHARED / SUMS, {item["name"]: item for item in files})
    native = paths.target()
    if native in targets:
        # The staged bytes themselves run, from an isolated directory, exactly as a user's download would.
        product.verify(directory, profile, native, root / native)
    print(f"staged {len(files) - 1} download(s) and {SUMS} for {', '.join(targets)} in {root.relative_to(directory)}")


def publish(directory: Path, settings: dict) -> None:
    """Stage And Publish Exactly The Manifest's Downloads From The Protected Release Tag."""
    tag = release_tag(directory)
    sha = _revision(directory)
    version.run(directory, "check")
    registry.require_tag(directory, tag)
    pins.check(directory)
    _refuse_overrides(directory)
    targets = list(settings.get("targets", []))
    if not targets:
        raise policy.ToolError("release.targets must declare the required OS/architecture targets")
    root = _root(directory)
    stage(directory, settings, tag, targets, signed=True)
    files = layout.uploads(directory, staged=True)
    state = {"sha": sha, "tag": tag, "name": tag, "files": {}}
    if settings["provider"] == "github":
        release = registry.draft(settings, tag, sha, notes(directory, tag, tagged=True))
        state["release_id"] = release["id"]
        for item in files:
            data = _bytes(directory, item)
            state["files"][item["name"]] = {**item, "endpoint": registry.upload(settings, release["id"], item, data)}
            policy.write_json(root / SHARED / STATE, state)
    else:
        if registry.document(settings, "releases/" + _quote(tag)):
            raise policy.ToolError("published release cannot be replaced; use a new patch version")
        registry.verify_duplicate_policy(settings)
        for item in files:
            state["files"][item["name"]] = {
                **item,
                **registry.upload_generic(settings, _package(settings), tag, item, _bytes(directory, item)),
            }
            policy.write_json(root / SHARED / STATE, state)
    policy.write_json(root / SHARED / STATE, state)


def finalize(directory: Path, settings: dict) -> None:
    """Verify Every Manifest Download And Signature Before Making The Release Visible."""
    root = _root(directory)
    state = json.loads((root / SHARED / STATE).read_text(encoding="utf-8"))
    if state.get("sha") != _revision(directory) or state.get("tag") != release_tag(directory):
        raise policy.ToolError("the staged publication belongs to another revision or version")
    inventory = {item["name"]: item for item in layout.uploads(directory, staged=True)}
    if set(inventory) != set(state["files"]) or any(
        any(entry.get(key) != value for key, value in inventory[name].items()) for name, entry in state["files"].items()
    ):
        raise policy.ToolError("publication state differs from upload.json")
    with temporary.directory() as downloads:
        for item in state["files"].values():
            (downloads / item["name"]).write_bytes(registry.verify_download(settings, item["endpoint"], item))
        registry.verify_signatures(directory, settings, downloads, list(inventory))
    if registry.remote_tag(settings, state["tag"]) != state["sha"]:
        raise policy.ToolError("the release tag is absent or identifies another revision")
    if settings["provider"] == "github":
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
        return
    created = registry.document(
        settings,
        "releases",
        "POST",
        {
            "tag_name": state["tag"],
            "ref": state["sha"],
            "name": state["tag"],
            "description": notes(directory, state["tag"], tagged=True),
            "assets": {"links": [item["link"] for item in state["files"].values()]},
        },
    )
    if not isinstance(created, dict) or created.get("tag_name") != state["tag"] or (created.get("commit") or {}).get("id") != state["sha"]:
        raise policy.ToolError("published release tag identity cannot be verified")
    remote = registry.document(settings, "releases/" + _quote(state["tag"])) or {}
    if {link.get("name") for link in (remote.get("assets") or {}).get("links", [])} != set(inventory):
        raise policy.ToolError("release links differ from upload.json")


def verify(directory: Path, settings: dict, *, tag: str | None = None) -> None:
    """After Publication: Download Every Published Asset, Match SHA256SUMS And Signatures, Install On This Platform."""
    tag = release_tag(directory) if tag is None else tag
    sha = _revision(directory)
    if registry.remote_tag(settings, tag) != sha:
        raise policy.ToolError(f"{tag} does not identify the checked-out revision")
    inventory = {item["name"]: item for item in layout.uploads(directory)}
    quoted = _quote(tag)
    if settings["provider"] == "github":
        remote = registry.document(settings, "releases/tags/" + quoted)
        if not isinstance(remote, dict) or remote.get("draft") or bool(remote.get("prerelease")) != (tag == "nightly"):
            raise policy.ToolError("release is not published")
        downloads = {item["name"]: f"releases/assets/{item['id']}" for item in registry.pages(settings, f"releases/{remote['id']}/assets")}
    else:
        remote = registry.document(settings, "releases/" + quoted)
        if not isinstance(remote, dict):
            raise policy.ToolError("release is not published")
        prefix = f"packages/generic/{_quote(_package(settings))}/{quoted}/"
        downloads = {item["name"]: prefix + _quote(item["name"]) for item in remote["assets"]["links"]}
    if set(downloads) != set(inventory):
        raise policy.ToolError("published downloads differ from upload.json")
    product.wheel_inventory(list(downloads), settings["targets"], release_tag(directory)[1:])
    with temporary.directory() as root:
        for name, item in inventory.items():
            data = registry.verify_download(settings, downloads[name], item)
            policy.inside(root, name).write_bytes(data)
        _checksums(root / SUMS, inventory)
        registry.verify_signatures(directory, settings, root, list(inventory))
        native = native_target(settings)
        product.installed(directory, {**settings, "tag": tag}, root, native)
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
        stage_packages(directory, settings, profile=profile, targets=targets, channel=channel)
        registry.rehearse_crates(directory, channel=channel)
        registry.python(directory, settings, dry_run=True)
    print(f"release rehearsal passed using staged {profile}-profile packages on the {channel} channel")


def identity(directory: Path, settings: dict) -> None:
    """Print The OIDC Identity Registries See And The Trusted Publisher Values That Match It."""
    url = os.environ.get("ACTIONS_ID_TOKEN_REQUEST_URL")
    request = os.environ.get("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
    if not url or not request:
        print("note: no GitHub OIDC token is available to this job; grant id-token: write to diagnose Trusted Publishing")
        return
    claims = registry.oidc_claims(url, request)
    repository = claims.get("repository", "")
    environment = claims.get("environment") or "(none)"
    caller = registry.workflow_filename(claims.get("workflow_ref", ""))
    called = registry.workflow_filename(claims.get("job_workflow_ref") or claims.get("workflow_ref", ""))
    # Crates Use The Release Caller; PyPI Uses The Reusable Publication Workflow.
    print(
        f"crates.io Trusted Publisher: repository {repository}, workflow {caller}, environment {environment} (workflow_ref {claims.get('workflow_ref')})"
    )
    print(
        f"PyPI Trusted Publisher: repository {repository}, workflow {called}, environment {environment} (job_workflow_ref {claims.get('job_workflow_ref')})"
    )
    for registry_name, actual, expected in [("crates.io", caller, RELEASE_WORKFLOW), ("PyPI", called, "publish.yml")]:
        if actual != expected:
            print(f"warning: {registry_name} sees workflow {actual}, but the rendered guidance names {expected}")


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
        "rehearse": lambda directory, settings: rehearse(directory, settings, target=target, profile=profile or "release", channel=channel),
        "identity": identity,
        "tag": tag,
        "crates": crates,
        "publish": publish,
        "python": lambda directory, settings: registry.python(directory, settings, dry_run=False),
        "finalize": finalize,
        "verify": verify,
        "verify-nightly": lambda directory, settings: verify(directory, settings, tag="nightly"),
        "guard": lambda directory, settings: registry.require_tag(directory, release_tag(directory)),
        "assets": lambda directory, settings: print(
            json.dumps(assets(directory, settings, native_target(settings), release_tag(directory), signed=True), indent=2)
        ),
    }
    operations[verb](directory, settings)


# === Private Functions === #


def _checksums(path: Path, inventory: dict) -> None:
    expected = {name: item["sha256"] for name, item in inventory.items() if name != SUMS}
    actual = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        digest, separator, name = line.partition("  ")
        if not separator or name in actual:
            raise policy.ToolError("invalid or duplicate SHA256SUMS entry")
        actual[name] = digest
    if actual != expected:
        raise policy.ToolError("SHA256SUMS differs from upload.json")


def _tag_event(directory: Path, settings: dict, sha: str) -> None:
    if settings["provider"] == "github":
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
        return None
    if settings["provider"] == "gitlab":
        source = os.environ.get("PIPELINE_SOURCE", os.environ.get("CI_PIPELINE_SOURCE"))
        if source != "web" or os.environ.get("CI_COMMIT_BRANCH") != "dev" or os.environ.get("CI_COMMIT_SHA") != sha:
            raise policy.ToolError("GitLab tagging requires a web-started dev release pipeline at the checkout revision")
        return None
    raise policy.ToolError("declare a supported release provider")


def _commit_review(directory: Path, settings: dict, branch: str, title: str) -> None:
    """Create The Preparation Commit Through The Provider API, Signed By The Provider."""
    head = _revision(directory)
    changed = policy.execute(directory, ["git", "diff", "--cached", "--name-status", "--no-renames", "-z", "HEAD"], capture=True)
    entries = changed.rstrip("\0").split("\0") if changed else []
    additions, deletions, actions = [], [], []
    for status, name in zip(entries[::2], entries[1::2], strict=True):
        if status == "D":
            deletions.append({"path": name})
            actions.append({"action": "delete", "file_path": name})
            continue
        path = policy.inside(directory, name)
        if status not in {"A", "M"} or path.is_symlink() or not path.is_file():
            raise policy.ToolError(f"unsupported release file change: {status} {name}")
        content = base64.b64encode(path.read_bytes()).decode("ascii")
        additions.append({"path": name, "contents": content})
        actions.append({"action": "create" if status == "A" else "update", "file_path": name, "content": content, "encoding": "base64"})
    if settings["provider"] == "github":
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
        verified = (commit.get("signature") or {}).get("isValid")
    else:
        # start_sha creates the branch and its commit together; force restarts the standing review's branch from dev.
        commit = registry.document(
            settings,
            "repository/commits",
            "POST",
            {
                "branch": branch,
                "start_sha": head,
                "commit_message": title,
                "actions": actions,
                "allow_empty": True,
                "force": True,
            },
        )
        signature = registry.document(settings, "repository/commits/" + _quote(commit["id"]) + "/signature")
        verified = signature and signature.get("verification_status") in {"verified", "verified_system"}
        if not verified:
            registry.request(settings, "repository/branches/" + _quote(branch), "DELETE")
    if not verified:
        raise policy.ToolError("preparation API commit is not verified; GitLab requires web-based commit signing enabled")


def _bytes(root: Path, item: dict) -> bytes:
    data = policy.inside(root, item["path"]).read_bytes()
    if hashlib.sha256(data).hexdigest() != item["sha256"]:
        raise policy.ToolError(f"staged release bytes changed: {item['name']}")
    return data


def _describe(root: Path, path: Path) -> dict:
    data = path.read_bytes()
    return {"name": path.name, "path": path.relative_to(root).as_posix(), "sha256": hashlib.sha256(data).hexdigest(), "size": len(data)}


def _policy_version(directory: Path, value: str) -> None:
    """Write `[version] value` In The Project Policy, Keeping Every Other Line."""
    path = directory / "tools/project.toml"
    text = path.read_text(encoding="utf-8")
    match = re.search(r"(?ms)(^\[version\]\s*\n)(.*?)(?=^\[|\Z)", text)
    if match is None:
        raise policy.ToolError("prepare requires [version] policy")
    body = re.sub(r"(?m)^value\s*=.*$", f'value = "{value}"', match.group(2), count=1)
    path.write_text(text[: match.start()] + match.group(1) + body + text[match.end() :], encoding="utf-8")


def _package(settings: dict) -> str:
    """The GitLab Generic Package That Carries The Release Downloads."""
    return settings.get("package", settings["product"])


def _push_remote(settings: dict, token: str) -> str:
    """An Authenticated Push URL For The Release Identity, Which The main Ruleset Admits."""
    if settings["provider"] == "github":
        repository = settings.get("repository", os.environ.get("GITHUB_REPOSITORY"))
        return f"https://x-access-token:{token}@github.com/{repository}.git"
    return f"https://oauth2:{token}@{os.environ['CI_SERVER_HOST']}/{os.environ['CI_PROJECT_PATH']}.git"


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
    return policy.inside(directory, ASSETS)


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
