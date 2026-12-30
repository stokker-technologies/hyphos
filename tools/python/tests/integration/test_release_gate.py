# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Exact Commit Validation Before Stable Tagging."""

# === Imports === #

# Standard Library Imports
import contextlib
import copy
import json
import os
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest.mock import patch

# Third Party Imports

# Local Imports
from hyphos_tools.ci import green
from hyphos_tools.ci import review as evidence
from hyphos_tools import policy
from hyphos_tools.build import paths
from hyphos_tools.release import registry, version
from hyphos_tools.release import run as release_run

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]

# === Types === #

# === Classes === #


class ReleaseGateTests(unittest.TestCase):
    def test_native_target(self) -> None:
        targets = ["linux-x86_64", "windows-x86_64", "macos-aarch64"]
        for system, machine, expected in (
            ("Linux", "x86_64", targets[0]),
            ("Windows", "AMD64", targets[1]),
            ("Darwin", "arm64", targets[2]),
        ):
            with self.subTest(system=system):
                self.enterContext(patch.object(paths.platform, "system", return_value=system))
                self.enterContext(patch.object(paths.platform, "machine", return_value=machine))
                self.assertEqual(release_run.native_target({"targets": targets}), expected)
                with self.assertRaises(policy.ToolError):
                    release_run.native_target({"targets": []})
        self.enterContext(patch.object(paths.platform, "system", return_value="unknown"))
        with self.assertRaises(ValueError):
            release_run.native_target({"targets": targets})

    def test_version_sync_pins_workspace_crates(self) -> None:
        # The committed manifest itself must carry current exact pins.
        version.run(ROOT, "check")
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        (root / "tools").mkdir()
        (root / "tools/project.toml").write_text('[version]\nfiles = ["Cargo.toml"]\nvalue = "1.2.3"\n', encoding="utf-8")
        manifest = root / "Cargo.toml"
        manifest.write_text((ROOT / "Cargo.toml").read_text(encoding="utf-8"), encoding="utf-8")
        with self.assertRaises(policy.ToolError):
            version.run(root, "check")
        version.run(root, "sync")
        version.run(root, "check")
        dependencies = tomllib.loads(manifest.read_text(encoding="utf-8"))["workspace"]["dependencies"]
        pins = {name: item["version"] for name, item in dependencies.items() if "path" in item}
        self.assertIn("hyphos-core", pins)
        self.assertEqual(set(pins.values()), {"=1.2.3"})
        manifest.write_text(manifest.read_text(encoding="utf-8").replace('"=1.2.3"', '"1.2.3"', 1), encoding="utf-8")
        with self.assertRaises(policy.ToolError):
            version.run(root, "check")

    def test_wheel_profile(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        for profile in ("dev", "release"):
            wheel = root / f"target/package/{profile}/native/python/example.whl"
            wheel.parent.mkdir(parents=True)
            wheel.write_bytes(profile.encode())
        self.enterContext(patch.dict(os.environ, {"PROFILE": "dev"}, clear=True))
        execute = self.enterContext(patch.object(registry.policy, "execute"))
        registry.python(root, dry_run=True)
        self.assertEqual(Path(execute.call_args.args[1][-1]), Path("target/package/dev/native/python/example.whl"))
        self.enterContext(patch.dict(os.environ, {"RELEASE_PROFILE": "release"}))
        registry.python(root, dry_run=True)
        self.assertEqual(Path(execute.call_args.args[1][-1]), Path("target/package/release/native/python/example.whl"))

    def test_rehearsal_dry_runs_every_registry_on_its_channel(self) -> None:
        settings = {"targets": ["linux-x86_64"]}
        self.enterContext(patch.object(release_run, "continuous_integration", return_value=True))
        self.enterContext(patch.object(release_run, "_refuse_overrides"))
        stage = self.enterContext(patch.object(release_run, "stage_packages"))
        pins = self.enterContext(patch.object(registry.pins, "check", return_value=False))
        python = self.enterContext(patch.object(registry, "python"))
        audit = self.enterContext(patch.object(release_run.supply, "check"))
        sign = self.enterContext(patch.object(release_run.signing, "rehearse"))
        self.enterContext(patch.object(release_run, "release_text", return_value="text"))
        for channel in ("stable", "nightly"):
            with self.subTest(channel=channel):
                release_run.rehearse(ROOT, settings, channel=channel)
                stage.assert_called_with(
                    ROOT, settings, profile="release", targets=["linux-x86_64"], channel=channel, complete=channel == "stable"
                )
                self.assertEqual(pins.call_args.kwargs["warn"], channel == "nightly")
                python.assert_called_with(ROOT, dry_run=True)
                sign.assert_called_with(ROOT, settings)
        # Only The Release Review Stops On A Known Vulnerability; A Nightly Has Its Own Audit Job.
        audit.assert_called_once_with(ROOT)

    def test_screenshot_check_compares_the_set_with_its_manifest(self) -> None:
        screenshots = release_run.screenshots
        screenshots.check(ROOT)
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        folder = root / screenshots.OUTPUT
        shutil.copytree(ROOT / screenshots.OUTPUT, folder)
        screenshots.check(root)
        next(folder.glob("*.png")).unlink()
        with self.assertRaises(policy.ToolError):
            screenshots.check(root)

    def test_exact_gate(self) -> None:
        guard = vars(green)
        sha = "a" * 40
        run = {"id": 8, "head_sha": sha, "head_branch": "dev", "event": "push", "status": "in_progress", "check_suite_id": 9}
        gate = {
            "id": 10,
            "name": "Check / CI / Required",
            "app": {"slug": "github-actions", "id": 1},
            "check_suite": {"id": 9},
            "status": "completed",
            "conclusion": "success",
        }
        checks = [gate]
        rules = []

        def pages(endpoint: str, key: str | None = None) -> list[dict]:
            if endpoint.startswith("actions/"):
                return [run]
            if "/check-runs?" in endpoint:
                return checks
            if endpoint == "rules/branches/main":
                return rules
            if endpoint.endswith("/statuses"):
                return []
            raise AssertionError(endpoint)

        self.assertTrue(guard["green"](sha, pages))
        run["head_sha"] = "b" * 40
        self.assertFalse(guard["green"](sha, pages))
        run["head_sha"] = sha
        gate["check_suite"]["id"] = 11
        self.assertFalse(guard["green"](sha, pages))
        gate["check_suite"]["id"] = 9
        rules.append({"type": "required_status_checks", "parameters": {"required_status_checks": [{"context": "Native / Windows"}]}})
        self.assertFalse(guard["green"](sha, pages))
        native = copy.deepcopy(gate)
        native.update(id=12, name="Native / Windows", conclusion="failure")
        checks.append(native)
        with self.assertRaises(ValueError):
            guard["green"](sha, pages)
        native["conclusion"] = "success"
        self.assertTrue(guard["green"](sha, pages))


class ReleaseTagTests(unittest.TestCase):
    def setUp(self) -> None:
        self.directory = ROOT
        self.sha = "a" * 40
        self.events = []
        self.enterContext(patch.dict(os.environ, {"RELEASE_TOKEN": "token", "CARGO_REGISTRY_TOKEN": "registry-token"}, clear=True))
        self.enterContext(patch.object(release_run, "_revision", return_value=self.sha))
        self.enterContext(patch.object(release_run, "_tag_event"))
        self.enterContext(patch.object(release_run.pins, "check"))
        self.enterContext(patch.object(registry, "release_review", return_value={"head": self.sha}))
        self.enterContext(patch.object(release_run, "release_tag", return_value="v0.1.5"))
        self.enterContext(patch.object(registry, "validated"))
        self.enterContext(patch.object(release_run, "_push_remote", return_value="origin"))
        self.enterContext(patch.object(release_run, "_run", side_effect=lambda directory, command, token: self.events.append(command)))
        self.ancestry = self.enterContext(patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)))
        self.remote_tag = self.enterContext(patch.object(registry, "remote_tag", side_effect=[None, self.sha]))
        self.create_tag = self.enterContext(patch.object(registry, "create_tag", side_effect=lambda *args: self.events.append("tag")))
        self.publish = self.enterContext(
            patch.object(registry, "publish_crates", side_effect=lambda directory: self.events.append("crates"))
        )
        self.delete_branch = self.enterContext(patch.object(registry, "delete_branch", return_value=False))

    def test_tag_publication(self) -> None:
        release_run.tag(self.directory, {})
        self.assertEqual(
            self.events,
            [
                ["git", "fetch", "--quiet", "origin", "refs/heads/main"],
                "tag",
                "crates",
                ["git", "push", "origin", f"{self.sha}:refs/heads/main"],
            ],
        )
        self.create_tag.assert_called_once_with({}, "v0.1.5", self.sha)
        self.publish.assert_called_once_with(self.directory)
        self.delete_branch.assert_called_once_with({}, "release/v0.1.5")

    def test_resume_publication(self) -> None:
        self.remote_tag.side_effect = [self.sha, self.sha]
        release_run.tag(self.directory, {})
        self.create_tag.assert_not_called()
        self.publish.assert_called_once_with(self.directory)
        self.assertEqual(self.events[-2:], ["crates", ["git", "push", "origin", f"{self.sha}:refs/heads/main"]])

    def test_publication_failure(self) -> None:
        failure = policy.ToolError("cargo publish failed")
        self.publish.side_effect = failure
        with self.assertRaises(policy.ToolError) as raised:
            release_run.tag(self.directory, {})
        self.assertIs(raised.exception, failure)
        self.publish.assert_called_once_with(self.directory)
        self.assertEqual(self.events, [["git", "fetch", "--quiet", "origin", "refs/heads/main"], "tag"])
        self.delete_branch.assert_not_called()

    def test_main_divergence(self) -> None:
        self.ancestry.return_value = subprocess.CompletedProcess([], 1)
        with self.assertRaises(policy.ToolError):
            release_run.tag(self.directory, {})
        self.create_tag.assert_not_called()
        self.publish.assert_not_called()
        self.delete_branch.assert_not_called()


