# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Talk To The Release Provider And The Package Registries"""

# === Imports === #

# Standard Library Imports
import base64
import email.utils
import hashlib
import json
import os
import re
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

# Third Party Imports
# Local Imports
from .. import policy
from ..build import storage
from ..ci import review as evidence
from ..package import changelog
from ..process import spawn_flags
from . import pins

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# crates.io admits a short burst of new crates, then one per ten minutes.
CRATES_INDEX = "https://index.crates.io"
RATE_INTERVAL = 600
RATE_BUDGET = 5400
# Cargo reports throttling only as text: "status 429 ..." for a registry error body, "got 429" for any other response.
THROTTLED_OUTPUT = re.compile(r"\b(?:status|got) 429\b")
RELEASE_BRANCH = "release/"
# Transient Provider Failures Retry With Doubling Pauses; Only Idempotent Methods Retry Server Errors.
RETRY_ATTEMPTS = 4
RETRY_PAUSE_SECONDS = 2
THROTTLED = frozenset({429})
TRANSIENT = frozenset({500, 502, 503, 504})
IDEMPOTENT = frozenset({"GET", "PUT", "PATCH", "DELETE"})

# === Types === #

# === Classes === #


class ProviderRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        redirected = super().redirect_request(req, fp, code, msg, headers, newurl)
        origin = urllib.parse.urlsplit(req.full_url)
        destination = urllib.parse.urlsplit(newurl)
        if destination.scheme != "https":
            raise policy.ToolError("release download redirect must use HTTPS")
        if redirected is not None and (origin.scheme, origin.netloc) != (destination.scheme, destination.netloc):
            redirected.remove_header("Authorization")
        return redirected


# === Public Functions === #


def publish_crates(directory: Path, *, sleep=time.sleep, clock=time.monotonic) -> None:
    """Publish Workspace Crates One At A Time In Dependency Order, Resuming Past Published Versions."""
    storage.preflight(directory)
    if policy.execute(directory, ["git", "status", "--porcelain"], capture=True).strip():
        raise policy.ToolError("crate publication requires clean source before generated CHANGELOG staging")
    pins.check(directory)
    packages = publishable(directory)
    deadline = clock() + RATE_BUDGET
    with changelog.staged(directory, packages):
        _publish_crates(directory, packages, deadline, sleep=sleep, clock=clock)


def rehearse_crates(directory: Path, *, channel: str = "stable") -> None:
    """Dry-Run Every Crate In Publication Order Without Publishing Credentials; Nightly Reports Git Pins As Pending."""
    if not pins.check(directory, warn=channel == "nightly"):
        return
    with policy.credential_free(policy.policy(directory, "release")):
        storage.preflight(directory)
        packages = publishable(directory)
        metadata = policy.execute(directory, ["cargo", "metadata", "--format-version", "1", "--no-deps"], capture=True)
        target = Path(json.loads(metadata)["target_directory"])
        lock = directory / "Cargo.lock"
        original = lock.read_bytes() if lock.is_file() else None
        staged = []
        with changelog.staged(directory, packages):
            _rehearse_crates(directory, packages, target, lock, original, staged)


