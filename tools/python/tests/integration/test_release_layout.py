# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

"""Prove Release Downloads, Release Text And Compliance Follow The Shared Layout."""

# === Imports === #

# Standard Library Imports
import io
import json
import stat
import tarfile
import tempfile
import unittest
import zipfile
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

# Third Party Imports

# Local Imports
from hyphos_tools import policy
from hyphos_tools.package import product
from hyphos_tools.release import compliance, signing, supply, text
from hyphos_tools.release import run as release_run

# Type Checking Imports

# === Public Exports === #

# === Constants === #

ROOT = Path(__file__).resolve().parents[4]
SETTINGS = {"product": "hyphos", "repository": "stokker-technologies/hyphos"}
REPORT = {
    "vulnerabilities": {
        "list": [{"advisory": {"id": "RUSTSEC-2026-0001", "title": "Example overflow"}, "package": {"name": "example", "version": "1.0.0"}}]
    }
}
END = date(2027, 1, 31)
EXCEPTION = {
    "id": "RUSTSEC-2026-0001",
    "package": "example",
    "version": "1.0.0",
    "reason": "Not reachable.",
    "owner": "margaret",
    "expires": END,
}

# === Types === #

# === Classes === #


class LayoutTests(unittest.TestCase):
    def names(self, version: str = "0.1.7") -> list[str]:
        return [
            f"hyphos-cli-{version}-x86_64-unknown-linux-gnu.tar.gz",
            f"hyphos-cli-{version}-x86_64-pc-windows-msvc.zip",
            f"hyphos-firmware-{version}-thumbv6m-none-eabi.zip",
            f"hyphos-compliance-{version}.zip",
            "SHA256SUMS",
        ]

    def test_downloads_table_has_a_column_per_system_and_spans_the_rest(self) -> None:
        names = self.names()
        table = text.table(SETTINGS, "v0.1.7", "0.1.7", names)
        rows = table.splitlines()
        self.assertEqual(rows[1], "<tr><th></th><th>Windows x64</th><th>Linux x64</th></tr>")
        self.assertEqual(
            [row.split("</th>")[0].split(">")[-1] for row in rows[2:-1]], ["Command Line", "Firmware", "Checksums", "Compliance"]
        )
        self.assertLess(rows[2].index("windows-msvc.zip"), rows[2].index("linux-gnu.tar.gz"))
        for name in names:
            self.assertIn(f'"https://github.com/stokker-technologies/hyphos/releases/download/v0.1.7/{name}"', table)
        self.assertEqual(table.count('colspan="2"'), 3)
        self.assertNotIn(".minisig", table)
        self.assertIn(">SHA256SUMS</a><br><a", text.table(SETTINGS, "v0.1.7", "0.1.7", [*names, "SHA256SUMS.minisig"]))
        # One Target's Local Rehearsal Has One Column.
        self.assertIn("<tr><th></th><th>Linux x64</th></tr>", text.table(SETTINGS, "v0.1.7", "0.1.7", [names[0], names[2]]))

    def test_downloads_table_refuses_names_outside_the_layout(self) -> None:
        for name in (
            "release.json",
            "hyphos-0.1.7-cp310-abi3-win_amd64.whl",
            "hyphos-cli-0.1.6-x86_64-pc-windows-msvc.zip",
            "hyphos-cli-0.1.7-x86_64-pc-windows-msvc.tar.gz",
            "hyphos-cli-0.1.7-riscv64gc-unknown-linux-gnu.tar.gz",
            "hyphos-docs-0.1.7.zip",
        ):
            with self.subTest(name=name), self.assertRaises(policy.ToolError):
                text.table(SETTINGS, "v0.1.7", "0.1.7", [name])

    def test_changelog_names_open_vulnerabilities_under_security(self) -> None:
        notes = "## [0.1.7] - 2026-12-12\n\n\n### Security\n\n{}\n\n\n### Fixed\n\n- A bug (#1)\n"
        clean = text.changelog(notes.format(text.NOTHING), [])
        self.assertTrue(clean.startswith("### Security\n\nNone to report.\n"))
        self.assertTrue(clean.endswith("### Fixed\n\n- A bug (#1)\n"))
        found = supply.findings(REPORT, [EXCEPTION], today=END)
        for security, kept in ((text.NOTHING, False), ("- Update other (#2)", True)):
            changes = text.changelog(notes.format(security), found)
            self.assertNotIn(text.NOTHING, changes)
            self.assertEqual("- Update other (#2)" in changes, kept)
            self.assertIn("[RUSTSEC-2026-0001](https://rustsec.org/advisories/RUSTSEC-2026-0001)). Not reachable.", changes)
            self.assertLess(changes.index("Still open"), changes.index("### Fixed"))

    def test_nightly_files_carry_the_next_version(self) -> None:
        self.enterContext(patch.object(release_run, "release_tag", return_value="v0.1.9"))
        for planned, expected in (("0.1.10", "0.1.10"), (release_run.NothingToRelease("none"), "0.1.10")):
            with self.subTest(planned=planned), patch.object(release_run, "planned_version", side_effect=[planned]):
                self.assertEqual(release_run.next_version(ROOT), expected)
        settings = policy.policy(ROOT, "release")
        built = policy.policy(ROOT, "version")["value"]
        for target in settings["targets"]:
            (item,) = product.packaged(ROOT, "release", target, "9.8.7")
            self.assertIn(f"-{built}-", item["path"])
            self.assertIn("-9.8.7-", item["name"])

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


