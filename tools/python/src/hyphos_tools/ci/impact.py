# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Select Conservative CI Jobs From Complete Changed Paths."""

# === Imports === #

# Standard Library Imports
import json
import os
import re
import subprocess
from pathlib import Path

# Third Party Imports

# Local Imports
from ..process import spawn_flags

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# Each Job Lists the Jobs Whose Outputs It Consumes.
PLAN = {
    "dependencies": {
        "check": [],
        "build_product": [],
        "build_tests": [],
        "generated": ["build_product"],
        "package": ["build_product"],
        "test_library": ["build_tests"],
        "test_bindings": ["build_product"],
        "test_tooling": [],
        "rehearsal": ["package"],
    },
    # A Changed Path Matching No Rule Selects the Full Graph.
    "rules": [{"include": [r"docs/.*", r".*\.md"], "exclude": [], "jobs": ["check"]}],
}

# === Types === #

# === Classes === #

# === Public Functions === #


def changed_paths(target: str, root: Path | None = None) -> set[str] | None:
    """Include Deleted, Added, Dirty and Untracked Paths Against One Merge Base."""

    def git(*arguments: str) -> str:
        return subprocess.check_output(
            ["git", *arguments],
            cwd=root,
            creationflags=spawn_flags(),
            stderr=subprocess.DEVNULL,
            timeout=30,
        ).decode("utf-8")

    try:
        revision = git("rev-parse", "--verify", "--end-of-options", target + "^{commit}").strip()
        bases = git("merge-base", "--all", revision, "HEAD").splitlines()
        if len(bases) != 1:
            return None
        diff = git("diff", "--name-only", "--no-renames", "-z", bases[0], "--")
        untracked = git("ls-files", "--others", "--exclude-standard", "-z")
        return set(filter(None, diff.split("\0") + untracked.split("\0")))
    except (OSError, UnicodeError, subprocess.SubprocessError):
        return None


def select(plan: dict, paths: set[str] | None) -> set[str]:
    """Match Every Changed Path and Preserve the Complete Dependency Closure."""
    graph = plan["dependencies"]
    full = set(graph)
    if not paths:
        return full
    selected = set()
    for path in paths:
        matching = [rule for rule in plan["rules"] if _matches(rule["include"], path) and not _matches(rule["exclude"], path)]
        if not matching:
            return full
        for rule in matching:
            selected.update(rule["jobs"])
    return close(graph, selected)


def close(graph: dict, selected: set[str]) -> set[str]:
    """Include Every Dependency; Unknown Jobs Conservatively Select the Full Graph."""
    selected = set(selected)
    pending = list(selected)
    while pending:
        job = pending.pop()
        if job not in graph:
            return set(graph)
        for dependency in graph[job]:
            if dependency not in selected:
                selected.add(dependency)
                pending.append(dependency)
    return selected


def scope(selected: set[str], value: str = "", graph: set[str] | None = None) -> set[str]:
    """Dev Pushes Run Every Job That Fills a Cache Reviews Restore; Only a Release Review Rehearses Publication."""
    if value == "release":
        # A Release Review Proves the Complete Graph and Rehearses Publication, So Its Merge Is All That Remains.
        return set(graph) if graph is not None else _jobs(PLAN)
    selected = selected - {"rehearsal"}
    if value == "build":
        return selected & {"check", "build_product", "build_tests"}
    if value in ("draft", "closed"):
        # Draft and Closed Reviews Run No Jobs; Only the Ready Review's Validation Counts as Evidence.
        return set()
    if value:
        raise ValueError(f"unknown impact scope: {value}")
    return selected


def event_scope() -> str:
    """The Scope the Provider Event Implies: Closed, Draft or Release Reviews, Else IMPACT_SCOPE."""
    explicit = os.environ.get("IMPACT_SCOPE", "")
    if os.environ.get("GITHUB_EVENT_NAME") != "pull_request" or not (path := os.environ.get("GITHUB_EVENT_PATH")):
        return explicit
    event = json.loads(Path(path).read_text(encoding="utf-8"))
    if event.get("action") == "closed":
        return "closed"
    review = event.get("pull_request", {})
    if review.get("draft"):
        return "draft"
    if review.get("head", {}).get("ref", "").startswith("release/v"):
        return "release"
    return explicit


def selection(root: Path, plan: dict = PLAN, target: str = "origin/dev") -> set[str]:
    """Resolve Portable Local Impact From the Project's Changes."""
    return select(plan, changed_paths(target, root))


def main(plan: dict = PLAN) -> None:
    """The Provider Supplies the Target; Missing Context Selects Full Proof."""
    target = os.environ.get("IMPACT_TARGET")
    paths = changed_paths(target) if target else None
    selected = scope(select(plan, paths), event_scope(), _jobs(plan))
    result = json.dumps(sorted(selected), separators=(",", ":"))
    if output := os.environ.get("GITHUB_OUTPUT"):
        with Path(output).open("a", encoding="utf-8") as stream:
            stream.write(f"jobs={result}\n")
    print(result)


# === Private Functions === #


def _jobs(plan: dict) -> set[str]:
    return set(plan["dependencies"])


def _matches(patterns: list[str], path: str) -> bool:
    return any(re.fullmatch(pattern, path) is not None for pattern in patterns)


# === Entry Point === #

if __name__ == "__main__":
    main()