def publishable(directory: Path) -> dict:
    """Publishable Workspace Members By Name."""
    metadata = json.loads(policy.execute(directory, ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"], capture=True))
    return policy.publishable(directory, metadata)


def crate_published(name: str, version: str | None = None) -> bool:
    """Whether The Sparse Index Lists This Crate, Or This Exact Crate Version."""
    lower = name.lower()
    prefix = {1: "1", 2: "2", 3: "3/" + lower[0]}.get(len(lower), f"{lower[0:2]}/{lower[2:4]}")
    try:
        with urllib.request.urlopen(f"{CRATES_INDEX}/{prefix}/{lower}", timeout=60) as response:
            lines = response.read().decode("utf-8").splitlines()
    except urllib.error.HTTPError as error:
        if error.code == 404:
            return False
        raise policy.ToolError(f"crates.io index read failed: HTTP {error.code}") from error
    except urllib.error.URLError as error:
        if isinstance(error.reason, FileNotFoundError):
            return False
        raise policy.ToolError(f"crates.io index read failed: {error.reason}") from error
    entries = [json.loads(line) for line in lines if line.strip()]
    return bool(entries) if version is None else any(entry.get("vers") == version for entry in entries)


def python(directory: Path, *, dry_run: bool) -> None:
    """Upload The Release Python Packages To PyPI Through Trusted Publishing."""
    profile = policy.profile(os.environ.get("PROFILE", "release"))
    selected = sorted(str(path.relative_to(directory)) for path in directory.glob(f"target/package/{profile}/*/python/*") if path.is_file())
    if not selected:
        raise policy.ToolError(f"release:publish:python has no {profile} Python packages")
    if dry_run:
        # Build and check only: uv validates every file without credentials or upload.
        policy.execute(directory, ["uv", "publish", "--dry-run", "--trusted-publishing", "never", *selected])
        return
    policy.execute(directory, ["uv", "publish", "--trusted-publishing", "always", *selected])


def request(
    settings: dict,
    endpoint: str,
    method: str = "GET",
    data: bytes | None = None,
    *,
    binary: bool = False,
    upload: bool = False,
    graphql: bool = False,
) -> bytes | None:
    base = os.environ.get("GITHUB_API_URL", settings.get("api_url", "https://api.github.com"))
    repository = settings.get("repository", os.environ.get("GITHUB_REPOSITORY"))
    token = os.environ.get("GH_TOKEN", os.environ.get("GITHUB_TOKEN"))
    if method == "GET" and endpoint.startswith("actions/"):
        token = os.environ.get("GITHUB_TOKEN") or token
    if not repository or not token:
        raise policy.ToolError("GitHub repository and native token required")
    headers = {"Authorization": "Bearer " + token, "X-GitHub-Api-Version": "2022-11-28"}
    if upload:
        base = settings.get("upload_url", "https://uploads.github.com")
    url = (
        os.environ.get("GITHUB_GRAPHQL_URL", base.rstrip("/").removesuffix("/v3") + "/graphql")
        if graphql
        else f"{base}/repos/{repository}/{endpoint}"
    )
    # Release assets return their bytes only for octet-stream; every other REST call accepts only the REST
    # media type and answers 415 otherwise.
    headers["Accept"] = "application/octet-stream" if binary and endpoint.startswith("releases/assets/") else "application/vnd.github+json"
    if data is not None:
        headers["Content-Type"] = "application/octet-stream" if binary else "application/json"
    for attempt in range(1, RETRY_ATTEMPTS + 1):
        native = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.build_opener(ProviderRedirect()).open(native, timeout=60) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            # A Retried Delete Whose Earlier Attempt Landed Finds Nothing Left To Remove.
            if error.code == 404 and (method == "GET" or method == "DELETE" and attempt > 1):
                return None
            message = error.read().decode("utf-8", errors="replace").replace(token, "***")
            retry = error.code in THROTTLED or error.code in TRANSIENT and method in IDEMPOTENT
            if not retry or attempt == RETRY_ATTEMPTS:
                raise policy.ToolError(f"release provider {method} failed: HTTP {error.code}: {message}") from error
            print(f"release provider {method} {endpoint}: HTTP {error.code}; retrying ({attempt}/{RETRY_ATTEMPTS})", flush=True)
            time.sleep(RETRY_PAUSE_SECONDS * 2 ** (attempt - 1))
    raise AssertionError("unreachable")


def document(settings: dict, endpoint: str, method: str = "GET", body: dict | None = None) -> Any:
    value = request(settings, endpoint, method, json.dumps(body).encode() if body is not None else None)
    return json.loads(value) if value else None


def pages(settings: dict, endpoint: str, key: str | None = None) -> list:
    result = []
    page = 1
    while True:
        separator = "&" if "?" in endpoint else "?"
        response = document(settings, f"{endpoint}{separator}per_page=100&page={page}")
        values = response.get(key, []) if key and isinstance(response, dict) else response
        if not isinstance(values, list):
            raise policy.ToolError("provider returned invalid paginated evidence")
        result.extend(values)
        if len(values) < 100:
            return result
        page += 1


def open_releases(settings: dict) -> list[dict]:
    """The Open Release Pull Requests Into dev From This Repository."""
    repository = settings.get("repository", os.environ.get("GITHUB_REPOSITORY", ""))
    return [
        review
        for review in pages(settings, "pulls?state=open&base=dev")
        if review.get("head", {}).get("ref", "").startswith(RELEASE_BRANCH + "v")
        and review.get("head", {}).get("repo", {}).get("full_name") == repository
    ]


def close_review(settings: dict, review: dict) -> None:
    """Close A Release Pull Request Superseded By A Newer Version."""
    document(settings, f"pulls/{review['number']}", "PATCH", {"state": "closed"})


def update_review(settings: dict, review: dict, title: str, body: str) -> None:
    """Refresh The Standing Release Pull Request's Title And Notes In Place.

    Restarting The Branch From dev Leaves A Pull Request With No Diff, Which GitHub Closes On The Spot; Reopen It.
    """
    document(settings, f"pulls/{review['number']}", "PATCH", {"title": title, "body": body, "state": "open"})


def require_tag(directory: Path, tag: str) -> None:
    """The Protected Push Of Exactly This Stable Tag, Checked Out At Its Commit."""
    if re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", tag) is None:
        raise policy.ToolError("release requires a stable release tag")
    allowed = (
        os.environ.get("GITHUB_EVENT_NAME") == "push"
        and os.environ.get("GITHUB_REF") == "refs/tags/" + tag
        and os.environ.get("GITHUB_REF_PROTECTED") == "true"
    )
    sha = os.environ.get("GITHUB_SHA")
    if not allowed:
        raise policy.ToolError(f"publication requires the protected push of {tag}; an unprotected tag means the tag ruleset is missing")
    actual = policy.execute(directory, ["git", "rev-parse", "HEAD"], capture=True).strip()
    tagged = policy.execute(directory, ["git", "rev-parse", "refs/tags/" + tag + "^{commit}"], capture=True).strip()
    if actual != sha or tagged != actual:
        raise policy.ToolError("release tag SHA differs from checkout")


def draft(settings: dict, tag: str, sha: str, body: str) -> dict:
    """The GitHub Draft For This Tag: Reused While Still A Draft, Never Replacing A Published Release."""
    releases = [item for item in pages(settings, "releases") if item["tag_name"] == tag]
    if len(releases) > 1:
        raise policy.ToolError("release tag identity ambiguous")
    if releases and not releases[0]["draft"]:
        raise policy.ToolError("published release cannot be replaced; use a new patch version")
    if releases:
        return releases[0]
    created = document(
        settings,
        "releases",
        "POST",
        {"tag_name": tag, "target_commitish": sha, "name": tag, "body": body, "draft": True, "prerelease": False},
    )
    if not isinstance(created, dict) or not created.get("draft") or created.get("tag_name") != tag:
        raise policy.ToolError("release draft was not created as a draft")
    return created


def upload(settings: dict, release: int, item: dict, data: bytes) -> str:
    """Upload One Asset To A Draft Unless Present, Then Verify Its Remote Bytes."""
    available = [value for value in pages(settings, f"releases/{release}/assets") if value["name"] == item["name"]]
    if len(available) > 1:
        raise policy.ToolError("duplicate draft asset")
    if available:
        endpoint = f"releases/assets/{available[0]['id']}"
    else:
        name = urllib.parse.quote(item["name"], safe="")
        uploaded = request(settings, f"releases/{release}/assets?name={name}", "POST", data, binary=True, upload=True)
        endpoint = f"releases/assets/{json.loads(uploaded or b'{}')['id']}"
    verify_download(settings, endpoint, item)
    return endpoint


def verify_download(settings: dict, endpoint: str, item: dict) -> bytes:
    data = request(settings, endpoint, binary=True)
    if data is None or len(data) != item["size"] or hashlib.sha256(data).hexdigest() != item["sha256"]:
        raise policy.ToolError(f"remote release download differs: {item['name']}")
    return data


def verify_signatures(directory: Path, settings: dict, root: Path, names: list[str]) -> None:
    """Run Product-Owned Signature Checks Over Hash-Verified Bytes With RELEASE_ASSET_ROOT Pointing At Them."""
    previous = os.environ.get("RELEASE_ASSET_ROOT")
    os.environ["RELEASE_ASSET_ROOT"] = str(root)
    try:
        for name in names:
            if not policy.inside(root, name).is_file():
                raise policy.ToolError(f"signature check input missing: {name}")
        for command in settings.get("signature_checks", []):
            policy.execute(directory, policy.command(command, "release.signature_checks"))
    finally:
        if previous is None:
            os.environ.pop("RELEASE_ASSET_ROOT", None)
        else:
            os.environ["RELEASE_ASSET_ROOT"] = previous


def release_review(settings: dict, sha: str, branch: str) -> dict | None:
    """The Merged Release Pull Request Whose Merge Commit Is This Revision, If Any."""
    matches = [
        item
        for item in pages(settings, f"commits/{sha}/pulls")
        if item.get("merged_at")
        and item.get("merge_commit_sha") == sha
        and item.get("base", {}).get("ref") == "dev"
        and item.get("head", {}).get("ref") == branch
    ]
    if len(matches) > 1:
        raise policy.ToolError("the revision identifies several merged release pull requests")
    return {"head": matches[0]["head"]["sha"], "number": matches[0]["number"]} if matches else None


def validated(directory: Path, settings: dict, review: dict, sha: str) -> None:
    """The Release Pull Request Head Passed Its Validation And Its Tree Is Exactly The Merged Tree."""
    head = review["head"]
    pull = document(settings, f"pulls/{review['number']}")
    runs = pages(settings, f"actions/workflows/ci.yml/runs?event=pull_request&head_sha={head}", "workflow_runs")
    try:
        if not isinstance(pull, dict) or pull.get("number") != review["number"] or pull.get("head", {}).get("sha") != head:
            raise ValueError("review identity or head differs")
        candidates = [run for run in runs if evidence.review_run(run, pull)]
        evidence.validation_run(candidates, lambda identifier: pages(settings, f"actions/runs/{identifier}/jobs?filter=latest", "jobs"))
    except (KeyError, TypeError, ValueError) as error:
        raise policy.ToolError(f"release PR #{review['number']} head {head} has no green validation: {error}") from error
    _same_tree(directory, head, sha)


def oidc_claims(url: str, token: str) -> dict:
    """The Claims Of A GitHub OIDC Token Requested For Diagnosis Only; The Token Itself Is Never Printed."""
    separator = "&" if "?" in url else "?"
    native = urllib.request.Request(f"{url}{separator}audience=release-identity", headers={"Authorization": "Bearer " + token})
    with urllib.request.urlopen(native, timeout=60) as response:
        value = json.loads(response.read())["value"]
    payload = value.split(".")[1]
    return json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))


