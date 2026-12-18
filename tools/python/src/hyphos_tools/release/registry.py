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
            for name in ["Authorization", "PRIVATE-TOKEN", "JOB-TOKEN"]:
                redirected.remove_header(name)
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


def python(directory: Path, settings: dict, *, dry_run: bool) -> None:
    """Upload The Release Python Packages: PyPI For GitHub Products, The Project Registry On GitLab."""
    profile = policy.profile(os.environ.get("PROFILE", "release"))
    selected = sorted(str(path.relative_to(directory)) for path in directory.glob(f"target/package/{profile}/*/python/*") if path.is_file())
    if not selected:
        raise policy.ToolError(f"release:publish:python has no {profile} Python packages")
    if dry_run:
        # Build and check only: uv validates every file without credentials or upload.
        policy.execute(directory, ["uv", "publish", "--dry-run", "--trusted-publishing", "never", *selected])
        return
    if settings["provider"] == "github":
        policy.execute(directory, ["uv", "publish", "--trusted-publishing", "always", *selected])
        return
    base = os.environ.get("CI_API_V4_URL", settings.get("api_url", "https://gitlab.com/api/v4"))
    project = settings.get("project_id", os.environ.get("CI_PROJECT_ID"))
    token = os.environ.get("CI_JOB_TOKEN")
    if not token or not project:
        raise policy.ToolError("GitLab Python publication requires the native CI_JOB_TOKEN")
    destination = f"{base}/projects/{urllib.parse.quote(str(project), safe='')}/packages/pypi"
    command = ["uv", "publish", "--publish-url", destination, "--username", "gitlab-ci-token", "--password", token, *selected]
    policy.execute(directory, command)


def request(
    settings: dict,
    endpoint: str,
    method: str = "GET",
    data: bytes | None = None,
    *,
    binary: bool = False,
    upload: bool = False,
    graphql: bool = False,
    channel: bool = False,
) -> bytes | None:
    provider = settings["provider"]
    if provider == "github":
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
        headers["Accept"] = (
            "application/octet-stream" if binary and endpoint.startswith("releases/assets/") else "application/vnd.github+json"
        )
    elif provider == "gitlab":
        base = os.environ.get("CI_API_V4_URL", settings.get("api_url", "https://gitlab.com/api/v4"))
        if not isinstance(base, str) or not base:
            raise policy.ToolError("GitLab API URL required")
        project = settings.get("project_id", os.environ.get("CI_PROJECT_ID"))
        token = os.environ.get("RELEASE_TOKEN") or os.environ.get("GITLAB_TOKEN")
        job_token = os.environ.get("CI_JOB_TOKEN")
        if not project or not (token or job_token):
            raise policy.ToolError("GitLab project and protected native token required")
        if graphql:
            if not token or not base.rstrip("/").endswith("/api/v4"):
                raise policy.ToolError("GitLab policy read requires RELEASE_TOKEN and a native /api/v4 URL")
            headers = {"Authorization": "Bearer " + token}
            url = base.rstrip("/").removesuffix("/v4") + "/graphql"
        else:
            if channel:
                resource = endpoint.split("?", 1)[0]
                links = re.fullmatch(r"releases/nightly/assets/links(?:/[0-9]+)?", resource)
                allowed = (
                    resource == "releases"
                    and method == "POST"
                    or resource == "releases/nightly"
                    and method in {"GET", "PUT"}
                    or links
                    and method in {"GET", "POST", "DELETE"}
                )
                if not allowed:
                    raise policy.ToolError("channel publication requires native job-token release endpoints")
            cleanup = method == "DELETE" and endpoint.startswith("repository/branches/release%2Fv")
            merging = method == "PUT" and re.fullmatch(r"merge_requests/[0-9]+/merge", endpoint) is not None
            tagging = method == "POST" and endpoint in {"repository/tags", "repository/commits"} or cleanup or merging
            if (
                not channel
                and method != "GET"
                and not tagging
                and not ((method == "PUT" and endpoint.startswith("packages/generic/")) or (method == "POST" and endpoint == "releases"))
            ):
                raise policy.ToolError("GitLab release write endpoint is not allowed")
            if channel:
                if not job_token:
                    raise policy.ToolError("channel publication requires native CI_JOB_TOKEN")
                headers = {"JOB-TOKEN": job_token}
            elif tagging:
                if not token:
                    raise policy.ToolError("GitLab tagging and release reviews require the RELEASE_TOKEN release identity")
                headers = {"Authorization": "Bearer " + token}
            elif method == "GET":
                if not token:
                    raise policy.ToolError("GitLab reads require RELEASE_TOKEN with read_api access")
                headers = {"Authorization": "Bearer " + token}
            elif job_token:
                headers = {"JOB-TOKEN": job_token}
            elif os.environ.get("GITLAB_CI"):
                raise policy.ToolError("GitLab CI publication requires CI_JOB_TOKEN")
            elif token:
                headers = {"Authorization": "Bearer " + token}
            else:
                raise policy.ToolError("GitLab local publication requires RELEASE_TOKEN")
            url = f"{base}/projects/{urllib.parse.quote(str(project), safe='')}/{endpoint}"
        headers["Accept"] = "application/octet-stream" if binary else "application/json"
    else:
        raise policy.ToolError("release.provider must be github or gitlab")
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
            message = error.read().decode("utf-8", errors="replace")
            for secret in (token, os.environ.get("CI_JOB_TOKEN")):
                if secret:
                    message = message.replace(secret, "***")
            retry = error.code in THROTTLED or error.code in TRANSIENT and method in IDEMPOTENT
            if not retry or attempt == RETRY_ATTEMPTS:
                raise policy.ToolError(f"release provider {method} failed: HTTP {error.code}: {message}") from error
            print(f"release provider {method} {endpoint}: HTTP {error.code}; retrying ({attempt}/{RETRY_ATTEMPTS})", flush=True)
            time.sleep(RETRY_PAUSE_SECONDS * 2 ** (attempt - 1))
    raise AssertionError("unreachable")


