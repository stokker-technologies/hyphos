# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Release Downloads Follow The Dokime And Harmos Layout."""

# === Imports === #

# Standard Library Imports
import hashlib
import io
import stat
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

# Third Party Imports

# Local Imports
from hyphos_tools import policy
from hyphos_tools.release import compliance, layout

# Type Checking Imports

# === Public Exports === #

# === Constants === #

SETTINGS = {"product": "hyphos", "repository": "stokker-technologies/hyphos"}

# === Types === #

# === Classes === #


class LayoutTests(unittest.TestCase):
    def test_every_shipped_name_is_classified(self) -> None:
        expected = {
            "hyphos-cli-0.1.7-x86_64-unknown-linux-gnu.tar.gz": ("cli", "linux", "x86_64", "tar.gz"),
            "hyphos-cli-0.1.7-x86_64-pc-windows-msvc.zip": ("cli", "windows", "x86_64", "zip"),
            "hyphos-firmware-0.1.7-thumbv6m-none-eabi.zip": ("firmware", "none", "thumbv6m", "zip"),
            "hyphos-compliance-0.1.7.zip": ("compliance", "any", "any", "zip"),
            "hyphos-0.1.7-cp310-abi3-manylinux_2_34_x86_64.whl": ("sdk-python", "linux", "x86_64", "whl"),
            "hyphos-0.1.7-cp310-abi3-win_amd64.whl": ("sdk-python", "windows", "x86_64", "whl"),
        }
        for name, (kind, os_name, arch, format_) in expected.items():
            with self.subTest(name=name):
                self.assertEqual(layout.classify(SETTINGS, name), {"kind": kind, "os": os_name, "arch": arch, "format": format_})
        for name in ("hyphos-0.1.7-x86_64-unknown-linux-gnu", "CHANGELOG.md", "latest.json"):
            with self.subTest(name=name), self.assertRaises(policy.ToolError):
                layout.classify(SETTINGS, name)

    def test_download_manifest_links_and_hashes_every_upload(self) -> None:
        name = "hyphos-cli-0.1.7-x86_64-unknown-linux-gnu.tar.gz"
        digest = hashlib.sha256(b"cli").hexdigest()
        manifest = layout.downloads(
            SETTINGS,
            version="0.1.7",
            channel="nightly",
            tag="nightly",
            published="2026-12-12T00:00:00Z",
            files=[{"name": name, "size": 3, "sha256": digest}],
            sums=f"{digest}  {name}\n",
        )
        self.assertEqual(manifest["tag"], "nightly")
        self.assertEqual(
            manifest["artifacts"][0]["url"],
            f"https://github.com/stokker-technologies/hyphos/releases/download/nightly/{name}",
        )
        self.assertEqual(manifest["artifacts"][0]["sha256"], digest)
        with self.assertRaises(policy.ToolError):
            layout.downloads(SETTINGS, version="0.1.7", channel="stable", tag="v0.1.7", published="", files=[{"name": name}], sums="")

    def test_notices_join_archives_and_keep_the_executable_mode(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        notices = root / "notices"
        notices.mkdir()
        for name in compliance.NOTICES:
            (notices / name).write_bytes(f"{name} text\n".encode())
        tarball = root / "hyphos-cli-0.1.7-x86_64-unknown-linux-gnu.tar.gz"
        with tarfile.open(tarball, "x:gz") as archive:
            info = tarfile.TarInfo("hyphos")
            info.size = 3
            info.mode = 0o755
            archive.addfile(info, io.BytesIO(b"cli"))
        compliance.archive(notices, tarball)
        with tarfile.open(tarball) as archive:
            members = {member.name: member for member in archive.getmembers()}
            self.assertEqual(sorted(members), ["NOTICE", "THIRD-PARTY-NOTICES", "hyphos"])
            self.assertEqual(members["hyphos"].mode, 0o755)
        bundle = root / "hyphos-cli-0.1.7-x86_64-pc-windows-msvc.zip"
        with zipfile.ZipFile(bundle, "x") as archive:
            archive.writestr("hyphos.exe", b"cli")
        compliance.archive(notices, bundle)
        with zipfile.ZipFile(bundle) as archive:
            self.assertEqual(sorted(archive.namelist()), ["NOTICE", "THIRD-PARTY-NOTICES", "hyphos.exe"])
            self.assertEqual(archive.read("NOTICE"), b"NOTICE text\n")
            self.assertTrue(stat.S_ISREG(archive.getinfo("NOTICE").external_attr >> 16))


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