def workflow_filename(reference: str) -> str:
    """The Workflow File Name Of A `owner/repo/.github/workflows/<file>@<ref>` Reference."""
    match = re.search(r"([^/]+\.ya?ml)(?=@)", reference)
    return match.group(1) if match else "(unknown)"


def delete_branch(settings: dict, branch: str) -> bool:
    """Delete A Remote Branch If It Still Exists, Since Native Head-Branch Removal Usually Got There First."""
    name = urllib.parse.quote(branch, safe="/")
    if document(settings, "git/ref/heads/" + name) is None:
        return False
    request(settings, "git/refs/heads/" + name, "DELETE")
    return True


def create_tag(settings: dict, tag: str, sha: str) -> None:
    """Create The Lightweight Release Tag Through The Provider With The Release Token."""
    document(settings, "git/refs", "POST", {"ref": "refs/tags/" + tag, "sha": sha})


def remote_tag(settings: dict, tag: str) -> str | None:
    """The Commit A Remote Tag Identifies, Peeling Annotated Tags."""
    existing = document(settings, "git/ref/tags/" + urllib.parse.quote(tag, safe=""))
    if not existing:
        return None
    target = existing.get("object", {})
    if target.get("type") == "tag":
        target = (document(settings, "git/tags/" + target["sha"]) or {}).get("object", {})
    return target.get("sha")


