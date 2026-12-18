# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***
"""Select Repository Tasks From Language, Layer and Profile Arguments."""

# === Imports === #

# Standard Library Imports
import argparse
import shlex
import subprocess
import sys

# Third Party Imports

# Local Imports
from ..process import spawn_flags

# Type Checking Imports

# === Public Exports === #

# === Constants === #

LANGUAGES = {
    "format": ("toml", "rust", "python"),
    "lint": ("python", "rust"),
    "check": ("repository", "rust", "python"),
    "test": ("python", "rust"),
    "package": ("rust", "python"),
}
LAYERS = {
    "rust": ("acceptance", "integration", "unit"),
    "python": ("acceptance", "integration"),
}

# === Types === #

# === Classes === #

# === Public Functions === #


def plan(operation: str, options: argparse.Namespace) -> list[list[str]]:
    """Return Hidden Leaf Invocations; Each Inner List Is One Task With Its Arguments."""
    profile = ["--profile", options.profile]
    languages = [options.language] if options.language else list(LANGUAGES.get(operation, ()))
    if operation == "format":
        return [[f"format:{language}", *(["--check"] if options.check else [])] for language in languages]
    if operation == "lint":
        return [[f"lint:{language}"] for language in languages]
    if operation == "check":
        return [[f"check:{language}"] for language in languages]
    if operation == "build":
        if options.compatibility:
            return [["build:rust:compatibility"]]
        if options.artifact == "tests":
            return [["build:rust:tests", *profile]]
        return [["build:product", *profile, *(["--hardware-unknown"] if options.hardware_unknown else [])]]
    if operation == "test":
        if options.extended:
            return [["test:rust:extended", *profile]]
        if options.coverage:
            return [[f"test:{language}:coverage", *profile] for language in languages]
        selected = []
        for language in languages:
            layers = [options.layer] if options.layer else list(LAYERS[language])
            if options.layer and not options.language and options.layer not in LAYERS[language]:
                continue
            for layer in layers:
                if layer not in LAYERS[language]:
                    raise ValueError(f"{language} has no {layer} layer")
                selected.append([f"test:{language}:{layer}", *profile])
        return selected
    if operation == "package":
        return [[f"package:{language}", *profile] for language in languages]
    raise ValueError(f"unknown operation: {operation}")


def main(arguments: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("format", "lint", "check", "build", "test", "package"))
    parser.add_argument("--language", choices=("rust", "python", "toml", "repository"))
    parser.add_argument("--layer", choices=("unit", "integration", "acceptance"))
    parser.add_argument("--profile", choices=("dev", "release"), default="dev")
    parser.add_argument("--artifact", choices=("product", "tests"), default="product")
    parser.add_argument("--check", action="store_true", help="Check Formatting Without Rewriting Files")
    parser.add_argument("--coverage", action="store_true", help="Measure Coverage Over Instrumented Lanes")
    parser.add_argument("--extended", action="store_true", help="Build and Test Instrumented Rust Transport")
    parser.add_argument("--compatibility", action="store_true", help="Check Noncanonical Rust Feature Combinations")
    parser.add_argument("--hardware-unknown", action="store_true", help="Build Firmware Without Declared Hardware")
    parser.add_argument("--plan", action="store_true", help="Print the Selected Tasks Without Running Them")
    options = parser.parse_args(arguments)
    if options.language and options.language not in LANGUAGES.get(options.operation, ("rust",)):
        parser.error(f"{options.operation} has no implementation for {options.language}")
    if options.layer and options.operation != "test":
        parser.error("--layer requires test")
    try:
        selected = plan(options.operation, options)
    except ValueError as error:
        parser.error(str(error))
    failed = []
    for task, *task_arguments in selected:
        command = ["mise", "run", task, "--", *task_arguments]
        print(shlex.join(command), flush=True)
        if options.plan:
            continue
        status = subprocess.run(
            command, stdin=sys.stdin, stdout=sys.stdout, stderr=sys.stderr, check=False, creationflags=spawn_flags()
        ).returncode
        if status:
            failed.append(task)
    if failed:
        print(f"Failed: {', '.join(failed)}", file=sys.stderr)
    return int(bool(failed))


# === Private Functions === #

# === Entry Point === #

if __name__ == "__main__":
    sys.exit(main())
