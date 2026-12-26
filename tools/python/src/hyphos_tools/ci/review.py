# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Find a Green Review of This Exact Tree and Name Its Package Artifacts."""

# === Imports === #

# Standard Library Imports
import json
import os
import re
import subprocess
import tomllib
import urllib.parse
from pathlib import Path

# Third Party Imports

# Local Imports
from ..process import spawn_flags

# Type Checking Imports

# === Public Exports === #

# === Constants === #

OID = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?")
VALIDATION = "CI / Validation"

# === Types === #

# === Classes === #

# === Public Functions === #


def command(*args: str) -> str:
    return subprocess.run(
        args,
        check=True,
        capture_output=True,
        text=True,
        timeout=120,
        creationflags=spawn_flags(),
    ).stdout.strip()


def request(endpoint: str):
    return json.loads(command("gh", "api", f"repos/{os.environ['GITHUB_REPOSITORY']}/{endpoint}"))


def pages(endpoint: str, key: str | None = None) -> list:
    values = []
    for page in range(1, 101):
        separator = "&" if "?" in endpoint else "?"
        response = request(f"{endpoint}{separator}per_page=100&page={page}")
        batch = response[key] if key else response
        if not isinstance(batch, list):
            raise TypeError("invalid provider page")
        values.extend(batch)
        if len(batch) < 100:
            return values
    raise ValueError("provider pagination limit")


def same_tree(head, tree: str) -> bool:
    if not isinstance(head, str) or OID.fullmatch(head) is None:
        return False
    command("git", "fetch", "--quiet", "--no-tags", "--no-write-fetch-head", "origin", head)
    return command("git", "rev-parse", "--verify", head + "^{tree}") == tree


def review_run(run: dict, review: dict) -> bool:
    if run.get("head_sha") != review["head"]["sha"]:
        return False
    associations = run.get("pull_requests")
    if associations:
        return any(pr.get("number") == review["number"] for pr in associations)
    # GitHub Can Drop the Association After the Merged Source Branch Is Deleted.
    repository = review["head"].get("repo", {}).get("id")
    return (
        associations == []
        and isinstance(repository, int)
        and repository > 0
        and run.get("event") == "pull_request"
        and run.get("head_branch") == review["head"]["ref"]
        and run.get("head_repository", {}).get("id") == repository
        and run.get("repository", {}).get("id") == review.get("base", {}).get("repo", {}).get("id")
        and isinstance(run.get("repository", {}).get("id"), int)
    )


def validation_run(runs: list, jobs_for) -> tuple[dict, list]:
    for run in sorted(runs, key=lambda item: item["id"], reverse=True):
        if run.get("display_title") in ("CI / Closed Review", "CI / Draft Review"):
            continue
        if run.get("display_title") != VALIDATION or run.get("status") != "completed" or run.get("conclusion") != "success":
            raise ValueError("review run is not green validation")
        jobs = jobs_for(run["id"])
        gates = [job for job in jobs if job.get("name") == "Check / CI / Required"]
        if len(gates) != 1 or gates[0].get("conclusion") != "success":
            raise ValueError("review required gate is not green")
        if not jobs or any(job.get("conclusion") not in ("success", "skipped") for job in jobs):
            raise ValueError("review jobs are not green")
        return run, jobs
    raise ValueError("review has no validation run")


def validation(run: dict, review: dict) -> bool:
    """Whether A CI Run Is This Review's Validation Run, Never Its Closed Or Draft Review Run."""
    return review_run(run, review) and run.get("event") == "pull_request" and run.get("display_title") == VALIDATION


def release_mode() -> dict[str, str]:
    """Decide Whether This Release Run Tags A Merged Release Review, Refreshes The Standing One, Or Skips."""
    sha = command("git", "rev-parse", "HEAD")
    if sha != os.environ["GITHUB_SHA"]:
        raise ValueError("release decision checkout differs from event revision")
    event = os.environ["GITHUB_EVENT_NAME"]
    completion = (
        json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))["workflow_run"] if event == "workflow_run" else {}
    )
    # dev's Own Green Validation Refreshes The Standing Release Review; A Dispatch Refreshes It On Demand.
    refresh = event == "workflow_dispatch" or (
        completion.get("event") == "push"
        and completion.get("head_sha") == sha
        and completion.get("display_title") == VALIDATION
        and completion.get("conclusion") == "success"
    )
    fallback = {"mode": "prepare" if refresh else "skip", "sha": ""}
    version = tomllib.loads(Path("tools/project.toml").read_text(encoding="utf-8"))["version"]["value"]
    tag = f"v{version}"
    if command("git", "ls-remote", "--tags", "origin", f"refs/tags/{tag}"):
        return fallback
    repository = os.environ["GITHUB_REPOSITORY"]
    head = urllib.parse.quote(f"{repository.split('/')[0]}:release/{tag}", safe="")
    reviews = [
        review
        for review in pages(f"pulls?state=closed&base=dev&head={head}")
        if review.get("merged_at")
        and review.get("head", {}).get("ref") == f"release/{tag}"
        and all(review.get(side, {}).get("repo", {}).get("full_name") == repository for side in ("base", "head"))
    ]
    if not reviews:
        return fallback
    review = max(reviews, key=lambda item: item["merged_at"])
    target = review.get("merge_commit_sha") or ""
    if OID.fullmatch(target) is None:
        return fallback
    try:
        command("git", "merge-base", "--is-ancestor", target, sha)
    except subprocess.CalledProcessError:
        return fallback
    if tomllib.loads(command("git", "show", f"{target}:tools/project.toml"))["version"]["value"] != version:
        return fallback
    if completion.get("event") == "pull_request":
        # The Closed Review Run On The Same Head Completes Too; Only The Validation Run Carries Evidence.
        runs = [completion]
    else:
        # A Dispatch Or dev's Validation After The Merge Looks Up The Review's Own Validation.
        runs = pages(f"actions/workflows/ci.yml/runs?event=pull_request&head_sha={review['head']['sha']}", "workflow_runs")
    runs = [run for run in runs if validation(run, review)]
    if any(run.get("status") == "completed" and run.get("conclusion") == "success" for run in runs):
        return {"mode": "tag", "sha": target}
    if any(run.get("status") != "completed" for run in runs):
        # Its Completion Starts Release Again, So Preparing Now Would Open A Second Release Commit.
        print(f"{tag} review validation is still running; wait for it", flush=True)
        return {"mode": "skip", "sha": ""}
    # A Dispatch Prepares The Untagged Version Again From dev, Without Reverting The Unvalidated Release Commit.
    return fallback