class AuditTests(unittest.TestCase):
    def test_an_exception_covers_one_advisory_in_one_version_until_its_end(self) -> None:
        self.assertEqual(supply.findings(REPORT, [EXCEPTION], today=END)[0]["exception"], EXCEPTION)
        for entry, today in (
            (EXCEPTION, END + timedelta(days=1)),
            ({**EXCEPTION, "id": "RUSTSEC-2026-0002"}, END),
            ({**EXCEPTION, "version": "1.0.1"}, END),
        ):
            with self.subTest(entry=entry, today=today):
                self.assertIsNone(supply.findings(REPORT, [entry], today=today)[0]["exception"])

    def test_the_audit_refuses_an_unaccepted_vulnerability(self) -> None:
        self.enterContext(patch.object(supply, "audit", return_value=REPORT))
        accepted = self.enterContext(patch.object(supply, "exceptions", return_value=[]))
        with self.assertRaisesRegex(policy.ToolError, "RUSTSEC-2026-0001 in example 1.0.0"):
            supply.check(ROOT)
        accepted.return_value = [{**EXCEPTION, "expires": date.max}]
        supply.check(ROOT)

    def test_exceptions_need_a_reason_an_owner_and_an_end_date(self) -> None:
        supply.exceptions(ROOT)
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        path = root / supply.EXCEPTIONS
        path.parent.mkdir(parents=True)
        lines = {field: f'{field} = "text"' for field in supply.FIELDS} | {"expires": "expires = 2027-01-31"}
        path.write_text("\n".join(["[[advisory]]", *lines.values()]), encoding="utf-8")
        self.assertEqual(len(supply.exceptions(root)), 1)
        for missing in ("reason", "owner", "expires"):
            path.write_text("\n".join(["[[advisory]]", *(line for field, line in lines.items() if field != missing)]), encoding="utf-8")
            with self.subTest(missing=missing), self.assertRaisesRegex(policy.ToolError, missing):
                supply.exceptions(root)

    def test_a_failed_audit_is_no_clean_audit(self) -> None:
        clean = json.dumps({"vulnerabilities": {"list": []}})
        for code, stdout in ((1, ""), (2, clean)):
            result = supply.subprocess.CompletedProcess([], code, stdout, "error: no advisory database")
            with self.subTest(code=code), patch.object(supply.subprocess, "run", return_value=result), self.assertRaises(policy.ToolError):
                supply.audit(ROOT)


class ComplianceTests(unittest.TestCase):
    SETTINGS = {**SETTINGS, "targets": ["linux-x86_64", "windows-x86_64"], "tests": ["unit-rust"]}

    def report(self, root: Path, target: str, cases: str) -> None:
        path = root / "target/tests/release" / target / "unit-rust/junit.xml"
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"<testsuites><testsuite>{cases}</testsuite></testsuites>", encoding="utf-8")

    def test_a_release_needs_every_lane_and_a_nightly_says_what_is_missing(self) -> None:
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        for name in (supply.EXCEPTIONS, ".github/SECURITY.md"):
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_bytes((ROOT / name).read_bytes())
        self.enterContext(patch.object(supply, "audit", return_value=REPORT))
        self.report(root, "linux-x86_64", '<testcase name="a"/><testcase name="b"><skipped/></testcase>')

        def evidence(output: str, *, complete: bool) -> Path:
            (root / output).mkdir()
            compliance.evidence(root, self.SETTINGS, "0.1.7", "release", root / output, complete=complete)
            return root / output

        with self.assertRaisesRegex(policy.ToolError, "unit-rust on windows-x86_64"):
            evidence("refused", complete=True)
        nightly = evidence("nightly", complete=False)
        self.assertIn("| unit-rust | linux-x86_64 | 1 | 0 | 1 |", (nightly / "tests/summary.md").read_text())
        self.assertIn("for: unit-rust on windows-x86_64.", (nightly / "README.md").read_text())
        self.report(root, "windows-x86_64", '<testcase name="a"><failure/></testcase><testcase name="b"/>')
        with self.assertRaises(policy.ToolError):
            evidence("failed", complete=True)
        self.report(root, "windows-x86_64", '<testcase name="a"/>')
        release = evidence("release", complete=True)
        self.assertNotIn("No passing result", (release / "README.md").read_text())
        self.assertEqual(
            sorted(path.name for path in (release / "security").iterdir()), ["SECURITY.md", "accepted-exceptions.toml", "audit.json"]
        )


class SigningTests(unittest.TestCase):
    def test_no_declared_key_ships_unsigned_and_a_declared_one_needs_the_secret(self) -> None:
        self.enterContext(patch.dict("os.environ", {}, clear=True))
        execute = self.enterContext(patch.object(signing.policy, "execute"))
        signing.sign(ROOT, SETTINGS)
        signing.check(ROOT, SETTINGS)
        execute.assert_not_called()
        with self.assertRaisesRegex(policy.ToolError, signing.SECRET):
            signing.sign(ROOT, {**SETTINGS, "signing_public_key": "RW" + "A" * 54})
        with self.assertRaises(policy.ToolError):
            signing.public_key({"signing_public_key": "not a key"})


# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