# === Private Functions === #


def _publish_crates(directory: Path, packages: dict, deadline: float, *, sleep, clock) -> None:
    for name in _publication_order(packages):
        version = packages[name]["version"]
        if crate_published(name, version):
            print(f"{name} {version}: already published")
            continue
        while True:
            # The budget bounds every attempt too, so a hung upload cannot outlast the publication.
            remaining = deadline - clock()
            if remaining <= 0:
                raise policy.ToolError(f"{name} {version}: crate publication outlasted its budget")
            try:
                result = subprocess.run(
                    ["cargo", "publish", "--locked", "--allow-dirty", "--package", name],
                    creationflags=spawn_flags(),
                    cwd=directory,
                    capture_output=True,
                    text=True,
                    encoding="utf-8",
                    timeout=remaining,
                    check=False,
                )
            except subprocess.TimeoutExpired:
                failure, output = "timed out", ""
            else:
                if result.returncode == 0:
                    print(f"{name} {version}: published")
                    break
                failure, output = f"failed with exit code {result.returncode}", (result.stdout or "") + (result.stderr or "")
            # Only the index decides publication: an earlier attempt or run may have landed this version.
            if crate_published(name, version):
                print(f"{name} {version}: already published")
                break
            if THROTTLED_OUTPUT.search(output) is None:
                raise policy.ToolError(f"cargo publish {name} {failure}: {output}")
            wait = _retry_after(output)
            if clock() + wait > deadline:
                raise policy.ToolError(f"{name} {version}: crates.io rate limit outlasted the publication budget")
            print(f"{name} {version}: rate limited; retrying in {wait}s")
            sleep(wait)


