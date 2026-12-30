# Contributing

Set up the repository, make a change and open a pull request. [Architecture](../explanation/architecture.md) explains the code.

## Development Setup

[mise](https://mise.jdx.dev) installs the pinned tools. Linux also needs `pkg-config` and the libudev headers;
on Debian or Ubuntu:

```sh
sudo apt-get install pkg-config libudev-dev
```

Then prepare the checkout once:

```sh
git clone https://github.com/stokker-technologies/hyphos.git
cd hyphos
mise trust && mise install
mise run prepare
```

`mise run dev:cli -- <arguments>` runs the `hyphos` command from this checkout, and `mise run dev:python`
installs the Python extension into the shared environment. Neither `mise run dev:cli -- --help` nor the
tests need a board.

`mise tasks` lists the public entry points; selections follow `--`:

| Command | Purpose |
| --- | --- |
| `mise run check` | Check repository configuration, formatting, dependency hygiene, Python lints and types, and workflow syntax |
| `mise run check -- --language rust` | Check one language, or `--language repository` for configuration only |
| `mise run build -- --profile dev` | Build shipping binaries, wheels, and Linux firmware |
| `mise run build -- --artifact tests` | Build the independent Rust test archive |
| `mise run test` | Run every Rust and Python test lane over the two builds above, then name the lanes that failed |
| `mise run test -- --language rust --layer unit` | Run one language and layer |
| `mise run package -- --profile dev` | Assemble existing CLI, wheel, and firmware artifacts |
| `mise run audit` | Refuse known vulnerabilities in `Cargo.lock` that have no accepted exception |

Hidden steps stay runnable by name, such as `mise run check:python:generated --profile dev`
to verify the built wheel against Python stubs, or `mise run screenshots` to draw
the example nodes' screens and the `hyphos` command into `docs/screenshots` (on Linux
or macOS); `--check` checks the committed set against its `manifest.json`.

The logo is drawn once, in `branding/logo.svg`: the group `base` is the simplified logo
and `detail` completes the detailed one. After changing it, run `mise run logo` to
regenerate the other files in `branding/`; never edit those by hand.

Build outputs live under `target/build/<profile>/<target>/`, package outputs under
`target/package/<profile>/<target>/<language>/`, and reports under
`target/tests/<profile>/<target>/`; the examples use `linux-x86_64`, and Windows
uses `windows-x86_64`. Tests consume the matching test archive from
`mise run build -- --artifact tests` and the installed native wheel. The root
`.venv` is shared by local tasks, which run sequentially; native CI jobs use
isolated workspaces. The root uv workspace includes `tools/python` and owns
`uv.lock`; the Python distribution keeps its independent manifest and lockfile.
Required public CI uses repository-native tooling.

## Development Workflow

Use a Conventional Commit task branch from `dev` and keep the complete change in one integration branch.
Close the agreed source inventory before running the final candidate validation.
Prose-only changes select lightweight repository checks through the declared impact policy;
executable examples and mixed source changes retain their affected proof.

Provider CI runs the native graph on every configured platform.
Background validation keeps Windows child consoles hidden while preserving
command output and exit status. Interactive product commands keep their normal
console behavior.

Every GitHub CI job uses a platform-matching GitHub-hosted runner. Separate
Product and Tests Build jobs run in parallel, with independent canonical feature
sets. Build, test and focused tasks only compile; Clippy runs only in
`mise run lint:rust`, which Check / Rust calls. Each Build job then tests what it
built: Tests runs the Rust lanes, and Product runs the Python lanes and the stub
check. Package consumes Product independently of Tests. Linux Product also
cross-compiles all four shipped RP2040 firmware images.

Product uses Cargo's default `dev` or `release` profile, and Tests use
default unoptimized `test` in both graph profiles. The requested graph profile still names the artifacts
and reports. Workspace and package compiler-profile overrides are absent.

Ordinary CI and local validation use shipping features. The optional local
`mise run build -- --compatibility` checks six additional feature combinations,
including all-features and no-default-features SDK variants. On either native
platform, `mise run test -- --extended` builds and runs the instrumented
transport tests with the `testing` feature, writing Nextest JUnit under
`target/tests/<profile>/<target>/extended-rust/store/stkr/`. The extended task accepts `--profile release` to select the report namespace;
neither runs automatically in CI or ordinary validation.
The compatibility task also cross-checks ARM binaries and needs the declared
`thumbv6m-none-eabi` Rust target. These opt-in tasks add compilation cost and
reuse the workspace Cargo directory without replacing the canonical archive.
CI jobs allow 120 minutes. Correctness-test hang guards use doubled hosted-runner budgets; operation deadlines remain unchanged. Pull requests restore compatible caches without saving them. New PR and ordinary `dev` commits cancel superseded validation while
release tagging and publication retain their required handoff.
CI uses the compilers and archive tools of the hosted images; mise installs the
rest. Builds run through sccache with `mise run ci:build -- <command>`. Lane artifacts retain native diagnostics beside
JUnit reports, including on failure, for seven days.