class ReleaseModeTests(unittest.TestCase):
    """Release / Mode Tags A Merged Release Review, Refreshes The Standing One, Or Skips."""

    def setUp(self) -> None:
        self.sha = "b" * 40
        self.target = "c" * 40
        self.head = "d" * 40
        self.tagged = False
        self.ancestor = True
        self.reviews: list[dict] = []
        self.runs: list[dict] = []
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (root / "tools").mkdir()
        self.project = '[version]\nvalue = "0.1.7"\n'
        (root / "tools/project.toml").write_text(self.project, encoding="utf-8")
        self.enterContext(contextlib.chdir(root))
        self.event = root / "event.json"
        self.enterContext(patch.object(evidence, "command", side_effect=self.command))
        self.enterContext(patch.object(evidence, "pages", side_effect=self.pages))

    def command(self, *args: str) -> str:
        if args[:2] == ("git", "rev-parse"):
            return self.sha
        if args[:2] == ("git", "ls-remote"):
            return f"{self.target}\trefs/tags/v0.1.7" if self.tagged else ""
        if args[:2] == ("git", "merge-base"):
            if not self.ancestor:
                raise subprocess.CalledProcessError(1, args)
            return ""
        if args[:2] == ("git", "show"):
            return self.project
        raise AssertionError(args)

    def pages(self, endpoint: str, key: str | None = None) -> list:
        return self.reviews if endpoint.startswith("pulls?") else self.runs

    def mode(self, event: str, completion: dict | None = None) -> dict[str, str]:
        self.event.write_text(json.dumps({"workflow_run": completion or {}}), encoding="utf-8")
        environment = {
            "GITHUB_SHA": self.sha,
            "GITHUB_EVENT_NAME": event,
            "GITHUB_EVENT_PATH": str(self.event),
            "GITHUB_REPOSITORY": "stokker-technologies/hyphos",
        }
        with patch.dict(os.environ, environment, clear=True):
            return evidence.release_mode()

    def merged(self) -> None:
        repository = {"full_name": "stokker-technologies/hyphos", "id": 7}
        self.reviews = [
            {
                "number": 80,
                "merged_at": "2026-12-11T18:00:00Z",
                "merge_commit_sha": self.target,
                "base": {"ref": "dev", "repo": repository},
                "head": {"ref": "release/v0.1.7", "sha": self.head, "repo": repository},
            }
        ]

    def validation(self, **changes: object) -> dict:
        run = {
            "id": 5,
            "event": "pull_request",
            "head_sha": self.head,
            "display_title": "CI / Validation",
            "status": "completed",
            "conclusion": "success",
            "pull_requests": [{"number": 80}],
        }
        run.update(changes)
        return run

    def green_dev(self) -> dict:
        return {"event": "push", "head_sha": self.sha, "display_title": "CI / Validation", "conclusion": "success"}

    def test_green_dev_validation_refreshes_the_standing_review(self) -> None:
        self.assertEqual(self.mode("workflow_run", self.green_dev()), {"mode": "prepare", "sha": ""})
        self.assertEqual(self.mode("workflow_dispatch"), {"mode": "prepare", "sha": ""})
        for completion in ({**self.green_dev(), "conclusion": "failure"}, {**self.green_dev(), "event": "pull_request"}):
            with self.subTest(completion=completion):
                self.assertEqual(self.mode("workflow_run", completion), {"mode": "skip", "sha": ""})

    def test_merged_review_validated_before_the_merge_is_tagged(self) -> None:
        self.merged()
        self.runs = [self.validation(id=4, display_title="CI / Closed Review"), self.validation()]
        self.assertEqual(self.mode("workflow_run", self.green_dev()), {"mode": "tag", "sha": self.target})
        self.assertEqual(self.mode("workflow_run", self.validation()), {"mode": "tag", "sha": self.target})

    def test_closed_review_completion_never_tags(self) -> None:
        self.merged()
        self.assertEqual(self.mode("workflow_run", self.validation(display_title="CI / Closed Review")), {"mode": "skip", "sha": ""})

    def test_running_review_validation_waits(self) -> None:
        self.merged()
        self.runs = [self.validation(status="in_progress", conclusion=None)]
        self.assertEqual(self.mode("workflow_run", self.green_dev()), {"mode": "skip", "sha": ""})

    def test_tagged_or_unrelated_versions_prepare_again(self) -> None:
        self.merged()
        self.runs = [self.validation()]
        self.tagged = True
        self.assertEqual(self.mode("workflow_run", self.green_dev()), {"mode": "prepare", "sha": ""})
        self.tagged = False
        self.ancestor = False
        self.assertEqual(self.mode("workflow_run", self.green_dev()), {"mode": "prepare", "sha": ""})


