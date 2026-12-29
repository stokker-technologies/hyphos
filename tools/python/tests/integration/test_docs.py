# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Prove Documentation Entries, Link Checks and Site Image Assembly."""

# === Imports === #

# Standard Library Imports
import contextlib
import json
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

# Third Party Imports

# Local Imports
from hyphos_tools import policy
from hyphos_tools.docs import image, site

# Type Checking Imports


# === Public Exports === #

# === Constants === #

SETTINGS = {"product": "hyphos", "provider": "github", "repository": "example/hyphos"}

# === Types === #

# === Classes === #


class DocumentationSiteTests(unittest.TestCase):
    def test_archive_is_reproducible_and_has_entry_relative_members(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        try:
            root = Path(scratch.name)
            output = root / "entry/guide"
            output.mkdir(parents=True)
            (output / "index.html").write_bytes(b"<!doctype html>")
            first, second = root / "first.zip", root / "second.zip"
            site.pack(output.parent, first)
            site.pack(output.parent, second)
            self.assertEqual(first.read_bytes(), second.read_bytes())
            archive = zipfile.ZipFile(first)
            try:
                self.assertEqual(archive.namelist(), ["guide/index.html"])
            finally:
                archive.close()
        finally:
            scratch.cleanup()

    def test_assembly_refuses_archive_traversal(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        try:
            root = Path(scratch.name)
            path = self.archive(root, "dev", "1.2.3")
            archive = zipfile.ZipFile(path, "a")
            try:
                archive.writestr("../escape.html", "<!doctype html>")
            finally:
                archive.close()
            with self.checkout(), self.assertRaisesRegex(policy.ToolError, "Unsafe Archive Member"):
                image.assemble(root, path, root / "image")
            self.assertFalse((root / "escape.html").exists())
        finally:
            scratch.cleanup()

    def test_assembly_accepts_only_the_version_of_this_checkout(self) -> None:
        scratch = tempfile.TemporaryDirectory()
        try:
            root = Path(scratch.name)
            output = root / "image"
            with self.checkout():
                stamp = image.assemble(root, self.archive(root, "dev", "1.2.3"), output)
                self.assertEqual(stamp["entry"], "dev")
                self.assertTrue((output / "guide/index.html").is_file())
                image.assemble(root, self.archive(root, "1.2", "1.2.3"), output, release=True)
                cases = (
                    (self.archive(root, "1.2", "1.2.2"), True),
                    (self.archive(root, "dev", "1.2.3"), True),
                    (self.archive(root, "1.2", "1.2.3"), False),
                    (self.archive(root, "dev", "1.2.3", base="/dev/"), False),
                )
                for path, release in cases:
                    with self.subTest(archive=path.name, release=release), self.assertRaises(policy.ToolError):
                        image.assemble(root, path, output, release=release)
            with self.checkout(revision="b" * 40), self.assertRaises(policy.ToolError):
                image.assemble(root, self.archive(root, "dev", "1.2.3"), output)
        finally:
            scratch.cleanup()

    def test_the_image_serves_the_path_the_site_is_built_for(self) -> None:
        root = Path(__file__).resolve().parents[4]
        self.assertIn(f"handle_path {site.BASE}*", (root / "sites/docs/Caddyfile").read_text(encoding="utf-8"))

    def checkout(self, *, revision: str = "a" * 40) -> contextlib.AbstractContextManager:
        """A Checkout of Version 1.2.3 at One Revision."""
        return mock.patch.multiple(
            policy, policy=mock.Mock(return_value={"value": "1.2.3"}), execute=mock.Mock(return_value=f"{revision}\n")
        )

    def archive(self, root: Path, entry: str, version: str, *, base: str = site.BASE) -> Path:
        path = root / f"{entry}-{version}.zip"
        source = zipfile.ZipFile(path, "w")
        try:
            source.writestr(site.STAMP, json.dumps({"entry": entry, "base": base, "version": version, "revision": "a" * 40}))
            source.writestr("index.html", "<!doctype html>")
            source.writestr("guide/index.html", "<!doctype html>")
        finally:
            source.close()
        return path

    def test_favicon_follows_the_browser_theme(self) -> None:
        root = Path(__file__).resolve().parents[4]
        light, dark = ((root / path).read_text(encoding="utf-8") for path in site.ICONS)
        self.assertIn("prefers-color-scheme: dark) { rect { fill: #DDD9C8; } }", site.favicon(light, dark))
        with self.assertRaises(policy.ToolError):
            site.favicon(light, "<svg></svg>")

    def test_release_entry_is_the_release_line(self) -> None:
        with mock.patch.object(site.policy, "policy", return_value={"value": "1.12.3"}):
            self.assertEqual(site.entry(Path.cwd(), release=True), "1.12")
            self.assertEqual(site.entry(Path.cwd(), release=False), "dev")
        with mock.patch.object(site.policy, "policy", return_value={"value": "1.12.3-rc.1"}), self.assertRaises(policy.ToolError):
            site.entry(Path.cwd(), release=True)

    def test_astro_runs_the_site_from_its_nested_project(self) -> None:
        root = Path.cwd()
        with (
            mock.patch.object(site.shutil, "which", return_value="pnpm"),
            mock.patch.object(site.policy, "policy", side_effect=[SETTINGS, {"value": "1.2.3"}]),
            mock.patch.object(site, "_revision", return_value="a" * 40),
            mock.patch.object(site.subprocess, "run", return_value=mock.Mock(returncode=0)) as run,
        ):
            site._astro(root, "dev", "build")
        command = run.call_args.args[0]
        self.assertEqual(command, ["pnpm", "--dir", "sites/docs", "exec", "astro", "build"])
        self.assertEqual(run.call_args.kwargs["cwd"], root)
        self.assertEqual(run.call_args.kwargs["env"]["DOCS_SOURCE"], f"https://github.com/example/hyphos/blob/{'a' * 40}/")

    def test_links_report_missing_pages_and_headings_only(self) -> None:
        directory_directory = tempfile.TemporaryDirectory()
        directory = directory_directory.name
        try:
            output = Path(directory)
            (output / "guide").mkdir()
            (output / "guide/index.html").write_text('<h2 id="setup">Setup</h2>', encoding="utf-8")
            (output / "index.html").write_text(
                '<a href="/dev/guide/#setup"></a><a href="guide/"></a><a href="https://example.test/x"></a>'
                '<a href="/dev/guide/#missing"></a><a href="/dev/absent/"></a><a href="/0.1/guide/"></a>',
                encoding="utf-8",
            )
            broken = site.links(output, "/dev/")
            self.assertEqual(len(broken), 3)
            self.assertTrue(all(item.startswith("index.html: ") for item in broken))
        finally:
            directory_directory.cleanup()


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    unittest.main()
