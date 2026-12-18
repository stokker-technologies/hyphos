# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Run Archived Test Lanes And Keep Native JUnit Reports Under Target."""

# === Imports === #

# Standard Library Imports
import argparse
import hashlib
import json
import math
import os
import platform
import shutil
import subprocess
import sys
import time
from collections.abc import Generator, Sequence
from contextlib import contextmanager
from pathlib import Path

# Third Party Imports
# Local Imports
from .. import temporary
from ..build import paths, storage
from ..process import spawn_flags
from . import archive, nextest, policy, pytest, report

# Type Checking Imports

# === Public Exports === #

# === Constants === #

COVERAGE_VARIABLE = "COVERAGE"
CRITERION = report.BENCHMARKS / "criterion"
BASELINE = "dev"

# === Types === #

# === Classes === #

# === Public Functions === #


def test(
    directory: Path,
    category: str,
    language: str,
    project: str,
    profile: str,
    extra: Sequence[str],
) -> int:
    """Run One Lane And Retain Its Native Report; Nonzero When Any Story Failed."""
    rules = policy.load(directory)
    key = f"{category}-{language}"
    _preflight(directory, category, language, profile)
    if language == "python" and project != "tools/python":
        archive.install_wheels(directory, profile)
    with _scratch(directory, key, profile) as scratch:
        deadline = rules.deadline(category)

        # Native Command
        environment = dict(os.environ)
        cwd = directory / project
        if language == "rust":
            path = archive.require(directory, profile)
            binaries = archive.binaries(directory, profile)
            names = sorted(set(binaries.values()))
            expression, rest = nextest.selection(category, extra, names)
            measured = nextest.overrides(rules, category, coverage=False, binaries=binaries)
            configuration = scratch / "nextest.toml"
            store = str(scratch / "store")
            configuration.write_text(nextest.config(store, deadline, measured), encoding="utf-8")
            junit = scratch / "store" / nextest.PROFILE / "junit.xml"
            command = nextest.run(path, directory, configuration, scratch / "extract", expression, rest)
            cwd = directory
        else:
            junit = scratch / "junit.xml"
            command = pytest.run(cwd, f"tests/{category}", deadline, junit, extra)
            environment = pytest.environment(directory)

        environment["TEST_PROFILE"] = profile
        environment.pop("TEST_REPORT_DIR", None)
        if category == "system":
            traces = report.native_directory(directory, report.TRACES / profile / paths.target() / key)
            environment["TEST_REPORT_DIR"] = str(traces)
        lane = _lane(
            directory,
            rules,
            key,
            category,
            language,
            project,
            profile,
            command,
            cwd,
            environment,
            junit,
            scratch,
        )
        lane["arguments"] = list(extra)
        return 0 if lane["outcome"] == "passed" else 1


def coverage(
    directory: Path,
    language: str,
    category: str | None,
    project: str,
    profile: str,
    extra: Sequence[str],
) -> int:
    """Instrumented lane over one layer, or every layer when no category is given."""
    rules = policy.load(directory)
    key = f"coverage-{category}-{language}" if category else f"coverage-{language}"
    _preflight(directory, category, language, profile)
    with _scratch(directory, key, profile) as scratch:
        categories = [category] if category else list(policy.CATEGORIES)
        deadline = max(rules.deadline(name, coverage=True) for name in categories)
        cobertura = scratch / "coverage.xml"
        environment: dict[str, str] = {**os.environ, COVERAGE_VARIABLE: "1"}

        # Instrumented Run
        if language == "rust":
            storage.preflight(directory)
            binaries = archive.binaries(directory, profile)
            names = sorted(set(binaries.values()))
            expression, rest = nextest.selection(category, extra, names)
            measured = nextest.overrides(rules, category, coverage=True, binaries=binaries)
            configuration = scratch / "nextest.toml"
            store = str(scratch / "store")
            configuration.write_text(nextest.config(store, deadline, measured), encoding="utf-8")
            junit = scratch / "store" / nextest.PROFILE / "junit.xml"
            command = nextest.coverage(profile, configuration, expression, rest)
            cwd = directory
        else:
            cwd = directory / project
            junit = scratch / "junit.xml"
            suite = f"tests/{category}" if category else "tests"
            command = pytest.run(cwd, suite, deadline, junit, [*pytest.coverage(cwd, cobertura), *extra])
            environment = pytest.environment(directory)
            environment[COVERAGE_VARIABLE] = "1"

        environment["TEST_PROFILE"] = profile
        environment.pop("TEST_REPORT_DIR", None)
        lane = _lane(
            directory,
            rules,
            key,
            category or "coverage",
            language,
            project,
            profile,
            command,
            cwd,
            environment,
            junit,
            scratch,
            coverage=True,
        )
        if language == "rust" and _execute(nextest.report(profile, cobertura), directory, environment) != 0:
            lane["outcome"] = "failed"
        if not cobertura.is_file():
            raise policy.TestError(f"{key}: no coverage report was written")
        lane["kind"] = "coverage"
        lane["arguments"] = list(extra)
        lane["coverage"] = (report.location(directory, profile, key) / "coverage.xml").relative_to(directory).as_posix()
        report.write(
            report.location(directory, profile, key) / "coverage.xml",
            cobertura.read_text(encoding="utf-8"),
        )
        return 0 if lane["outcome"] == "passed" else 1


