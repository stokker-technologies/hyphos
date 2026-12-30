# Downloads

Each [release](https://github.com/stokker-technologies/hyphos/releases) opens with a table that links these files:

| Download | Contents |
| --- | --- |
| `hyphos-cli-<version>-x86_64-pc-windows-msvc.zip` | The `hyphos` command for Windows x64 |
| `hyphos-cli-<version>-x86_64-unknown-linux-gnu.tar.gz` | The `hyphos` command for Linux x64 |
| `hyphos-firmware-<version>-thumbv6m-none-eabi.zip` | [Feather RP2040 images](board.md#images) (UF2), their ELF files and flashing notes |
| `hyphos-compliance-<version>.zip` | Licenses, component lists, the dependency audit and the test summary |
| `SHA256SUMS` | Checksums of every other download |
| `SHA256SUMS.minisig` | The signature of `SHA256SUMS` |

The Python wheels are on [PyPI](https://pypi.org/project/hyphos/).
The Rust crates are on [crates.io](https://crates.io/crates/hyphos). The command is not; it comes from the release.

## Check a Download

Save `SHA256SUMS` beside the files you downloaded, then compare them:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

Stable releases after 0.1.9 sign `SHA256SUMS` with the key all Stokker Technologies products share. Save
`SHA256SUMS.minisig` too and check it with [minisign](https://jedisct1.github.io/minisign/):

```sh
minisign -Vm SHA256SUMS -P RWRe8Q6mgoOQfRrmgCHjIKyCuz7rWG8PdnPiffl/XED88VzbGDWEo1f0
```

GitHub attests that the Hyphos release workflow built each file, starting with the first release after 0.1.9. The
[GitHub CLI](https://cli.github.com) checks one:

```sh
gh attestation verify <file> --repo stokker-technologies/hyphos
```

## Compliance

| Folder | Contents |
| --- | --- |
| `licenses/` | The license, the trademark notice, and the licenses of every dependency |
| `components/` | One CycloneDX component list per Rust target |
| `security/` | The result of `cargo audit`, the accepted exceptions, and how to report a problem |
| `tests/` | How many tests passed on each system |

A known vulnerability stops a release unless it has an accepted exception. The release text names every one that is still open.

## Nightly

The [nightly prerelease](https://github.com/stokker-technologies/hyphos/releases/tag/nightly) is built from `dev`
and replaced in place. Its notes show how that build's tests went. It is attested but not signed. The files carry the number of the next release, but
`hyphos --version` still reports the last one, so that `hyphos new` writes projects against published crates.

```sh
mise use github:stokker-technologies/hyphos@nightly
```

## Platforms

CI builds and tests the command and the wheels on Linux and Windows, both x86_64, and builds the firmware on
Linux. It does not test radios or wiring, and nothing is tested on macOS.

## Older Versions

Up to 0.1.6, Hyphos was called Helios Mesh and is published as `helios-mesh`.
