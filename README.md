# Hyphos

[![Release](https://img.shields.io/github/v/release/stokker-technologies/hyphos)](https://github.com/stokker-technologies/hyphos/releases)
[![CI](https://github.com/stokker-technologies/hyphos/actions/workflows/ci.yml/badge.svg)](https://github.com/stokker-technologies/hyphos/actions/workflows/ci.yml)
[![CI / Nightly](https://github.com/stokker-technologies/hyphos/actions/workflows/nightly.yml/badge.svg)](https://github.com/stokker-technologies/hyphos/actions/workflows/nightly.yml)
[![crates.io](https://img.shields.io/crates/v/hyphos)](https://crates.io/crates/hyphos)
[![PyPI](https://img.shields.io/pypi/v/hyphos)](https://pypi.org/project/hyphos/)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

<img src="https://stokkertechnologies.ch/logo.svg" height="256" alt="Stokker Technologies Mark">

[Website](https://github.com/stokker-technologies/hyphos) ·
[Getting Started](#quick-start) ·
[Tutorials](examples/feather/board/README.md#authoring-a-node) ·
[Examples](#interfaces) ·
[Documentation](crates/system/hyphos/README.md)

**Control embedded nodes over USB and LoRa from Rust or Python.**

Hyphos connects an engineering workstation to RP2040 boards that run the
operations you write for them. Connect a node directly over USB, or use a
Gateway to reach nodes over LoRa. The firmware owns timing, queued work,
cancellation, and cleanup; your application calls operations by name or typed.

## Features

- **USB And LoRa Control** [host]

  Use the same node operations through a direct USB connection or a Gateway.
  Select devices by stable six-digit IDs derived from onboard flash identity.

- **Typed Host APIs** [host]

  Discover nodes over USB, reach mesh nodes through a Gateway, and call their
  operations from Rust or Python. Python bindings include type stubs and
  asynchronous invocation handles.

- **Extensible Nodes**

  A node is a Rust type listing the operations it serves, such as
  `hyphos.gpio.pulse`, each a type with its own request, response, and
  rules; no macros. Nodes report their operations and schema fingerprints,
  the Gateway forwards operations unchanged, and hosts call them typed or by
  identifier with a JSON body.

- **Invocations On Lanes**

  Every call runs as an invocation on the node. Calls on different lanes run
  in parallel, calls on the same lane queue by priority, and hosts await
  completion or request cancellation. Execution and cleanup failures remain
  distinct in invocation results.

- **Leases**

  A node runs writes for one host at a time. The first write takes the lease,
  USB outranks a gateway, and expiry pauses while work runs; releasing the
  lease cancels its work and runs the node's `finalize`.

- **GPIO**

  The library ships one operation contract of its own: auxiliary GPIOs with
  high-impedance, high, low, and firmware-timed pulse invocations. Anything
  else, such as the example Rotator's stepper motion, is the node's own
  operations.

- **Diagnostics**

  Inspect node status and request counters, read the bounded boot-session
  journal, or record its events to JSONL. Local and remote node diagnostics
  use the same CLI command tree.

- **Firmware Authoring** [firmware]

  Declare nodes, their operations, lanes, and attached hardware in Rust, with
  plain traits and no macros. The board validates pin reservations before starting shared buses.
  See the [firmware guide](examples/feather/board/README.md#authoring-a-node)
  for a complete Sidecar implementation.

## Interfaces

### CLI

Inspect nodes, submit bounded invocations, read diagnostics, and flash compatible firmware.

#### Examples

With a Gateway attached over USB and a Sidecar in its radio network, list
the nodes, inspect one, then schedule a one-second pulse on GPIO 1:

```sh
mise run dev:cli -- nodes
mise run dev:cli -- --node <sidecar-id> status
mise run dev:cli -- --node <sidecar-id> gpio-pulse 1 1000
```

The Sidecar times an active-low pulse locally: it drives the pin low for the
duration, then cleanup releases it to high impedance with a pulled-up high idle.
The CLI waits for the pulse to finish, then releases the node's lease, which
would cancel work still running; a host that loses its connection instead
leaves the pulse running. GPIO 1 is D11 on
the built-in Sidecar image; check the
[hardware and GPIO limits](examples/feather/board/README.md#hardware-and-gpio-safety)
before connecting a load.

### Python

Use typed discovery and asynchronous invocation handles from the native Python extension.

#### Examples

Install the local extension after the build:

```sh
mise run dev:python
```

Run this example with a directly attached Sidecar (the example node that
serves the GPIO operations). It discovers that node, starts a 250 ms pulse,
and waits until execution and cleanup have finished:

```python
import asyncio
from datetime import timedelta

import hyphos


async def main():
    devices = await hyphos.discover("hyphos.sidecar")
    if not devices:
        raise RuntimeError("Connect a Sidecar over USB")
    sidecar = await devices[0].connect()
    assert isinstance(sidecar, hyphos.NodeHandle)

    invocation = await sidecar.pulse_gpio(
        hyphos.AuxGpioId(1), timedelta(milliseconds=250)
    )
    result = await invocation.completed()
    print(result)


asyncio.run(main())
```

The [host contracts](crates/system/hyphos/README.md#python-host-api)
describe result handling and gateway connections. The
[Python acceptance stories](crates/system/hyphos-python/tests/acceptance/)
exercise native exports, discovery errors, and asynchronous behavior without
physical devices. This pulse example requires the matching board and firmware.

The [Rotator sweep](examples/feather/nodes/rotator/sweep.py) configures and
homes both axes, then sweeps them together, calling the Rotator's own
`hyphos.rotator.*` operations by name. It controls physical hardware; read the
[motor setup](examples/feather/board/README.md#motor-setup) before running it.

### Rust

Use the public facade for typed host control and firmware authoring.

#### Examples

Inside an async application using the `hyphos` crate:

```rust
use hyphos::prelude::*;
use std::time::Duration;

let devices = hyphos::discover_identifier("hyphos.sidecar").await?;
let device = devices.first().ok_or(hyphos::Error::DeviceNotFound)?;
let ConnectedNode::Generic(sidecar) = device.connect().await? else {
    unreachable!("discovery rechecks the node kind")
};

let invocation = sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_millis(250)).await?;
let result = invocation.completed().await?;
assert!(result.cleanup_error.is_none());
```

See the [Rust host API](crates/system/hyphos/README.md#rust-host-api)
for discovery, typed gateway scans, operation ownership, and cancellation.

### Firmware

Built-in images target Feather RP2040 boards with RFM95 radios:

| Role | Attached Hardware | Purpose |
| --- | --- | --- |
| Gateway | TFT FeatherWing V2 | USB attachment and LoRa coordination |
| Rotator | Motor FeatherWing | Two stepper axes |
| Sidecar | OLED FeatherWing | Two independent GPIOs on D11 and D12 |
| Blink | None | Onboard red LED; the starter node of `hyphos new` |

#### Examples

On Linux, build and package one profile:

```sh
mise run build --profile dev
mise run package --profile dev
```

`target/package/dev/linux-x86_64/rust/firmware/hyphos-firmware-feather-rp2040.zip` contains
the UF2 images, their matching ELF files in `debug/`, flashing instructions,
and the Apache-2.0 license.
Individual UF2s also remain in `target/package/dev/linux-x86_64/rust/firmware/` for local use. Packaging
consumes the existing build; it does not compile firmware again.

For a blank board, hold BOOTSEL while connecting USB. Copy the role's UF2 to
its mounted `RPI-RP2` volume, or use the CLI with exactly one such volume present:

```sh
mise run dev:cli -- flash target/package/dev/linux-x86_64/rust/firmware/hyphos-node-sidecar.uf2
```

Flash one physical board at a time. An already-running, compatible node can
be selected with `--device <id>` to restart into its bootloader and flash.
Read the [flashing guide](examples/feather/board/README.md#firmware-packages-and-flashing)
before updating boards across a protocol change.

## Quick Start

Hyphos is pre-1.0. Linux and Windows have native CI coverage; Linux also
builds the RP2040 firmware. Every path below needs only
[mise](https://mise.jdx.dev), which installs the pinned tools.

### Write Your Own Nodes

`hyphos new` creates a firmware workspace with a blink node, a gateway, and
the board support they use. This runs it from the latest release without a checkout:

```sh
mise x 'github:stokker-technologies/hyphos[asset_pattern=hyphos-cli-*]' -- hyphos new my-firmware
cd my-firmware
mise trust && mise install
mise run test
mise run build
```

The generated README continues with flashing a board and calling the node.

### Work From Source

Linux Rust packaging needs `pkg-config` and the libudev development headers.
On Debian or Ubuntu, install them with
`sudo apt-get install pkg-config libudev-dev`. CI installs these prerequisites
only for Rust packaging through `mise run ci:prerequisites -- --firmware`. The
`package:rust` task selects the pinned firmware converter on Linux, including
when called through `package` or a local release rehearsal.

```sh
git clone https://github.com/stokker-technologies/hyphos.git
cd hyphos
mise trust
mise run prepare
mise run build --profile dev
mise run dev:cli -- --help
```

The help command needs no hardware. To inspect an already-flashed node,
connect it over USB and run:

```sh
mise run dev:cli -- status
mise run dev:cli -- describe
```

With one attached node, selection is automatic. With multiple nodes, the
single Gateway takes precedence; otherwise use `--device <six-digit-id>` or
`--port <serial-port>`. Add `--node <six-digit-id>` to address a remote node
through a Gateway. See [device selection](crates/system/hyphos/README.md#device-selection)
for examples and Linux serial permissions.

For a blank board, follow [Firmware](#firmware). Hardware must match the image's
declared attachments, and RFM95 radios need suitable antennas before power-up.
The [board guide](examples/feather/board/README.md)
owns wiring and electrical precautions.

For contributor setup, task outputs, and validation, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Contributing

Bug reports, focused fixes, hardware observations, and examples are welcome.
See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, validation, and pull requests.

## About

Hyphos is developed by [Stokker Technologies](https://github.com/stokker-technologies).

Hyphos is in active development before 1.0. Pin the revision you use and
expect API changes before 1.0. The wire protocol requires
an exact version match between host software and every participating board.

Native Linux and Windows CI validates host behavior and wheel imports. Linux
cross-compiles every firmware image. These checks do not establish
physical RF or electrical behavior, and macOS is not certified by CI.

Stable releases provide [CLI and firmware downloads](https://github.com/stokker-technologies/hyphos/releases),
[PyPI wheels](https://pypi.org/project/hyphos/), and [Rust libraries](https://crates.io/crates/hyphos).
Use `hyphos = "0.1"` in Cargo or `uv add hyphos` for Python. Install the `hyphos` command with
[mise](https://mise.jdx.dev) by adding it to the project's `mise.toml`, with a release version or `nightly`:

```toml
[tools."github:stokker-technologies/hyphos"]
version = "nightly"
platforms.windows-x64 = { asset_pattern = "hyphos-cli-*-x86_64-pc-windows-msvc.zip" }
platforms.linux-x64 = { asset_pattern = "hyphos-cli-*-x86_64-unknown-linux-gnu.tar.gz" }
```

```sh
mise install
hyphos --version
```

Hyphos was called Helios Mesh up to v0.1.6, which is published as `helios-mesh` on PyPI and crates.io;
the `hyphos` names start with the release after it.

A Python project keeps `uv` and this entry in one `mise.toml` and the `hyphos` package at the same version in
`pyproject.toml`. `hyphos new <directory>` writes a firmware workspace whose `mise.toml` already pins the
command to the release that created it.

Each release ships the same file layout as Dokime and Harmos:

| Download | Contents |
| --- | --- |
| `hyphos-cli-<version>-<target>.tar.gz` / `.zip` | The `hyphos` command with `LICENSE`, `README.md`, `CHANGELOG.md`, `NOTICE` and `THIRD-PARTY-NOTICES` |
| `hyphos-firmware-<version>-thumbv6m-none-eabi.zip` | Feather RP2040 UF2 images, their ELF files and flashing notes |
| `hyphos-<version>-cp310-abi3-<platform>.whl` | The Python wheels also published to PyPI |
| `hyphos-compliance-<version>.zip` | License notices and CycloneDX inventories of the locked Cargo graph per target |
| `release.json` | Release notes and a manifest of every download with its kind, platform, URL, size and SHA-256 |
| `SHA256SUMS` | Checksums of every other download |
The mutable [nightly prerelease](https://github.com/stokker-technologies/hyphos/releases/tag/nightly)
contains a release-profile build of changed `dev`; its notes record independent suite results.

Follow [issues](https://github.com/stokker-technologies/hyphos/issues)
for development discussions. GitHub is authoritative;
[GitLab](https://gitlab.com/stokker-technologies/open-source/hyphos)
is a one-way mirror with CI disabled.

Hyphos is licensed under [Apache-2.0](LICENSE).