def document(settings: dict, endpoint: str, method: str = "GET", body: dict | None = None, *, channel: bool = False) -> Any:
    value = request(settings, endpoint, method, json.dumps(body).encode() if body is not None else None, channel=channel)
    return json.loads(value) if value else None


def pages(settings: dict, endpoint: str, key: str | None = None, *, channel: bool = False) -> list:
    result = []
    page = 1
    while True:
        separator = "&" if "?" in endpoint else "?"
        response = document(settings, f"{endpoint}{separator}per_page=100&page={page}", channel=channel)
        values = response.get(key, []) if key and isinstance(response, dict) else response
        if not isinstance(values, list):
            raise policy.ToolError("provider returned invalid paginated evidence")
        result.extend(values)
        if len(values) < 100:
            return result
        page += 1


def open_releases(settings: dict) -> list[dict]:
    """The Open Release Reviews Into dev From This Repository."""
    if settings["provider"] == "github":
        repository = settings.get("repository", os.environ.get("GITHUB_REPOSITORY", ""))
        return [
            review
            for review in pages(settings, "pulls?state=open&base=dev")
            if review.get("head", {}).get("ref", "").startswith(RELEASE_BRANCH + "v")
            and review.get("head", {}).get("repo", {}).get("full_name") == repository
        ]
    return [
        review
        for review in pages(settings, "merge_requests?state=opened&target_branch=dev")
        if review.get("source_branch", "").startswith(RELEASE_BRANCH + "v") and review.get("source_project_id") == review.get("project_id")
    ]


def review_branch(settings: dict, review: dict) -> str:
    """The Source Branch Of An Open Release Review."""
    return review["head"]["ref"] if settings["provider"] == "github" else review["source_branch"]


def close_review(settings: dict, review: dict) -> None:
    """Close A Release Review Superseded By A Newer Version."""
    if settings["provider"] == "github":
        document(settings, f"pulls/{review['number']}", "PATCH", {"state": "closed"})
    else:
        document(settings, f"merge_requests/{review['iid']}", "PUT", {"state_event": "close"})


def update_review(settings: dict, review: dict, title: str, body: str) -> None:
    """Refresh The Standing Release Review's Title And Notes In Place.

    Restarting The Branch From dev Leaves A GitHub Pull Request With No Diff, Which GitHub Closes On The Spot; Reopen It.
    """
    if settings["provider"] == "github":
        document(settings, f"pulls/{review['number']}", "PATCH", {"title": title, "body": body, "state": "open"})
    else:
        document(settings, f"merge_requests/{review['iid']}", "PUT", {"title": title, "description": body})


def verify_duplicate_policy(settings: dict) -> None:
    """Read Back The Group's Generic Package Duplicate Protection; Publication Never Changes It."""
    project = document(settings, "")
    if not isinstance(project, dict):
        raise policy.ToolError("GitLab project identity is unavailable")
    path = project.get("path_with_namespace")
    owner = project.get("namespace")
    namespace = owner.get("full_path") if isinstance(owner, dict) else None
    if not isinstance(path, str) or not isinstance(namespace, str):
        raise policy.ToolError("GitLab group namespace identity is unavailable")
    query = "query ReleasePolicy($project: ID!) { project(fullPath: $project) { fullPath group { fullPath packageSettings { genericDuplicatesAllowed genericDuplicateExceptionRegex } } } }"
    raw = request(settings, "graphql", "POST", json.dumps({"query": query, "variables": {"project": path}}).encode(), graphql=True)
    result = json.loads(raw) if raw else {}
    if not isinstance(result, dict) or result.get("errors"):
        raise policy.ToolError("GitLab duplicate policy query failed")
    data = result.get("data")
    selected = data.get("project") if isinstance(data, dict) else None
    group = selected.get("group") if isinstance(selected, dict) else None
    package = group.get("packageSettings") if isinstance(group, dict) else None
    if (
        not isinstance(selected, dict)
        or selected.get("fullPath") != path
        or not isinstance(group, dict)
        or group.get("fullPath") != namespace
        or not isinstance(package, dict)
        or package.get("genericDuplicatesAllowed") is not False
        or package.get("genericDuplicateExceptionRegex") != ""
    ):
        raise policy.ToolError("GitLab generic package duplicate protection must be verified for the project's group")