def bench(
    directory: Path,
    category: str,
    language: str,
    project: str,
    refresh: bool,
    extra: Sequence[str],
    archive_arguments: Sequence[str] = (),
) -> int:
    """Measure one benchmark layer and compare it with the `dev` baseline."""
    rules = policy.load(directory)
    measure = category in ("integration", "system")
    _preflight(directory, category, language, "bench")
    identity = {
        "platform": [
            sys.platform,
            platform.machine(),
            platform.platform(),
            platform.processor(),
        ],
        "runner": os.environ.get("RUNNER_NAME", os.environ.get("CI_RUNNER_ID", platform.node())),
        "profile": "bench",
        "metric": "median-nanoseconds",
        "arguments": list(extra),
        "cargo_arguments": list(archive_arguments),
    }
    if language == "rust":
        identity["rustc"] = archive._toolchain(directory)
        rows, status = _bench_rust(directory, category, refresh, measure, extra, archive_arguments, identity)
    elif language == "python":
        identity["python"] = {
            "version": sys.version,
            "executable": archive._digest(Path(sys.executable)),
        }
        rows, status = _bench_python(directory, category, project, refresh, measure, extra, identity)
    else:
        raise policy.TestError("benchmarks run for rust and python")
    if not rows:
        raise policy.TestError(f"no {category} {language} benchmark produced results")

    for name, median, baseline in rows:
        if baseline is None:
            print(f"benchmark baseline missing: {name}")
            continue
        change = (median - baseline) / baseline * 100
        if math.isfinite(change) and change > rules.bench_regression_percent:
            print(f"benchmark regression: {name}: {change:.1f}%")
    print(f"bench {category}-{language}: {len(rows)} native results; see {report.BENCHMARKS}")
    return 0 if status == 0 else 1


def main(arguments: Sequence[str] | None = None) -> int:
    values = list(sys.argv[1:] if arguments is None else arguments)
    extra: list[str] = []
    if "--" in values:
        split = values.index("--")
        values, extra = values[:split], values[split + 1 :]

    parser = argparse.ArgumentParser(description="Test Lanes And Evidence")
    commands = parser.add_subparsers(dest="command", required=True)
    lane = commands.add_parser("test", help="run one test lane")
    lane.add_argument("--category", choices=policy.CATEGORIES, required=True)
    lane.add_argument("--language", choices=policy.LANGUAGES, required=True)
    lane.add_argument("--coverage", action="store_true")
    bench_lane = commands.add_parser("bench", help="run one benchmark layer")
    bench_lane.add_argument("--category", choices=policy.BENCH_CATEGORIES, required=True)
    bench_lane.add_argument("--language", choices=policy.LANGUAGES, required=True)
    bench_lane.add_argument("--refresh-baseline", action="store_true")
    bench_lane.add_argument("--archive-argument", action="append", default=[])
    measured = commands.add_parser("coverage", help="instrumented run of every layer")
    measured.add_argument("--language", choices=policy.LANGUAGES, required=True)
    for command in (lane, bench_lane, measured):
        command.add_argument("--project", default=".")
    for command in (lane, measured):
        command.add_argument("--profile", choices=policy.PROFILES, default="dev")
    options = parser.parse_args(values)

    try:
        directory = policy.root()
        if options.command == "test" and options.coverage:
            return coverage(
                directory,
                options.language,
                options.category,
                options.project,
                options.profile,
                extra,
            )
        if options.command == "test":
            return test(
                directory,
                options.category,
                options.language,
                options.project,
                options.profile,
                extra,
            )
        if options.command == "coverage":
            return coverage(
                directory,
                options.language,
                None,
                options.project,
                options.profile,
                extra,
            )
        if options.command == "bench":
            return bench(
                directory,
                options.category,
                options.language,
                options.project,
                options.refresh_baseline,
                extra,
                options.archive_argument,
            )
        return 0
    except (policy.TestError, OSError, ValueError, KeyError) as error:
        print(f"test: {error}", file=sys.stderr)
        return 1