def lookup() -> dict[str, str]:
    sha = command("git", "rev-parse", "HEAD")
    tree = command("git", "rev-parse", "HEAD^{tree}")
    if OID.fullmatch(tree) is None:
        raise ValueError("invalid checkout tree")
    reviews = [
        review
        for review in pages(f"commits/{sha}/pulls")
        if review.get("merged_at") and review.get("merge_commit_sha") == sha and review.get("base", {}).get("ref") == "dev"
    ]
    if len(reviews) != 1:
        raise ValueError("no unambiguous merged review")
    review = reviews[0]
    head = review["head"]["sha"]
    branch = review["head"]["ref"]
    if not same_tree(head, tree):
        raise ValueError("review tree differs")
    profile = "release" if branch.startswith("release/v") and os.environ.get("REVIEW_RELEASE") == "true" else "dev"
    tag = os.environ.get("GITHUB_REF", "").startswith("refs/tags/")
    if tag and profile != "release":
        raise ValueError("tag requires release-profile evidence")
    required = json.loads(os.environ.get("REVIEW_PACKAGES", "[]"))
    if tag or os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch":
        required += json.loads(os.environ.get("REVIEW_BUILDS", "[]"))
    runs = pages(f"actions/workflows/ci.yml/runs?event=pull_request&head_sha={head}", "workflow_runs")
    run, _ = validation_run(
        [run for run in runs if review_run(run, review)],
        lambda identifier: pages(f"actions/runs/{identifier}/jobs?filter=latest", "jobs"),
    )
    artifacts = pages(f"actions/runs/{run['id']}/artifacts", "artifacts")
    for name in required:
        matches = [artifact for artifact in artifacts if artifact.get("name") == name.replace("PROFILE", profile)]
        if len(matches) != 1 or matches[0].get("expired") is not False:
            raise ValueError("review package unavailable")
    if not isinstance(run["id"], int) or run["id"] <= 0:
        raise ValueError("invalid review run ID")
    protected = os.environ.get("GITHUB_REF_PROTECTED") == "true"
    if tag and not protected:
        raise ValueError("release tag must be protected")
    version = branch.removeprefix("release/") if profile == "release" else f"dev.{run['id']}+{head[:8]}"
    if re.fullmatch(r"(?:v\d+\.\d+\.\d+|dev\.\d+\+[0-9a-f]{8})", version) is None:
        raise ValueError("invalid review version")
    return {
        "validated": "true",
        "review_run": str(run["id"]),
        "review_profile": profile,
        "review_sha": head,
        "review_version": version,
        "stable_release": str(bool(tag and protected)).lower(),
    }


def main() -> None:
    result = {
        "validated": "false",
        "review_run": "",
        "review_profile": "",
        "review_sha": "",
        "review_version": "",
        "stable_release": "false",
    }
    try:
        result = lookup()
    except Exception as error:
        if os.environ.get("REVIEW_REQUIRED") == "true":
            raise ValueError("required release review evidence unavailable") from error
        # Never Print Provider Responses, Commands or Credentials on Lookup Failure.
        print(f"Review evidence unavailable ({type(error).__name__}); running the full pipeline")
    output = Path(os.environ.get("GITHUB_OUTPUT", "target/ci/validated.env"))
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("a", encoding="utf-8", newline="\n") as stream:
        stream.write("".join(f"{key}={value}\n" for key, value in result.items()))
    print(f"validated={result['validated']} review_run={result['review_run']}")


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    print("::group::Review / Release", flush=True)
    try:
        main()
    finally:
        print("::endgroup::", flush=True)