class ReleaseReviewTests(unittest.TestCase):
    """Prepare Opens Or Refreshes One Standing Release Review And Never Merges It."""

    def setUp(self) -> None:
        self.settings = {"repository": "stokker-technologies/hyphos"}
        self.enterContext(patch.dict(os.environ, {"RELEASE_TOKEN": "token", "CI": "true"}, clear=True))
        self.enterContext(patch.object(release_run, "release_tag", return_value="v0.1.7"))
        self.enterContext(patch.object(release_run.version, "run"))
        self.enterContext(patch.object(release_run.policy, "execute"))
        self.enterContext(patch.object(release_run, "notes", return_value="notes\n"))
        self.commit = self.enterContext(patch.object(release_run, "_commit_review"))
        self.close = self.enterContext(patch.object(registry, "close_review"))
        self.delete = self.enterContext(patch.object(registry, "delete_branch"))
        self.update_review = registry.update_review
        self.update = self.enterContext(patch.object(registry, "update_review"))
        self.create = self.enterContext(patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0)))
        self.directory = Path(self.enterContext(tempfile.TemporaryDirectory()))

    def review(self, number: int, version: str) -> dict:
        return {"number": number, "head": {"ref": f"release/{version}"}}

    def test_refreshes_the_standing_review_in_place(self) -> None:
        current = self.review(81, "v0.1.7")
        with patch.object(registry, "open_releases", return_value=[current]):
            release_run.review(self.directory, self.settings)
        self.commit.assert_called_once_with(self.directory, self.settings, "release/v0.1.7", "chore(release): prepare v0.1.7")
        self.update.assert_called_once_with(self.settings, current, "chore(release): prepare v0.1.7", "notes\n")
        self.create.assert_not_called()
        self.close.assert_not_called()

    def test_refreshing_reopens_the_review_github_closed_when_the_branch_restarted(self) -> None:
        with patch.object(registry, "document") as document:
            self.update_review(self.settings, self.review(81, "v0.1.7"), "title", "body")
        document.assert_called_once_with(self.settings, "pulls/81", "PATCH", {"title": "title", "body": "body", "state": "open"})

    def test_newer_version_supersedes_an_older_review(self) -> None:
        older = self.review(80, "v0.1.6")
        with patch.object(registry, "open_releases", return_value=[older]):
            release_run.review(self.directory, self.settings)
        self.close.assert_called_once_with(self.settings, older)
        self.delete.assert_called_once_with(self.settings, "release/v0.1.6")
        self.update.assert_not_called()
        command = self.create.call_args.args[0]
        self.assertEqual(command[:3], ["gh", "pr", "create"])

    def test_screenshots_open_one_review_and_refresh_it(self) -> None:
        self.enterContext(patch.object(registry, "require_tag"))
        self.enterContext(patch.object(release_run.screenshots, "check"))
        title = "chore(release): show v0.1.7 in the screenshots"
        with patch.object(registry, "pages", return_value=[]):
            release_run.show(self.directory, self.settings)
        self.commit.assert_called_once_with(self.directory, self.settings, release_run.SCREENSHOTS_BRANCH, title)
        command = self.create.call_args.args[0]
        self.assertEqual(command[command.index("--title") + 1], title)
        self.create.reset_mock()
        repository = self.settings["repository"]
        current = {"number": 82, "head": {"ref": release_run.SCREENSHOTS_BRANCH, "repo": {"full_name": repository}}}
        with patch.object(registry, "pages", return_value=[self.review(81, "v0.1.8"), current]):
            release_run.show(self.directory, self.settings)
        self.create.assert_not_called()
        self.assertEqual(self.update.call_args.args[1:3], (current, title))

    def test_nothing_to_release_leaves_the_review_when_refreshing(self) -> None:
        nothing = release_run.NothingToRelease("v0.1.6 is released and no Conventional Commit since warrants a new version")
        with patch.object(release_run, "run", side_effect=nothing) as operation, patch.object(policy, "root", return_value=self.directory):
            self.assertEqual(release_run.main(["prepare", "--review"]), 0)
            operation.assert_called_once()
            operation.side_effect = nothing
            self.assertEqual(release_run.main(["prepare"]), release_run.NOTHING_TO_RELEASE)


