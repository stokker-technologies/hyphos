# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Native Installation Roots, Scratch Isolation And Artifact Transport."""

# === Imports === #

# Standard Library Imports
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

# Third Party Imports

# Local Imports
from hyphos_tools.ci import artifacts

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]

# === Types === #

# === Classes === #


class SetupTests(unittest.TestCase):
    def test_installation_roots(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        with tempfile.TemporaryDirectory() as temporary:
            base = Path(temporary)
            workspace, home, scratch = base / "checkout", base / "home", base / "scratch"
            with patch.object(native["tempfile"], "gettempdir", return_value=str(scratch)):
                windows = native["roots"]({}, workspace, home, "windows")
                unix = native["roots"]({}, workspace, home, "unix")
                configured = native["roots"]({"MISE_DATA_DIR": str(scratch / "custom")}, workspace, home, "windows")
                self.assertEqual(Path(windows["MISE_DATA_DIR"]), scratch / "mise")
                self.assertEqual(Path(unix["MISE_DATA_DIR"]), home / ".local/share/mise")
                self.assertEqual(Path(configured["MISE_DATA_DIR"]), scratch / "custom")
                self.assertEqual(windows["WORKSPACE_ROOT_ID"], unix["WORKSPACE_ROOT_ID"])
                self.assertNotEqual(windows["MISE_ROOT_ID"], unix["MISE_ROOT_ID"])
            with patch.object(native["tempfile"], "gettempdir", return_value=str(workspace / "scratch")):
                with self.assertRaises(RuntimeError):
                    native["temporary_root"](workspace)

    def test_cache_plan_falls_back_by_prefix_and_skips_unused_tools(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        caches = {
            "mise": {"key": "hyphos-v1-mise-Linux-X64-<RUNNER_IMAGE_ID>-<MISE_TOOLS_ID>-<MISE_ROOT_ID>-abc", "path": "<MISE_DATA_DIR>"},
            "cargo_downloads": {"key": "hyphos-v1-cargo-Linux-X64-abc", "path": ".cache/cargo/registry/"},
            "sccache": {"key": "hyphos-v1-sccache-Linux-X64-dev-abc", "path": ".cache/sccache/"},
        }
        product = native["cache_plan"](caches, {"MISE_ENABLE_TOOLS": "python,rust,sccache,uv"})
        self.assertEqual(product["mise"]["restore-keys"], "hyphos-v1-mise-Linux-X64-<RUNNER_IMAGE_ID>-<MISE_TOOLS_ID>-<MISE_ROOT_ID>-")
        self.assertEqual(product["cargo_downloads"]["restore-keys"], "hyphos-v1-cargo-Linux-X64-")
        self.assertEqual(product["sccache"]["restore-keys"], "hyphos-v1-sccache-Linux-X64-dev-")
        tests = native["cache_plan"](caches, {"MISE_ENABLE_TOOLS": "python,rust,sccache,uv", "COMPILER_CACHE_KIND": "tests"})
        self.assertEqual(tests["sccache"]["key"], "hyphos-v1-sccache-Linux-X64-tests-dev-abc")
        self.assertEqual(
            tests["sccache"]["restore-keys"].splitlines(),
            ["hyphos-v1-sccache-Linux-X64-tests-dev-", "hyphos-v1-sccache-Linux-X64-dev-abc", "hyphos-v1-sccache-Linux-X64-dev-"],
        )
        self.assertEqual(set(native["cache_plan"](caches, {"MISE_ENABLE_TOOLS": "python,rust,uv"})), {"mise", "cargo_downloads"})
        self.assertEqual(set(native["cache_plan"](caches, {"MISE_ENABLE_TOOLS": "python,uv"})), {"mise"})
        identifiers = {
            native["roots"]({"MISE_ENABLE_TOOLS": tools}, Path("w"), Path("h"), "unix")["MISE_TOOLS_ID"]
            for tools in ("uv,python", "python,uv", "python,rust")
        }
        self.assertEqual(len(identifiers), 2)

    def test_artifacts_round_trip_declared_outputs_only(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, destination = root / "source", root / "destination"
            (source / "target/build/dev/any/tests").mkdir(parents=True)
            (source / "target/build/dev/any/tests/story.bin").write_bytes(b"story")
            (source / "target/build/dev/any/other.bin").write_bytes(b"other")
            archive = source / "target/ci/tests.tar.zst"
            with self.assertRaises(ValueError):
                artifacts.pack(source, archive, ["target/build/{profile}/{target}/missing"], "dev", "any")
            artifacts.pack(source, archive, ["target/build/{profile}/{target}/tests"], "dev", "any")
            moved = destination / "target/ci/tests.tar.zst"
            moved.parent.mkdir(parents=True)
            archive.rename(moved)
            artifacts.extract(destination, moved)
            self.assertEqual((destination / "target/build/dev/any/tests/story.bin").read_bytes(), b"story")
            self.assertFalse((destination / "target/build/dev/any/other.bin").exists())
            self.assertFalse(moved.exists())


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
