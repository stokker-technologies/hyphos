# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Development Selection And Release Publication Boundaries."""

# === Imports === #

# Standard Library Imports
import contextlib
import copy
import email.message
import hashlib
import io
import json
import os
import subprocess
import tempfile
import unittest
import urllib.error
import urllib.parse
from pathlib import Path
from unittest.mock import patch

# Third Party Imports
# Local Imports
from hyphos_tools.ci import nightly_freshness
from hyphos_tools import policy
from hyphos_tools.release import nightly, registry

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]
OLD = "b" * 40
NEW = "a" * 40
LATER = "c" * 40

# === Types === #

# === Classes === #


class FreshnessTests(unittest.TestCase):
    def test_only_a_complete_published_current_nightly_is_fresh(self):
        action = vars(nightly_freshness)
        release: dict = {
            "draft": False,
            "prerelease": True,
            "body": f"[`{NEW[:8]}`](https://github.com/owner/repo/commit/{NEW})",
            "assets": [
                {"name": name, "state": "uploaded", "size": 1}
                for name in (
                    "release.json",
                    "SHA256SUMS",
                    "hyphos-0.1.5-cp310-abi3-manylinux_2_39_x86_64.whl",
                    "hyphos-0.1.5-cp310-abi3-win_amd64.whl",
                )
            ],
        }
        self.assertTrue(action["fresh"](release, NEW, NEW))
        self.assertFalse(action["fresh"](release, OLD, NEW))
        for changes in ({"draft": True}, {"prerelease": False}, {"body": ""}, {"assets": release["assets"][:-1]}):
            self.assertFalse(action["fresh"]({**release, **changes}, NEW, NEW))
        for state, size in (("new", 1), ("uploaded", 0)):
            incomplete = copy.deepcopy(release)
            incomplete["assets"][-1].update(state=state, size=size)
            self.assertFalse(action["fresh"](incomplete, NEW, NEW))
        mismatched = copy.deepcopy(release)
        mismatched["assets"][-1]["name"] = "hyphos-0.1.4-cp310-abi3-win_amd64.whl"
        self.assertFalse(action["fresh"](mismatched, NEW, NEW))

    def test_missing_release_builds_and_api_errors_fail(self):
        action = vars(nightly_freshness)
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        output = Path(temporary.name) / "output"
        environment = {"GITHUB_REPOSITORY": "owner/repo", "GITHUB_SHA": NEW, "GITHUB_OUTPUT": str(output)}
        self.enterContext(patch.dict(os.environ, environment))
        command = self.enterContext(patch.object(subprocess, "run"))
        command.return_value = subprocess.CompletedProcess([], 1, "", "gh: Not Found (HTTP 404)")
        action["main"]()
        self.assertEqual(output.read_text(), "build=true\n")
        command.assert_called_once()
        command.return_value = subprocess.CompletedProcess([], 1, "", "gh: Forbidden (HTTP 403)")
        with self.assertRaises(RuntimeError):
            action["main"]()

    def test_stale_release_builds_without_querying_queued_runs(self):
        action = vars(nightly_freshness)
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        output = Path(temporary.name) / "output"
        environment = {"GITHUB_REPOSITORY": "owner/repo", "GITHUB_SHA": NEW, "GITHUB_OUTPUT": str(output)}
        self.enterContext(patch.dict(os.environ, environment))
        command = self.enterContext(patch.object(subprocess, "run"))
        command.side_effect = [
            subprocess.CompletedProcess([], 0, json.dumps({"draft": False, "prerelease": True, "body": "", "assets": []}), ""),
            subprocess.CompletedProcess([], 0, json.dumps({"sha": OLD}), ""),
        ]
        action["main"]()
        self.assertEqual(output.read_text(), "build=true\n")
        self.assertEqual(
            [call.args[0][-1] for call in command.call_args_list],
            ["repos/owner/repo/releases/tags/nightly", "repos/owner/repo/commits/nightly"],
        )