# === Private Functions === #


def _preflight(
    directory: Path,
    category: str | None,
    language: str,
    profile: str,
) -> None:
    """Refuse a stale fixture stamp before any Rust test runs."""
    if language == "rust" and (category != "unit" or profile == "bench"):
        output = paths.output(directory, "build", profile).relative_to(directory)
        archive.fixtures(directory, profile, roots=[(output / part).as_posix() for part in ("tests", "fixtures")])


@contextmanager
def _scratch(directory: Path, key: str, profile: str) -> Generator[Path]:
    if not key.startswith("bench-"):
        output = report.location(directory, profile, key)
        if output.is_symlink() or not output.resolve().is_relative_to(directory.resolve()):
            raise policy.TestError("lane output escapes the repository")
        shutil.rmtree(output, ignore_errors=True)
    with temporary.directory() as scratch:
        yield scratch


def _lane(
    directory: Path,
    rules: policy.Policy,
    key: str,
    category: str,
    language: str,
    project: str,
    profile: str,
    command: Sequence[str],
    cwd: Path,
    environment: dict[str, str] | None,
    junit: Path,
    scratch: Path,
    *,
    coverage: bool = False,
) -> dict:
    """Execute a lane command and turn its JUnit report into a lane record."""
    junit.parent.mkdir(parents=True, exist_ok=True)
    started = time.time()
    status = _execute(command, cwd, environment, output=junit.parent / "runner.log")
    seconds = time.time() - started
    destination = report.location(directory, profile, key)
    if (
        not junit.resolve().is_relative_to(scratch.resolve())
        or any(path.is_symlink() for path in (junit, *junit.parents) if path.is_relative_to(scratch))
        or destination.is_symlink()
        or not destination.resolve().is_relative_to(directory.resolve())
    ):
        raise policy.TestError(f"{key}: native evidence escapes its owned report paths")
    for evidence in junit.parent.rglob("*"):
        if evidence.is_symlink() or not evidence.resolve().is_relative_to(junit.parent.resolve()):
            raise policy.TestError(f"{key}: native evidence escapes its report directory")
        if evidence == junit or not evidence.is_file():
            continue
        target = destination / evidence.relative_to(junit.parent)
        if target.is_symlink() or not target.resolve().is_relative_to(destination.resolve()):
            raise policy.TestError(f"{key}: native evidence destination escapes its lane")
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(evidence, target)
    if not junit.is_file():
        raise policy.TestError(f"{key}: the runner exited {status} without a JUnit report; see {destination / 'runner.log'}")

    # Stories, Deadlines And Liveness Overruns
    text = junit.read_text(encoding="utf-8")
    package = Path(project).name if project != "." else directory.name
    found = report.cases(text, category, language, package)
    deadlines = {(case.suite, case.name): _deadline(rules, language, case, coverage=coverage) for case in found}
    overruns = [
        f"{case.file}::{case.story}"
        for case in found
        if language != "rust" and case.outcome == "passed" and case.seconds > deadlines[(case.suite, case.name)]
    ]
    failed = sum(case.outcome == "failed" for case in found) + len(overruns)
    passed = sum(case.outcome == "passed" for case in found) - len(overruns)
    for story in overruns:
        print(f"{key}: {story} exceeded its liveness deadline", file=sys.stderr)

    report.write(destination / "junit.xml", text)
    durations = {}
    for case in found:
        if case.outcome == "passed":
            durations.setdefault(case.suite, {})[case.name] = {"seconds": case.seconds}
    report.dump(destination / "durations.json", durations)
    print(f"{key}: {passed} passed, {failed} failed, {len(found) - passed - failed} skipped")
    ran = passed > 0 or failed > 0
    return {
        "category": category,
        "language": language,
        "kind": "test",
        "outcome": "passed" if status == 0 and ran and not failed else "failed",
        "project": project,
        "profile": profile,
        "tests": len(found),
        "passed": passed,
        "failed": failed,
        "skipped": sum(case.outcome == "skipped" for case in found),
        "overruns": overruns,
        "seconds": round(seconds, 3),
        "started_at": int(started),
        "junit": (destination / "junit.xml").relative_to(directory).as_posix(),
        "coverage": None,
        "durations": [
            (case.suite, case.name, case.package, case.seconds)
            for case in found
            if case.outcome == "passed" and f"{case.file}::{case.story}" not in overruns
        ],
    }