def _rehearse_crates(directory: Path, packages: dict, target: Path, lock: Path, original: bytes | None, staged: list) -> None:
    try:
        for name in _publication_order(packages):
            version = packages[name]["version"]
            # A sibling resolves from its packaged sources only once the real leaf would have published it, so a
            # crate ordered before something its published manifest requires fails here, before any tag exists.
            command = ["cargo", "publish", "--dry-run", "--allow-dirty", "--package", name]
            for sibling, release in staged:
                command += ["--config", f'patch.crates-io.{sibling}.path="{(target / "package" / f"{sibling}-{release}").as_posix()}"']
            policy.execute(directory, command)
            staged.append((name, version))
    finally:
        # The patches record themselves in the lock file; the rehearsal leaves the committed lock untouched.
        if original is not None:
            lock.write_bytes(original)


def _same_tree(directory: Path, head: str, merged: str) -> None:
    revisions = (head, merged)
    if any(not isinstance(revision, str) or not re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", revision) for revision in revisions):
        raise policy.ToolError("tree verification requires full commit object IDs")
    commands = [["git", "fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "origin", *revisions]]
    commands.extend(["git", "rev-parse", "--verify", revision + "^{tree}"] for revision in revisions)
    outputs = []
    for command in commands:
        try:
            output = subprocess.run(
                command,
                creationflags=spawn_flags(),
                cwd=directory,
                env={**os.environ, "GIT_TERMINAL_PROMPT": "0"},
                capture_output=True,
                text=True,
                timeout=120,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise policy.ToolError("could not fetch and resolve the reviewed and merged Git trees") from error
        if output.returncode:
            raise policy.ToolError("could not fetch and resolve the reviewed and merged Git trees")
        outputs.append(output.stdout.strip())
    trees = outputs[1:]
    if any(not re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", tree) for tree in trees):
        raise policy.ToolError("tree verification returned no valid tree object IDs")
    if trees[0] != trees[1]:
        raise policy.ToolError("the merged tree differs from the validated release review head; update the review and merge again")


def _publication_order(packages: dict) -> list[str]:
    """Publishable Crates After Every Publishable Crate Their Published Manifest Requires, Ties By Name.

    A dev-dependency that carries a version stays in the published manifest and must resolve from the registry; a
    path-only one is stripped on packaging.
    """
    requires = {
        name: sorted(
            {
                dependency["name"]
                for dependency in package["dependencies"]
                if (dependency.get("kind") != "dev" or dependency.get("req", "*") != "*")
                and dependency["name"] in packages
                and dependency["name"] != name
            }
        )
        for name, package in packages.items()
    }
    order = []
    visiting = set()

    def visit(name: str) -> None:
        if name in order:
            return
        if name in visiting:
            cycle = ", ".join(sorted(visiting))
            raise policy.ToolError(
                f"publishable crates {cycle} require each other at {name}; a dev-dependency on a sibling that carries a version stays in the "
                'published manifest, so declare it path-only ({ path = "../sibling" }, no version) and cargo strips it on packaging'
            )
        visiting.add(name)
        for dependency in requires[name]:
            visit(dependency)
        visiting.discard(name)
        order.append(name)

    for name in sorted(packages):
        visit(name)
    return order


def _retry_after(output: str) -> int:
    """Seconds Until The Registry-Indicated Retry Time, Or The Published Interval."""
    match = re.search(r"try again after ([A-Z][a-z]{2}, \d{1,2} [A-Z][a-z]{2} \d{4} \d{2}:\d{2}:\d{2} GMT)", output)
    if match is None:
        return RATE_INTERVAL
    retry = email.utils.parsedate_to_datetime(match.group(1)).timestamp()
    return max(1, min(RATE_INTERVAL * 2, int(retry - time.time()) + 1))


# === Entry Point === #