def require_tag(directory: Path, tag: str) -> None:
    """The Protected Push Of Exactly This Stable Tag, Checked Out At Its Commit."""
    if re.fullmatch(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)", tag) is None:
        raise policy.ToolError("release requires a stable release tag")
    if os.environ.get("GITHUB_ACTIONS"):
        allowed = (
            os.environ.get("GITHUB_EVENT_NAME") == "push"
            and os.environ.get("GITHUB_REF") == "refs/tags/" + tag
            and os.environ.get("GITHUB_REF_PROTECTED") == "true"
        )
        sha = os.environ.get("GITHUB_SHA")
    else:
        allowed = (
            os.environ.get("PIPELINE_SOURCE", os.environ.get("CI_PIPELINE_SOURCE")) == "push"
            and os.environ.get("CI_COMMIT_TAG") == tag
            and os.environ.get("CI_COMMIT_REF_PROTECTED") == "true"
        )
        sha = os.environ.get("CI_COMMIT_SHA")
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


def upload_generic(settings: dict, package: str, tag: str, item: dict, data: bytes) -> dict:
    """Upload One Asset To The Duplicate-Protected GitLab Generic Package Version."""
    endpoint = f"packages/generic/{urllib.parse.quote(package, safe='')}/{urllib.parse.quote(tag, safe='')}/{urllib.parse.quote(item['name'], safe='')}"
    existing = request(settings, endpoint, binary=True)
    if existing is not None and existing != data:
        raise policy.ToolError("partial upload conflict; use a new patch version")
    if existing is None:
        request(settings, endpoint, "PUT", data, binary=True)
    verify_download(settings, endpoint, item)
    base = os.environ.get("CI_API_V4_URL", settings.get("api_url", "https://gitlab.com/api/v4"))
    project = urllib.parse.quote(str(settings.get("project_id", os.environ.get("CI_PROJECT_ID"))), safe="")
    return {"endpoint": endpoint, "link": {"name": item["name"], "url": f"{base}/projects/{project}/{endpoint}"}}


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
    """The Merged Release Review Whose Merge Commit Is This Revision, If Any."""
    if settings["provider"] == "github":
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
    matches = [
        item
        for item in pages(settings, f"repository/commits/{sha}/merge_requests")
        if item.get("state") == "merged"
        and sha in {item.get("merge_commit_sha"), item.get("squash_commit_sha"), item.get("sha")}
        and item.get("target_branch") == "dev"
        and item.get("source_branch") == branch
    ]
    if len(matches) > 1:
        raise policy.ToolError("the revision identifies several merged release merge requests")
    return {"head": matches[0]["sha"], "number": matches[0]["iid"]} if matches else None


def validated(directory: Path, settings: dict, review: dict, sha: str) -> None:
    """The Release Review Head Passed Its Validation And Its Tree Is Exactly The Merged Tree."""
    head = review["head"]
    if settings["provider"] == "github":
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
        return
    # The merge request's latest pipeline ran on its head and must have succeeded there.
    merged_review = document(settings, f"merge_requests/{review['number']}")
    pipeline = merged_review.get("head_pipeline") if isinstance(merged_review, dict) else None
    if not isinstance(pipeline, dict) or pipeline.get("sha") != head or pipeline.get("status") != "success":
        raise policy.ToolError(f"release MR !{review['number']} has no green pipeline for its head {head}")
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
    """Delete A Remote Branch If It Still Exists, Since Native Source-Branch Removal Usually Got There First."""
    if settings["provider"] == "github":
        name = urllib.parse.quote(branch, safe="/")
        if document(settings, "git/ref/heads/" + name) is None:
            return False
        request(settings, "git/refs/heads/" + name, "DELETE")
    else:
        endpoint = "repository/branches/" + urllib.parse.quote(branch, safe="")
        if document(settings, endpoint) is None:
            return False
        request(settings, endpoint, "DELETE")
    return True


def create_tag(settings: dict, tag: str, sha: str) -> None:
    """Create The Lightweight Release Tag Through The Provider With The Release Token."""
    if settings["provider"] == "github":
        document(settings, "git/refs", "POST", {"ref": "refs/tags/" + tag, "sha": sha})
    else:
        document(settings, "repository/tags", "POST", {"tag_name": tag, "ref": sha})


def remote_tag(settings: dict, tag: str) -> str | None:
    """The Commit A Remote Tag Identifies, Peeling Annotated Tags."""
    name = urllib.parse.quote(tag, safe="")
    if settings["provider"] == "github":
        existing = document(settings, "git/ref/tags/" + name)
        if not existing:
            return None
        target = existing.get("object", {})
        if target.get("type") == "tag":
            target = (document(settings, "git/tags/" + target["sha"]) or {}).get("object", {})
        return target.get("sha")
    existing = document(settings, "repository/tags/" + name)
    return existing.get("commit", {}).get("id") if existing else None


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
