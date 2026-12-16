# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Native Installation Roots And Scratch Isolation."""

# === Imports === #

# Standard Library Imports
from email.message import Message
import hashlib
import io
import runpy
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest.mock import patch

# Third Party Imports

# Local Imports

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]
URL = "https://example.com/archive.zip"
PAYLOAD = b"archive"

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

    def test_download_retries_transient_failure(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        responses = [urllib.error.HTTPError(URL, 503, "unavailable", Message(), None), io.BytesIO(PAYLOAD)]
        calls, waits = [], []

        def opener(url, timeout):
            calls.append(url)
            response = responses.pop(0)
            if isinstance(response, Exception):
                raise response
            return response

        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "cache/archive.zip"
            native["download"](URL, hashlib.sha256(PAYLOAD).hexdigest(), destination, opener=opener, sleep=waits.append)
            self.assertEqual(destination.read_bytes(), PAYLOAD)
            self.assertEqual(list(destination.parent.iterdir()), [destination])
        self.assertEqual(len(calls), 2)
        self.assertEqual(len(waits), 1)

    def test_download_does_not_retry_client_error(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        calls = []

        def opener(url, timeout):
            calls.append(url)
            raise urllib.error.HTTPError(url, 404, "missing", Message(), None)

        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaises(RuntimeError):
                native["download"](URL, "0" * 64, Path(temporary) / "archive.zip", opener=opener, sleep=self.fail)
        self.assertEqual(len(calls), 1)

    def test_download_does_not_retry_checksum_mismatch(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        calls = []

        def opener(url, timeout):
            calls.append(url)
            return io.BytesIO(PAYLOAD)

        with tempfile.TemporaryDirectory() as temporary:
            destination = Path(temporary) / "archive.zip"
            with self.assertRaises(ValueError):
                native["download"](URL, "0" * 64, destination, opener=opener, sleep=self.fail)
            self.assertFalse(destination.exists())
        self.assertEqual(len(calls), 1)

    def test_download_exhaustion_names_url_and_attempts(self):
        native = runpy.run_path(str(ROOT / "tools/python/src/hyphos_tools/ci/native.py"))
        waits = []

        def opener(url, timeout):
            raise urllib.error.HTTPError(url, 504, "timeout", Message(), None)

        with tempfile.TemporaryDirectory() as temporary:
            with self.assertRaises(RuntimeError) as raised:
                native["download"](URL, "0" * 64, Path(temporary) / "archive.zip", opener=opener, sleep=waits.append)
        attempts = native["DOWNLOAD_ATTEMPTS"]
        self.assertIn(URL, str(raised.exception))
        self.assertIn(f"after {attempts} attempts", str(raised.exception))
        self.assertEqual(len(waits), attempts - 1)


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