def _deadline(rules: policy.Policy, language: str, case: report.Case, *, coverage: bool = False) -> int:
    if language != "rust":
        entry = rules.matched(case.category, language, f"{case.file}::{case.story}")
        if entry is not None:
            return entry.timeout_seconds * (policy.COVERAGE_FACTOR if coverage else 1)
    if case.category not in policy.CATEGORIES:
        return max(rules.deadline(category, coverage=True) for category in policy.CATEGORIES) if coverage else 0
    return rules.deadline(case.category, coverage=coverage)


def _console() -> dict:
    """Keep Native Console Signaling Available Without A Visible Window."""
    if os.name != "nt":
        return {}
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    return {
        "startupinfo": startup,
        "creationflags": spawn_flags(subprocess.CREATE_NEW_CONSOLE),
        "stdin": sys.stdin,
        "stdout": sys.stdout,
        "stderr": sys.stderr,
    }


def _execute(command: Sequence[str], cwd: Path, environment: dict[str, str] | None, *, output: Path | None = None) -> int:
    try:
        if output is not None:
            console = _console()
            console.update(stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            with (
                output.open("w", encoding="utf-8") as transcript,
                subprocess.Popen(
                    list(command), cwd=cwd, env=environment, text=True, encoding="utf-8", errors="replace", **console
                ) as process,
            ):
                assert process.stdout is not None
                for line in process.stdout:
                    transcript.write(line)
                    print(line, end="", flush=True)
                return process.wait()
        return subprocess.run(list(command), cwd=cwd, env=environment, check=False, **_console()).returncode
    except OSError as error:
        raise policy.TestError(f"{command[0]} is unavailable: {error}") from error


def _measured(command: Sequence[str], cwd: Path, environment: dict[str, str]) -> tuple[int, int | None]:
    """Exit status and peak resident bytes of one process and the children it waited for."""
    try:
        process = subprocess.Popen(list(command), cwd=cwd, env=environment, **_console())
    except OSError as error:
        raise policy.TestError(f"{command[0]} is unavailable: {error}") from error
    if not hasattr(os, "wait4"):
        return process.wait(), None
    _, status, usage = os.wait4(process.pid, 0)
    process.returncode = os.waitstatus_to_exitcode(status)
    scale = 1 if sys.platform == "darwin" else 1024
    return process.returncode, usage.ru_maxrss * scale


def _bench_rust(
    directory: Path,
    category: str,
    refresh: bool,
    measure: bool,
    extra: Sequence[str],
    archive_arguments: Sequence[str],
    identity: dict,
) -> tuple[list[tuple[str, float, float | None]], int]:
    messages = paths.output(directory, "build", "bench") / "bench/compiler.json"
    if not messages.is_file():
        raise policy.TestError("missing benchmark compiler metadata; run build:rust:bench first")
    archive.fixtures(directory, "bench", [messages.relative_to(directory).as_posix()])
    compatibility = hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
    rows = []
    status = 0
    for line in messages.read_text(encoding="utf-8").splitlines():
        message = json.loads(line) if line.startswith("{") else {}
        target = message.get("target", {})
        name = target.get("name", "")
        artifact = message.get("reason") == "compiler-artifact" and "bench" in target.get("kind", []) and message.get("executable")
        if not artifact or not (name == category or name.startswith(category + "-")):
            continue
        manifest = Path(message["manifest_path"])
        owner = manifest.parent / name
        if manifest.is_absolute() or ".." in owner.parts:
            raise policy.TestError("benchmark owner escapes the repository")
        home = report.native_directory(directory, CRITERION / compatibility / owner)
        if any(path.is_symlink() or path.is_junction() for path in home.rglob("*")):
            raise policy.TestError("native benchmark files must not be linked")
        baselines = _criterion_baselines(home)
        since = time.time()
        environment = dict(os.environ, CRITERION_HOME=str(home.resolve()))
        environment.pop("TEST_REPORT_DIR", None)
        code, peak = _measured(
            [str(directory / message["executable"]), "--bench", "--baseline-lenient", BASELINE, *extra],
            directory / manifest.parent,
            environment,
        )
        status = status or code
        if any(path.is_symlink() or path.is_junction() for path in home.rglob("*")):
            raise policy.TestError("native benchmark files must not be linked")
        for path in sorted(home.rglob("new/estimates.json")) if home.is_dir() else []:
            if path.stat().st_mtime < since:
                continue
            benchmark = json.loads(path.with_name("benchmark.json").read_text(encoding="utf-8"))
            estimates = json.loads(path.read_text(encoding="utf-8"))
            key = path.parent.parent
            rows.append((benchmark.get("full_id", key.name), estimates["median"]["point_estimate"], baselines.get(key)))
            if code == 0 and (refresh or key not in baselines):
                shutil.copytree(path.parent, key / BASELINE, dirs_exist_ok=True)
        if measure and peak is not None:
            print(f"benchmark peak memory: {owner.as_posix()}: {peak} bytes")
    return rows, status


def _criterion_baselines(home: Path) -> dict[Path, float]:
    medians = {}
    for path in home.rglob(f"{BASELINE}/estimates.json") if home.is_dir() else []:
        try:
            median = json.loads(path.read_text(encoding="utf-8"))["median"]["point_estimate"]
        except (OSError, ValueError, KeyError, TypeError):
            continue
        if not isinstance(median, bool) and isinstance(median, (int, float)) and math.isfinite(median) and median > 0:
            medians[path.parent.parent] = median
    return medians


def _bench_python(
    directory: Path,
    category: str,
    project: str,
    refresh: bool,
    measure: bool,
    extra: Sequence[str],
    identity: dict,
) -> tuple[list[tuple[str, float, float | None]], int]:
    owner = Path(project)
    if owner.is_absolute() or ".." in owner.parts:
        raise policy.TestError("benchmark project escapes the repository")
    compatibility = hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
    home = report.native_directory(directory, report.BENCHMARKS / "python" / compatibility / owner / category)
    output = home / "new.json"
    stored = home / f"{BASELINE}.json"
    if output.is_symlink() or stored.is_symlink():
        raise policy.TestError("native benchmark files must not be linked")
    try:
        previous = json.loads(stored.read_text(encoding="utf-8")) if stored.is_file() else {}
        baselines = {entry.get("fullname", entry["name"]): entry["stats"]["median"] * 1e9 for entry in previous.get("benchmarks", [])}
    except (OSError, ValueError, KeyError, TypeError):
        baselines = {}
    baselines = {
        name: value
        for name, value in baselines.items()
        if not isinstance(value, bool) and isinstance(value, (int, float)) and math.isfinite(value) and value > 0
    }
    output.unlink(missing_ok=True)
    cwd = directory / project
    environment = pytest.environment(directory)
    environment.pop("TEST_REPORT_DIR", None)
    status, peak = _measured(pytest.bench(cwd, category, output, extra), cwd, environment)
    if not output.is_file():
        raise policy.TestError("pytest-benchmark wrote no results")
    rows = []
    for entry in json.loads(output.read_text(encoding="utf-8"))["benchmarks"]:
        name = entry.get("fullname", entry["name"])
        rows.append((name, entry["stats"]["median"] * 1e9, baselines.get(name)))
    if status == 0 and (refresh or not baselines):
        shutil.copyfile(output, stored)
    if measure and peak is not None:
        print(f"benchmark peak memory: {project}/{category}: {peak} bytes")
    return rows, status


# === Entry Point === #

if __name__ == "__main__":
    raise SystemExit(main())
