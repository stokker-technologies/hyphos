# Installing Hyphos

## Versions

Keep the command, the Python package, the Rust crates and the firmware on one Hyphos version. A host and a
board talk only when they speak the same wire version; a mismatch fails with an error that says so.

Hyphos is before 1.0, so a release can change the API. Pin the version you use.

## The Command in a Project

Pin it in the project's `mise.toml`, then run `mise install`:

```toml
[tools]
"github:stokker-technologies/hyphos" = "<version>"
```

`hyphos new` writes this entry for you, pinned to the release that created the workspace.

A Python project pins `hyphos` in `pyproject.toml` to the same version.

## Downloads

Each [release](https://github.com/stokker-technologies/hyphos/releases) has the same files:

| Download | Contents |
| --- | --- |
| `hyphos-cli-<version>-<target>.tar.gz` / `.zip` | The `hyphos` command |
| `hyphos-firmware-<version>-thumbv6m-none-eabi.zip` | Feather RP2040 images (UF2), their ELF files and flashing notes |
| `hyphos-<version>-cp310-abi3-<platform>.whl` | The Python wheels, also on [PyPI](https://pypi.org/project/hyphos/) |
| `hyphos-compliance-<version>.zip` | License notices and CycloneDX inventories |
| `release.json` | Release notes, and every download with its platform, size and SHA-256 |
| `SHA256SUMS` | Checksums of every other download |

The Rust crates are on [crates.io](https://crates.io/crates/hyphos). The command is not; it comes from the release.

## Nightly

The [nightly prerelease](https://github.com/stokker-technologies/hyphos/releases/tag/nightly) is built from `dev`
and replaced in place. Its notes show how that build's tests went.

```sh
mise use github:stokker-technologies/hyphos@nightly
```

## Platforms

CI builds and tests the command and the wheels on Linux and Windows, both x86_64, and builds the firmware on
Linux. It does not test radios or wiring, and nothing is tested on macOS.

On Linux, your user needs access to the serial device; see
[device selection](../crates/system/hyphos/README.md#device-selection). Building the Rust crate there needs
`pkg-config` and the libudev headers (`sudo apt-get install pkg-config libudev-dev` on Debian and Ubuntu).

## Older Versions

Up to 0.1.6, Hyphos was called Helios Mesh and is published as `helios-mesh`.
