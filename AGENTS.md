# Repository Instructions

Hyphos is a Rust library, gateway, and Python package for controlling
RP2040 LoRa mesh nodes (Feather RP2040 RFM95). Read
[CONTRIBUTING.md](CONTRIBUTING.md) for the full task and CI reference.

Contracts live in `crates/system/hyphos/README.md` (host API, wire rules)
and `examples/feather/board/README.md` (hardware,
wiring, flashing). Update them in the same change as the behavior.

## Vocabulary

Follow Harmos. The node runtime is the host; modules are compile-time plugins
with dotted ids (`hyphos.motion`). Hosts call **operations** by dotted name
(`node.status`, `hyphos.motion.move_to`); work that outlives its response is an
**invocation**, executed by a firmware job. Node kinds are dotted labels
(`hyphos.gateway`, `hyphos.rotator`, `hyphos.sidecar`). The Gateway is an
opaque router.

## Firmware

Firmware updates are USB only (1200-baud touch into BOOTSEL); no OTA.

## Tasks

Use mise tasks, not ad hoc commands. Run `mise run prepare` once, then:

- `mise run format` before committing.
- `mise run check` (or `-- --language rust|python|repository`): taplo,
  cargo-machete, clippy with warnings denied, Python lints, workflow syntax.
- `mise run build:rust:focused -- test <cargo args> -- <filter>` for targeted
  Rust tests; `mise run test -- --language <l> --layer <layer>` for one lane.

Run targeted checks locally; hosted CI covers Linux and Windows (both
required) and builds all RP2040 images on Linux. Hardware flashing and RF tests
need an explicit decision and physical setup.

## Workflow

- Branch from `dev`, use Conventional Commits, open one PR into `dev`, squash
  merge. Releases bump versions in `chore(release): prepare vX` commits.
- Use git only; never jj.
- Workspace crates and firmware share one version. Cargo owns dependencies and
  licensing (Apache-2.0); mise owns build, test, and package recipes.
- GitHub is authoritative; GitLab is a one-way mirror.
- Keep specifications, machine state, and diagnostics under the ignored
  `.stkr/` paths. `AGENTS.md` is hand-owned; `CLAUDE.md` only references it.