class ChannelTests(unittest.TestCase):
    def test_nightly_source(self):
        base = {"GITHUB_REPOSITORY": "owner/repo", "GITHUB_RUN_ID": "42", "GITHUB_SHA": "a" * 40, "GITHUB_SERVER_URL": "https://github.com"}
        expected = ("a" * 40, "42", "https://github.com/owner/repo/actions/runs/42")
        for event in ("schedule", "workflow_dispatch"):
            environment = {**base, "GITHUB_EVENT_NAME": event, "GITHUB_REF": "refs/heads/dev"}
            with self.subTest(event=event), patch.dict(os.environ, environment, clear=True):
                self.assertEqual(nightly._source(True), expected)

        for event, ref in (("workflow_dispatch", "refs/heads/feature"), ("push", "refs/heads/dev")):
            environment = {**base, "GITHUB_EVENT_NAME": event, "GITHUB_REF": ref}
            with self.subTest(event=event, ref=ref), patch.dict(os.environ, environment, clear=True), self.assertRaises(policy.ToolError):
                nightly._source(True)

    def test_publication_replaces_previous(self):
        for previous in (True, False):
            with self.subTest(previous=previous), tempfile.TemporaryDirectory() as temporary:
                directory, files = _staged_files(Path(temporary))
                github = FakeGitHub(previous=previous)
                github.releases[3] = {"id": 3, "name": "v0.1.2", "tag_name": "v0.1.2", "draft": False, "prerelease": False}
                github.releases[4] = {"id": 4, "name": nightly.TITLE, "tag_name": "untagged-4", "draft": True, "prerelease": True}
                github.assets.update({3: [], 4: []})
                with github.patched():
                    nightly._github(directory, {}, files, NEW, "7", "notes")
                published = github.published()
                self.assertEqual(published["target_commitish"], NEW)
                self.assertTrue(published["prerelease"])
                self.assertEqual(github.tag, NEW)
                self.assertEqual({asset["name"] for asset in github.assets[published["id"]]}, {item["name"] for item in files})
                self.assertEqual(set(github.releases), {3, published["id"]})

    def test_failure_before_swap_keeps_previous(self):
        for fault in ("create", "upload:linux.zip", "upload:SHA256SUMS", "size", "pending", "digest"):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as temporary:
                directory, files = _staged_files(Path(temporary))
                github = FakeGitHub(previous=True, faults={fault})
                before = copy.deepcopy((github.releases, github.assets, github.tag))
                with github.patched(), self.assertRaises(policy.ToolError):
                    nightly._github(directory, {}, files, NEW, "7", "notes")
                self.assertEqual((github.releases, github.assets, github.tag), before)

    def test_transient_upload_failure_retries(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory, files = _staged_files(Path(temporary))
            github = FakeGitHub(previous=True, faults={"partial:windows.zip"})
            with github.patched():
                nightly._github(directory, {}, files, NEW, "7", "notes")
            names = [asset["name"] for asset in github.assets[github.published()["id"]]]
            self.assertEqual(sorted(names), sorted(item["name"] for item in files))

    def test_failure_during_swap_restores_previous(self):
        for fault in ("tag-create", "draft-previous", "publish", "lookup"):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as temporary:
                directory, files = _staged_files(Path(temporary))
                github = FakeGitHub(previous=True, faults={fault})
                before = copy.deepcopy((github.releases, github.assets, github.tag))
                with github.patched(), self.assertRaises(policy.ToolError):
                    nightly._github(directory, {}, files, NEW, "7", "notes")
                self.assertEqual((github.releases, github.assets, github.tag), before)

    def test_superseded_and_immutable_previous(self):
        for state in ("superseded", "immutable"):
            with self.subTest(state=state), tempfile.TemporaryDirectory() as temporary:
                directory, files = _staged_files(Path(temporary))
                github = FakeGitHub(previous=True)
                if state == "superseded":
                    github.releases[1]["body"] = "| CI Run | [9](https://example.invalid/9) |"
                else:
                    github.releases[1]["immutable"] = True
                before = copy.deepcopy((github.releases, github.assets, github.tag))
                with github.patched():
                    if state == "superseded":
                        nightly._github(directory, {}, files, NEW, "7", "notes")
                    else:
                        with self.assertRaisesRegex(policy.ToolError, "Enable release immutability"):
                            nightly._github(directory, {}, files, NEW, "7", "notes")
                self.assertEqual((github.releases, github.assets, github.tag), before)

    def test_dev_workflow_change_supersedes(self):
        for workflows, published in (("changed", False), ("same", True)):
            with self.subTest(workflows=workflows), tempfile.TemporaryDirectory() as temporary:
                directory, files = _staged_files(Path(temporary))
                github = FakeGitHub(previous=True)
                github.dev = LATER
                github.workflows[LATER] = "changed-workflows" if workflows == "changed" else github.workflows[NEW]
                before = copy.deepcopy((github.releases, github.assets, github.tag))
                with github.patched():
                    nightly._github(directory, {}, files, NEW, "7", "notes")
                if published:
                    self.assertEqual(github.published()["target_commitish"], NEW)
                else:
                    self.assertEqual((github.releases, github.assets, github.tag), before)

    def test_repository_immutability_is_reported(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory, files = _staged_files(Path(temporary))
            github = FakeGitHub(previous=True, immutable=True)
            with github.patched(), self.assertRaisesRegex(policy.ToolError, "Enable release immutability"):
                nightly._github(directory, {}, files, NEW, "7", "notes")
            self.assertEqual(github.published()["target_commitish"], NEW)


class ProviderRetryTests(unittest.TestCase):
    def test_transient_responses(self):
        cases = (
            ("DELETE", [502, 404], None, 2),
            ("GET", [503, 503, 200], b"{}", 3),
            ("POST", [429, 200], b"{}", 2),
            ("POST", [502], policy.ToolError, 1),
            ("PATCH", [502, 502, 502, 502], policy.ToolError, registry.RETRY_ATTEMPTS),
            ("PUT", [404], policy.ToolError, 1),
        )
        for method, codes, expected, calls in cases:
            with self.subTest(method=method, codes=codes):
                opener = FakeOpener(codes)
                pauses: list[float] = []
                with (
                    patch.dict(os.environ, {"GH_TOKEN": "token"}, clear=True),
                    patch.object(registry.urllib.request, "build_opener", return_value=opener),
                    patch.object(registry.time, "sleep", side_effect=pauses.append),
                ):
                    settings = {"provider": "github", "repository": "owner/repo"}
                    if expected is policy.ToolError:
                        with self.assertRaises(policy.ToolError):
                            registry.request(settings, "releases/1", method)
                    else:
                        self.assertEqual(registry.request(settings, "releases/1", method), expected)
                self.assertEqual(opener.methods, [method] * calls)
                self.assertEqual(pauses, [registry.RETRY_PAUSE_SECONDS * 2**index for index in range(calls - 1)])


class CratePublicationTests(unittest.TestCase):
    PACKAGES = {"hyphos": {"version": "0.1.9", "dependencies": []}}
    THROTTLED = "error: failed to publish\n  the remote server responded with an error (status 429 Too Many Requests): try again"

    def publish(self, outcomes: list, listed: list[bool]) -> list[float]:
        """Run One Crate's Publication Against Scripted Cargo Outcomes And Index Answers; Returns The Waits."""
        waits: list[float] = []
        self.enterContext(patch.object(registry.subprocess, "run", side_effect=outcomes))
        self.enterContext(patch.object(registry, "crate_published", side_effect=listed))
        registry._publish_crates(ROOT, self.PACKAGES, 1000, sleep=waits.append, clock=lambda: 0)
        return waits

    def test_only_the_index_establishes_publication(self):
        failed = registry.subprocess.CompletedProcess([], 101, "", "error: crate version `0.1.9` is already uploaded")
        self.assertEqual(self.publish([failed], [False, True]), [])
        timed_out = registry.subprocess.TimeoutExpired("cargo", 1)
        self.assertEqual(self.publish([timed_out], [False, True]), [])

    def test_unlisted_failures_raise(self):
        # Text claiming an existing version is no evidence; neither is a bare 429 inside a hash.
        for stderr in ("error: crate version already exists", "error: checksum 4290aa mismatch"):
            with self.subTest(stderr=stderr), self.assertRaises(policy.ToolError):
                self.publish([registry.subprocess.CompletedProcess([], 101, "", stderr)], [False, False])
        with self.assertRaisesRegex(policy.ToolError, "timed out"):
            self.publish([registry.subprocess.TimeoutExpired("cargo", 1)], [False, False])

    def test_throttling_waits_then_publishes(self):
        for stderr in (self.THROTTLED, "error: failed to get a 200 OK response, got 429"):
            with self.subTest(stderr=stderr):
                throttled = registry.subprocess.CompletedProcess([], 101, "", stderr)
                waits = self.publish([throttled, registry.subprocess.CompletedProcess([], 0, "", "")], [False, False])
                self.assertEqual(waits, [registry.RATE_INTERVAL])

    def test_budget_bounds_every_attempt(self):
        run = self.enterContext(patch.object(registry.subprocess, "run", return_value=registry.subprocess.CompletedProcess([], 0, "", "")))
        self.enterContext(patch.object(registry, "crate_published", return_value=False))
        registry._publish_crates(ROOT, self.PACKAGES, 1000, sleep=lambda wait: None, clock=lambda: 400)
        self.assertEqual(run.call_args.kwargs["timeout"], 600)
        with self.assertRaisesRegex(policy.ToolError, "outlasted"):
            registry._publish_crates(ROOT, self.PACKAGES, 1000, sleep=lambda wait: None, clock=lambda: 1000)


class FakeOpener:
    """Answer Each Provider Request With The Next Scripted Status."""

    def __init__(self, codes: list[int]):
        self.codes = list(codes)
        self.methods: list[str] = []

    def open(self, request, timeout):
        self.methods.append(request.get_method())
        code = self.codes.pop(0)
        if code != 200:
            raise urllib.error.HTTPError(request.full_url, code, "failure", email.message.Message(), io.BytesIO(b"{}"))
        return io.BytesIO(b"{}")


class FakeGitHub:
    """An In-Memory Release Provider With GitHub's Draft, Tag And Asset Semantics And Injectable Faults."""

    def __init__(self, *, previous: bool, faults: set[str] | None = None, immutable: bool = False):
        self.faults = set(faults or ())
        self.immutable = immutable
        self.tag = OLD if previous else None
        self.dev = NEW
        self.workflows = {OLD: "previous-workflows", NEW: "build-workflows"}
        self.releases: dict[int, dict] = {}
        self.assets: dict[int, list[dict]] = {}
        self.next_id = 10
        if previous:
            self.releases[1] = {
                "id": 1,
                "name": nightly.TITLE,
                "tag_name": nightly.TAG,
                "target_commitish": OLD,
                "draft": False,
                "prerelease": True,
                "body": "",
            }
            self.assets[1] = [{"id": 1, "name": "old.zip", "size": 3, "state": "uploaded"}]

    def patched(self) -> contextlib.ExitStack:
        stack = contextlib.ExitStack()
        stack.enter_context(patch.object(registry, "document", side_effect=self.document))
        stack.enter_context(patch.object(registry, "pages", side_effect=self.pages))
        stack.enter_context(patch.object(registry, "request", side_effect=self.request))
        return stack

    def published(self) -> dict:
        (release,) = [item for item in self.releases.values() if item["tag_name"] == nightly.TAG and item["draft"] is False]
        return release

    def _fault(self, name: str, applies: bool = True, *, once: bool = True) -> None:
        if applies and name in self.faults:
            if once:
                self.faults.discard(name)
            raise policy.ToolError(f"injected {name}")

    def document(self, settings, endpoint, method="GET", body=None, **kwargs):
        body = copy.deepcopy(body or {})
        if endpoint == f"releases/tags/{nightly.TAG}":
            matches = [item for item in self.releases.values() if item["tag_name"] == nightly.TAG and item["draft"] is False]
            self._fault("lookup", any(item["id"] >= 10 for item in matches))
            return copy.deepcopy(matches[0]) if matches else None
        if endpoint == "releases" and method == "POST":
            self._fault("create")
            identity, self.next_id = self.next_id, self.next_id + 1
            self.releases[identity] = {"id": identity, **body}
            self.assets[identity] = []
            return copy.deepcopy(self.releases[identity])
        if endpoint.startswith("releases/") and method == "PATCH":
            release = self.releases[int(endpoint.split("/")[1])]
            if release.get("immutable"):
                raise policy.ToolError("immutable release")
            if body.get("draft") is True:
                self._fault("draft-previous", release["id"] < 10)
                # GitHub Lists A Release Patched Back To Draft Under An Untagged Placeholder.
                release.update(body, tag_name=f"untagged-{release['id']}")
            else:
                self._fault("publish", release["id"] >= 10)
                others = (item for item in self.releases.values() if item["id"] != release["id"])
                if any(item["tag_name"] == body.get("tag_name") and not item["draft"] for item in others):
                    raise policy.ToolError("tag_name already_exists")
                release.update(body)
                if self.immutable:
                    release["immutable"] = True
            return copy.deepcopy(release)
        if endpoint == f"git/ref/tags/{nightly.TAG}":
            return {"object": {"sha": self.tag}} if self.tag else None
        if endpoint == "git/ref/heads/dev":
            return {"object": {"sha": self.dev}}
        if endpoint.startswith("contents/.github?ref="):
            revision = endpoint.split("=", 1)[1]
            return [
                {"name": "actions", "type": "dir", "sha": "actions"},
                {"name": "workflows", "type": "dir", "sha": self.workflows[revision]},
            ]
        if endpoint == "git/refs" and method == "POST":
            self._fault("tag-create", body["sha"] == NEW)
            if self.tag is not None:
                raise policy.ToolError("Reference already exists")
            self.tag = body["sha"]
            return {}
        raise AssertionError((endpoint, method))

    def pages(self, settings, endpoint, **kwargs):
        if endpoint == "releases":
            return copy.deepcopy(list(self.releases.values()))
        assets = copy.deepcopy(self.assets[int(endpoint.split("/")[1])])
        for fault, change in (("size", {"size": 0}), ("pending", {"state": "new"}), ("digest", {"digest": "sha256:" + "0" * 64})):
            if fault in self.faults and assets:
                assets[0].update(change)
        return assets

    def request(self, settings, endpoint, method="GET", data=None, **kwargs):
        if endpoint == f"git/refs/tags/{nightly.TAG}" and method == "DELETE":
            self.tag = None
            return
        if endpoint.startswith("releases/assets/") and method == "DELETE":
            identity = int(endpoint.rsplit("/", 1)[1])
            for assets in self.assets.values():
                assets[:] = [asset for asset in assets if asset["id"] != identity]
            return
        if method == "DELETE":
            identity = int(endpoint.split("/")[1])
            del self.releases[identity]
            del self.assets[identity]
            return
        release, name = int(endpoint.split("/")[1]), urllib.parse.unquote(endpoint.split("name=")[1])
        # A Persistent Upload Fault Outlasts Every Retry.
        self._fault(f"upload:{name}", once=False)
        assert isinstance(data, bytes)
        self.assets[release].append(
            {
                "id": self.next_id,
                "name": name,
                "size": len(data),
                "state": "uploaded",
                "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
            }
        )
        self.next_id += 1
        # The Upload Lands But The Response Is Lost, Leaving A Same-Name Asset For The Retry To Replace.
        self._fault(f"partial:{name}")
        return


# === Public Functions === #

# === Private Functions === #


def _staged_files(directory: Path) -> tuple[Path, list[dict]]:
    files = []
    for name in ("linux.zip", "windows.zip", "SHA256SUMS"):
        data = name.encode()
        (directory / name).write_bytes(data)
        files.append({"name": name, "path": name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    return directory, files


# === Entry Point === #
