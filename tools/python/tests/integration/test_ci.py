# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Impact Selection, Required Results And Exact Release Evidence."""

# === Imports === #

# Standard Library Imports
import argparse
import copy
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

# Third Party Imports

# Local Imports
from hyphos_tools.ci import impact, required, tasks
from hyphos_tools.ci import nightly
from hyphos_tools.package import product

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]

# === Types === #

# === Classes === #


class ImpactTests(unittest.TestCase):
    def test_dev_pushes_build_every_cache_reviews_restore(self):
        action = vars(impact)
        selected = {"check", "build_product", "build_tests", "test_library", "test_tooling", "package"}
        self.assertEqual(action["scope"](selected, "build"), {"check", "build_product", "build_tests"})
        self.assertEqual(action["scope"](selected), selected)

    def test_release_reviews_rehearse_and_closed_or_draft_reviews_run_nothing(self):
        action = vars(impact)
        graph = set(impact.PLAN["dependencies"])
        self.assertEqual(action["scope"]({"check"}, "release", graph), graph)
        self.assertIn("rehearsal", action["scope"]({"check"}, "release", graph))
        self.assertNotIn("rehearsal", action["scope"](set(graph)))
        self.assertNotIn("rehearsal", action["scope"](set(graph), "build"))
        for value in ("draft", "closed"):
            with self.subTest(value=value):
                self.assertEqual(action["scope"](set(graph), value), set())

    def test_event_scope_reads_the_review(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "event.json"
            cases = [
                ({"action": "closed", "pull_request": {"head": {"ref": "release/v0.1.7"}}}, "closed"),
                ({"action": "opened", "pull_request": {"draft": True, "head": {"ref": "feature"}}}, "draft"),
                ({"action": "synchronize", "pull_request": {"head": {"ref": "release/v0.1.7"}}}, "release"),
                ({"action": "synchronize", "pull_request": {"head": {"ref": "feature"}}}, ""),
            ]
            for event, expected in cases:
                path.write_text(json.dumps(event), encoding="utf-8")
                environment = {"GITHUB_EVENT_NAME": "pull_request", "GITHUB_EVENT_PATH": str(path)}
                with self.subTest(expected=expected), patch.dict(os.environ, environment, clear=True):
                    self.assertEqual(impact.event_scope(), expected)
            with patch.dict(os.environ, {"GITHUB_EVENT_NAME": "push", "IMPACT_SCOPE": "build"}, clear=True):
                self.assertEqual(impact.event_scope(), "build")

    def test_selected_jobs_cannot_silently_skip(self):
        action = vars(required)
        results = {
            "impact": {"result": "success", "outputs": {"jobs": json.dumps(["check", "build_product"])}},
            "check": {"result": "success"},
            "build_product": {"result": "success"},
            "test_library": {"result": "skipped"},
        }
        action["validate"](results)
        for result in ("skipped", "failure", "cancelled"):
            changed = copy.deepcopy(results)
            changed["build_product"]["result"] = result
            with self.subTest(result=result), self.assertRaises(ValueError):
                action["validate"](changed)
        del results["build_product"]
        with self.assertRaises(ValueError):
            action["validate"](results)


class TaskSelectionTests(unittest.TestCase):
    def select(self, *arguments: str) -> list[list[str]]:
        parser = argparse.Namespace(
            language=None,
            layer=None,
            profile="dev",
            artifact="product",
            check=False,
            coverage=False,
            extended=False,
            compatibility=False,
            hardware_unknown=False,
        )
        options = vars(parser)
        operation, *rest = arguments
        for argument in rest:
            key, _, value = argument.removeprefix("--").partition("=")
            options[key.replace("-", "_")] = value or True
        return tasks.plan(operation, argparse.Namespace(**options))

    def test_every_language_and_layer_by_default(self):
        self.assertEqual(
            self.select("test"),
            [
                ["test:python:acceptance", "--profile", "dev"],
                ["test:python:integration", "--profile", "dev"],
                ["test:rust:acceptance", "--profile", "dev"],
                ["test:rust:integration", "--profile", "dev"],
                ["test:rust:unit", "--profile", "dev"],
            ],
        )

    def test_layer_skips_languages_without_it(self):
        self.assertEqual(self.select("test", "--layer=unit"), [["test:rust:unit", "--profile", "dev"]])
        with self.assertRaises(ValueError):
            self.select("test", "--language=python", "--layer=unit")

    def test_selections_reach_hidden_steps(self):
        self.assertEqual(
            self.select("format", "--check"), [["format:toml", "--check"], ["format:rust", "--check"], ["format:python", "--check"]]
        )
        self.assertEqual(self.select("build", "--profile=release", "--artifact=tests"), [["build:rust:tests", "--profile", "release"]])
        self.assertEqual(self.select("check", "--language=repository"), [["check:repository"]])


class WheelInventoryTests(unittest.TestCase):
    def test_complete_shared_version_and_portable_tags(self):
        names = [
            "hyphos-0.1.5-cp310-abi3-manylinux_2_39_x86_64.whl",
            "hyphos-0.1.5-cp310-abi3-win_amd64.whl",
        ]
        targets = ["linux-x86_64", "windows-x86_64"]
        self.assertEqual(product.wheel_inventory(["SHA256SUMS", *names], targets), dict(zip(targets, names, strict=True)))
        for invalid in (
            names[:-1],
            [*names, names[0]],
            [names[0], names[1].replace("0.1.5", "0.1.4")],
            [names[0].replace("manylinux_2_39", "linux"), names[1]],
            [names[0], names[1].replace("cp310-abi3", "cp315-cp315")],
        ):
            with self.subTest(names=invalid), self.assertRaises(ValueError):
                product.wheel_inventory(invalid, targets)


class ReleaseEvidenceTests(unittest.TestCase):
    def test_report_updates_only_the_publishing_run(self):
        sha = "a" * 40
        release = {"id": 4, "body": "| CI Run | [42](https://github.com/owner/repo/actions/runs/42) |\n"}
        environment = {"GITHUB_SHA": sha, "GITHUB_RUN_ID": "42", "GITHUB_REPOSITORY": "owner/repo"}
        self.enterContext(patch.dict(os.environ, environment))
        self.enterContext(patch.object(nightly.policy, "policy", return_value={}))
        self.enterContext(patch.object(nightly.registry, "remote_tag", return_value=sha))
        document = self.enterContext(patch.object(nightly.registry, "document", return_value=release))
        nightly.report(ROOT, {"test": {"result": "failure"}, "coverage": {"result": "success"}})
        self.assertEqual(document.call_count, 2)
        self.assertEqual(document.call_args.args[1:3], ("releases/4", "PATCH"))
        document.reset_mock()
        release["body"] = "| CI Run | [43](https://github.com/owner/repo/actions/runs/43) |\n"
        nightly.report(ROOT, {"test": {"result": "success"}})
        document.assert_called_once()


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
