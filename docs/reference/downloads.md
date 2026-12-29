# Downloads

Each [release](https://github.com/stokker-technologies/hyphos/releases) has the same files:

| Download | Contents |
| --- | --- |
| `hyphos-cli-<version>-<target>.tar.gz` / `.zip` | The `hyphos` command |
| `hyphos-firmware-<version>-thumbv6m-none-eabi.zip` | [Feather RP2040 images](board.md#images) (UF2), their ELF files and flashing notes |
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

## Older Versions

Up to 0.1.6, Hyphos was called Helios Mesh and is published as `helios-mesh`.
