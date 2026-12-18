# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Cache Pruning Keeps the Newest Cache of Each Family."""

# === Imports === #

# Standard Library Imports
import contextlib
import io
import json
import os
import tempfile
import unittest
import urllib.error
from email.message import Message
from pathlib import Path
from typing import Any
from unittest.mock import patch

# Third Party Imports
# Local Imports
from hyphos_tools.ci import cache_prune

# Type Checking Imports


# === Public Exports === #

# === Constants === #

LOCK = "7de6e5aa27ffcb3503291139430d0a379a951b3953e4a58e4c5b64214751da6e"
OLD = "c99ae6cec9057da4ea0c6b510e227c58c13460c5ae7e44769e7700adccadd4dc"


# === Types === #

# === Classes === #


class CachePruningTests(unittest.TestCase):
    def test_families_drop_only_revision_segments(self) -> None:
        self.assertEqual(cache_prune.family(f"hyphos-v1-sccache-Windows-X64-tests-dev-{LOCK}"), "hyphos-v1-sccache-Windows-X64-tests-dev")
        self.assertEqual(cache_prune.family(f"hyphos-v1-sccache-Linux-X64-release-{LOCK}"), "hyphos-v1-sccache-Linux-X64-release")
        self.assertEqual(cache_prune.family(f"hyphos-v1-cargo-Linux-X64-{LOCK}"), "hyphos-v1-cargo-Linux-X64")
        self.assertEqual(
            cache_prune.family(f"hyphos-v1-mise-Windows-X64-win25-vs2026-20261207.335.1-tools0123456789abcdef-{OLD}-{LOCK}"),
            "hyphos-v1-mise-Windows-X64-win25-vs2026-20261207.335.1-tools0123456789abcdef",
        )

    def test_superseded_keeps_newest_per_ref_and_family(self) -> None:
        caches = [
            _cache(1, f"hyphos-v1-sccache-Linux-X64-tests-dev-{OLD}", "2026-12-01T00:00:00Z"),
            _cache(2, f"hyphos-v1-sccache-Linux-X64-tests-dev-{LOCK}", "2026-12-10T00:00:00Z"),
            _cache(3, f"hyphos-v1-sccache-Linux-X64-dev-{OLD}", "2026-12-01T00:00:00Z"),
            _cache(4, f"hyphos-v1-uv-Linux-X64-{LOCK}-100", "2026-12-02T00:00:00Z"),
            _cache(5, f"hyphos-v1-uv-Linux-X64-{LOCK}-200", "2026-12-03T00:00:00Z"),
            _cache(6, f"hyphos-v1-uv-Linux-X64-{LOCK}-300", "2026-12-04T00:00:00Z", "refs/pull/7/merge"),
            _cache(7, f"hyphos-v1-uv-Linux-X64-{LOCK}-400", "2026-12-05T00:00:00Z", "refs/pull/8/merge"),
        ]
        self.assertEqual(sorted(cache["id"] for cache in cache_prune.superseded(caches)), [1, 4])
        self.assertEqual(sorted(cache["id"] for cache in cache_prune.superseded(caches, "refs/pull/8/merge")), [1, 4, 7])

    def test_run_deletes_superseded_caches_of_a_closed_pull_request(self) -> None:
        temporary_directory = tempfile.TemporaryDirectory()
        try:
            event = Path(temporary_directory.name) / "event.json"
            event.write_text(json.dumps({"action": "closed", "number": 8}))
            pages = [
                [_cache(index, f"hyphos-v1-uv-Linux-X64-{LOCK}-{index}", f"2026-12-{index % 28 + 1:02}T00:00:00Z") for index in range(100)],
                [_cache(100, f"hyphos-v1-uv-Linux-X64-{LOCK}-100", "2026-12-01T00:00:00Z", "refs/pull/8/merge")],
            ]
            calls: list[tuple[str, str]] = []

            def request(method: str, path: str) -> dict[str, Any] | None:
                calls.append((method, path))
                if path.endswith("/caches/5"):
                    raise urllib.error.HTTPError(path, 404, "Not Found", Message(), None)
                return {"actions_caches": pages.pop(0)} if method == "GET" else None

            environment = {"GITHUB_REPOSITORY": "owner/product", "GITHUB_EVENT_NAME": "pull_request", "GITHUB_EVENT_PATH": str(event)}
            output = io.StringIO()
            with patch.dict(os.environ, environment, clear=True), contextlib.redirect_stdout(output):
                self.assertEqual(cache_prune.run(request), 0)
            deleted = [path for method, path in calls if method == "DELETE"]
            self.assertEqual(len([method for method, _ in calls if method == "GET"]), 2)
            self.assertEqual(len(deleted), 100)
            self.assertIn("repos/owner/product/actions/caches/100", deleted)
            lines = output.getvalue().splitlines()
            kept = lines.index("::group::Kept Caches")
            self.assertEqual(lines[kept + 1 : lines.index("::endgroup::")], [line for line in lines if line.startswith("Keep Cache: ")])
            self.assertEqual(len([line for line in lines if line.startswith("Prune Cache: ")]), 100)
            self.assertEqual(lines[-1], "Prune Caches: Released 0.0 GiB")
        finally:
            temporary_directory.cleanup()


# === Public Functions === #

# === Private Functions === #


def _cache(identifier: int, key: str, created: str, ref: str = "refs/heads/dev") -> dict[str, Any]:
    return {"id": identifier, "key": key, "created_at": created, "ref": ref, "size_in_bytes": 1}


# === Entry Point === #