class TagEventTests(unittest.TestCase):
    """Release / Tag Runs Only From A dev Validation Completion Or Dispatch In release.yml."""

    def setUp(self) -> None:
        self.settings = {"repository": "stokker-technologies/hyphos"}
        self.sha = "e" * 40
        self.execute = self.enterContext(patch.object(release_run.policy, "execute"))

    def check(self, **environment: str) -> None:
        values = {
            "GITHUB_EVENT_NAME": "workflow_run",
            "GITHUB_REF": "refs/heads/dev",
            "GITHUB_SHA": self.sha,
            "GITHUB_WORKFLOW_REF": "stokker-technologies/hyphos/.github/workflows/release.yml@refs/heads/dev",
            "RELEASE_TARGET_SHA": self.sha,
            **environment,
        }
        with patch.dict(os.environ, values, clear=True):
            release_run._tag_event(ROOT, self.settings, self.sha)

    def test_accepts_completion_and_dispatch(self) -> None:
        self.check()
        self.check(GITHUB_EVENT_NAME="workflow_dispatch")
        self.execute.assert_not_called()

    def test_later_dev_revision_requires_ancestry(self) -> None:
        later = "f" * 40
        self.check(GITHUB_SHA=later)
        self.execute.assert_called_once_with(ROOT, ["git", "merge-base", "--is-ancestor", self.sha, later])

    def test_refuses_other_events_and_targets(self) -> None:
        for environment in (
            {"GITHUB_EVENT_NAME": "push"},
            {"GITHUB_REF": "refs/heads/main"},
            {"GITHUB_WORKFLOW_REF": "stokker-technologies/hyphos/.github/workflows/ci.yml@refs/heads/dev"},
            {"RELEASE_TARGET_SHA": "0" * 40},
        ):
            with self.subTest(environment=environment), self.assertRaises(policy.ToolError):
                self.check(**environment)


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