Linux and Windows native checks are both required. Hardware tests and
firmware flashing require an explicit decision and suitable physical setup.

## Tests and Checks

After source closure, run `mise run check` and targeted deterministic checks of changed paths.
`mise run test -- --language python --layer integration` checks repository automation. Use `mise run build:rust:focused -- test <Cargo arguments> -- <test filter>` for focused Rust proof.
Run targeted tasks locally; hosted CI and Nightly provide full validation on Linux and Windows.
Compile and test tasks may run concurrently; the workstation's global configuration owns any compiler cache, and each checkout retains its own `target/`. No workstation build lock is held.

- [Architecture](../explanation/architecture.md): the crates and the node runtime.
- [Wire Protocol](../reference/wire.md): formats, versions and limits.
- [Hardware Bench](hardware-bench.md): what to run on real boards.

## Documentation

Pages are plain Markdown in `docs/`, and `sites/docs` turns them into the site. Each page does one job: tutorials teach by building, guides
solve one task, the reference lists facts, and explanations cover ideas. Change the page in the same pull request as the behavior.

| Command | Purpose |
| --- | --- |
| `mise run docs:serve` | Preview the site and reload on changes |
| `mise run docs:build` | Build it into `target/docs` and check every link and anchor |
| `mise run check:docs` | Check the site's formatting, lints, types and tests |

- Link pages with relative Markdown paths, so the links also work on GitHub.
- Put the Rust block directly above the Python block to show them as language tabs.
- Add a new page to the sidebar in `sites/docs/astro.config.ts`. Pages for contributors come last in their section.

Nightlies and releases publish the site as the image `ghcr.io/stokker-technologies/hyphos-docs`. It listens on port 8080, serves
`/products/hyphos/docs/` and answers `/healthz`.

## Pull Requests

Task changes target `dev`. After each green `CI / Validation` of `dev`,
`Release / Prepare` refreshes one standing `release/v<version>` review into
`dev` (a manual dispatch of `Release` refreshes it on demand); when nothing
since the last tag warrants a release it leaves the review as it is, and a
newer version closes the review of an older one. The review's CI runs the full
gate and `Release / Rehearsal`, which stages every download and dry-runs
crates.io and PyPI without credentials. Merging the review is the release: once
`dev`'s validation of the merge is green, `Release / Tag` creates the stable
tag, publishes crates, and fast-forwards `main` to that commit. The tag
workflow publishes and verifies the native packages and the wheels. Once they
are out, `Release / Screenshots` draws `docs/screenshots` from the tag and opens
or refreshes a small review into `dev`; if it fails, `dev` keeps the previous
pictures. git-cliff
(`tools/config/cliff.toml`) plans the version; release notes come from
Conventional Commits at tag time. Give a change that fixes a vulnerability the `security` scope, such as
`fix(security): …`, and it is listed under Security. Release files, their names and the release text follow the
layout all Stokker Technologies products share (see [Downloads](../reference/downloads.md)). Release verification installs the published
CLI through mise. The CLI crate does not publish to crates.io.

Nightly and every release audit the Rust dependencies. If an update can't remove a finding, record it in
`tools/config/supply-chain-exceptions.toml` with a reason, an owner and an end date. An unaccepted finding turns Nightly red and
stops the release before anything is tagged. Stable releases sign `SHA256SUMS` with `STKR_SIGNING_KEY` from the
`release` environment. `mise run release:key` checks that it belongs to `signing_public_key` in `tools/project.toml`, each time the
release review is refreshed and again before a tag.

Use one pull request into `dev` and squash immediately when provider protections permit it. Ordinary dev pushes run the checks and the Product and Tests builds with their tests, and save the caches reviews restore; reviews also run packaging. Only dev saves caches, and Check / CI / Caches keeps the newest cache of each family. Release reviews run the full release gate and rehearsal on the exact tree that is tagged. Never bypass existing protections. Nightly publication waits for Product, whose Python tests must pass, and for packaging, while the Rust tests and coverage run independently; a started publisher is never cancelled. Nightly runs every four hours or on manual dispatch, one run at a time. It skips a commit that is already published as nightly or that another running or queued Nightly has.

Examples, tests and documentation use made-up names (`example`, `lab`, `margaret`), never a real
company, customer or person.

## Reporting Issues

Bug reports, focused fixes, hardware observations, and examples are welcome.
[Open an issue](https://github.com/stokker-technologies/hyphos/issues)
to discuss a change. Include the revision, host platform, node role, attached
hardware, and relevant diagnostics when reporting a device problem.
