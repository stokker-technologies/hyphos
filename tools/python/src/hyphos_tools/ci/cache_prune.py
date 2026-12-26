# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Prune Superseded GitHub Actions Caches So Fresh Saves Stay Within the Storage Budget."""

# === Imports === #

# Standard Library Imports
import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable, Iterable, Mapping
from pathlib import Path
from typing import Any

# Third Party Imports
# Local Imports

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Trailing Key Segments That Only Identify a Revision: Lockfile Hashes, Commit Hashes, Run Ids and Attempts.
REVISION = re.compile(r"[0-9a-f]{7,}|[0-9]+")

# === Types === #

Request = Callable[[str, str], dict[str, Any] | None]

# === Classes === #

# === Public Functions === #


def family(key: str) -> str:
    """Name the Cache a Key Revises by Dropping Its Trailing Revision Segments."""
    segments = key.split("-")
    while len(segments) > 1 and REVISION.fullmatch(segments[-1]):
        segments.pop()
    return "-".join(segments)


def superseded(caches: Iterable[Mapping[str, Any]], closed: str | None = None) -> list[Mapping[str, Any]]:
    """Select Every Cache but the Newest of Each Family on Each Ref, and Every Cache of a Closed Pull Request Ref."""
    newest: dict[tuple[str, str], Mapping[str, Any]] = {}
    selected = []
    for cache in sorted(caches, key=lambda cache: (cache["created_at"], cache["id"]), reverse=True):
        if closed is not None and cache["ref"] == closed:
            selected.append(cache)
            continue
        scope = (cache["ref"], family(cache["key"]))
        if scope in newest:
            selected.append(cache)
        else:
            newest[scope] = cache
    return selected


def run(request: Request | None = None) -> int:
    repository = os.environ["GITHUB_REPOSITORY"]
    call = request or _request
    closed = None
    if os.environ.get("GITHUB_EVENT_NAME") == "pull_request":
        event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))
        if event.get("action") == "closed":
            closed = f"refs/pull/{event['number']}/merge"
    caches = []
    page = 1
    while True:
        response = call("GET", f"repos/{repository}/actions/caches?per_page=100&page={page}&sort=created_at&direction=desc") or {}
        entries = response.get("actions_caches", [])
        caches.extend(entries)
        if len(entries) < 100:
            break
        page += 1
    pruned = superseded(caches, closed)
    identifiers = {cache["id"] for cache in pruned}
    print(f"Prune Caches: Listed {len(caches)}, Pruning {len(pruned)}", flush=True)
    print("::group::Kept Caches", flush=True)
    for cache in caches:
        if cache["id"] not in identifiers:
            print(f"Keep Cache: {_describe(cache)}", flush=True)
    print("::endgroup::", flush=True)
    released = 0
    for cache in pruned:
        print(f"Prune Cache: {_describe(cache)}", flush=True)
        try:
            call("DELETE", f"repos/{repository}/actions/caches/{cache['id']}")
        except urllib.error.HTTPError as error:
            # A Concurrent Prune of Another Ref Already Deleted It.
            if error.code != 404:
                raise
            continue
        released += cache.get("size_in_bytes", 0)
    print(f"Prune Caches: Released {released / 2**30:.1f} GiB", flush=True)
    return 0


# === Private Functions === #


def _describe(cache: Mapping[str, Any]) -> str:
    return f"{cache['ref']} {cache['key']} ({cache.get('size_in_bytes', 0) / 2**20:.0f} MiB, {cache['created_at']})"


def _request(method: str, path: str) -> dict[str, Any] | None:
    base = os.environ.get("GITHUB_API_URL", "https://api.github.com")
    request = urllib.request.Request(
        urllib.parse.urljoin(base + "/", path),
        method=method,
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": "Bearer " + os.environ["GITHUB_TOKEN"],
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )
    response = urllib.request.urlopen(request, timeout=60)
    try:
        body = response.read()
    finally:
        response.close()
    return json.loads(body) if body else None


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(run())
