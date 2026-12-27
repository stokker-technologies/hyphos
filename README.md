<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logos/transparent-on-dark.svg">
    <img src="assets/logos/transparent-on-light.svg" width="140" alt="">
  </picture>
  <br>
  Hyphos
</h1>

<p align="center">
  <b>Call your hardware by name.</b><br>
  Write operations for RP2040 boards in Rust, then call them over USB or LoRa from Python, Rust or a terminal.
</p>

<p align="center">
  <a href="https://github.com/stokker-technologies/hyphos/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/stokker-technologies/hyphos"></a>
  <a href="https://github.com/stokker-technologies/hyphos/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/stokker-technologies/hyphos/ci.yml?branch=dev&label=CI"></a>
  <a href="LICENSE"><img alt="Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue"></a>
</p>

<p align="center">
  <a href="#write-a-node"><b>Write a node</b></a> ·
  <a href="#python">Python</a> ·
  <a href="#rust">Rust</a> ·
  <a href="examples/feather/board/README.md">Board guide</a> ·
  <a href="crates/system/hyphos/README.md">Host API</a>
</p>

<table>
<tr>
<td width="50%"><img src="docs/screenshots/gateway-dark.png" alt="A gateway's screen with its last call, round-trip time and two nearby devices"></td>
<td width="50%"><img src="docs/screenshots/gateway-nearby-dark.png" alt="The gateway's page for a nearby rotator, seen just now"></td>
</tr>
</table>

## Terminal

Plug in a board and call it. One with a gateway image reaches the others over LoRa.

```sh
hyphos call hyphos.blink.set '{"on": true}'                 # the board on USB
hyphos nodes                                                # who the gateway can reach
hyphos --node 100004 call hyphos.blink.set '{"on": true}'   # a board across the field
```

Every board has a six-digit ID of its own. [Choosing a device →](crates/system/hyphos/README.md#device-selection)

## Python

The same call, from a script.

```python
import asyncio
import hyphos

async def main():
    gateway = await hyphos.GatewayNode.connect(hyphos.DeviceSelector.only())
    blink = gateway.remote(hyphos.NodeId(100004))

    print(await blink.operation("hyphos.blink.set", {"on": True}))

    for operation in await blink.operations():
        print(operation["identifier"], operation["description"])

asyncio.run(main())
```

Nodes describe their own operations, so there is nothing to generate or register.
[Python API →](crates/system/hyphos/README.md#python-host-api)

## Rust

By name with JSON, or typed with the node's own crate.

```rust
use hyphos::prelude::*;
use hyphos_node_blink::Set;

let gateway = GatewayNode::connect(DeviceSelector::Only).await?;
let blink = gateway.remote(NodeId(100_004));

blink.operation("hyphos.blink.set", &serde_json::json!({ "on": true })).await?;
let state = blink.call::<Set>(&Set { on: false }).await?;
```

[Rust API →](crates/system/hyphos/README.md#rust-host-api)

## Write a Node

An operation is a Rust type. A node handles it. No macros.

```rust
impl Operation for Set {
    type Request = Self;
    type Response = State;
    const METADATA: Metadata = Metadata::new("hyphos.blink.set", "Set")
        .description("Turns the LED on or off.");
    const WRITE: bool = true;
}

impl<L: OutputPin + 'static> Handle<Set> for Blink<L> {
    async fn call(&self, _cx: &Context<'_, Self>, request: Set) -> Result<State, RequestError> {
        self.set(request.on)
    }
}
```

`hyphos new` starts a workspace with this node, a gateway and the board support, tests included:

```sh
hyphos new my-firmware
cd my-firmware
mise trust && mise install
mise run test
mise run build
```

The gateway forwards calls unread, so a new operation never needs a new gateway.
[Authoring a node →](examples/feather/board/README.md#authoring-a-node)

## Long Work

A pulse or a motor move is timed on the board. Wait for it, or cancel it and the node cleans up.

```python
pulse = await sidecar.pulse_gpio(hyphos.AuxGpioId(1), timedelta(seconds=10))
await pulse.cancel()  # the pin returns to its idle level
```

Work on separate lanes, such as two motor axes, runs in parallel.
[Invocations →](crates/system/hyphos/README.md#operations-and-invocations)

## One Writer at a Time

The first write takes a lease on the node. Everyone else can still read.

```python
async with node.lease():
    await node.operation("hyphos.blink.toggle", {})
```

[Leases →](crates/system/hyphos/README.md#leases)

## Flash

Over USB, one board at a time. A new board needs its BOOTSEL button held while you plug it in, once.

```sh
hyphos flash hyphos-node-gateway.uf2                    # a new board
hyphos --device 100001 flash hyphos-node-gateway.uf2    # one that already runs Hyphos
```

Each [release](https://github.com/stokker-technologies/hyphos/releases/latest) has ready images for the
Feather RP2040 with RFM95 radio, in `hyphos-firmware-<version>-thumbv6m-none-eabi.zip`:

| Image | Adds | Does |
| --- | --- | --- |
| Gateway | TFT FeatherWing V2 | Reaches the other nodes over LoRa |
| Blink | Nothing | Lights the onboard LED |
| Sidecar | OLED FeatherWing | Switches and pulses two pins |
| Rotator | Motor FeatherWing | Moves two stepper axes |

> [!IMPORTANT]
> Fit an antenna before you power a radio board. The images transmit in the European 869.4–869.65 MHz band;
> elsewhere, [choose a band](examples/feather/board/README.md#identity-indicators-and-radio) that local rules allow.

Read [wiring and GPIO safety](examples/feather/board/README.md#hardware-and-gpio-safety) before you connect a load.

## Install

| | |
| --- | --- |
| **Command** | `mise use -g github:stokker-technologies/hyphos` |
| **Python** 3.10+ | `uv add hyphos` |
| **Rust** | `cargo add hyphos` |

For Linux and Windows on x86_64. The command comes through [mise](https://mise.jdx.dev), or straight from the
[latest release](https://github.com/stokker-technologies/hyphos/releases/latest).

Hyphos is young: the API still changes, and your computer and every board must run the same wire version, so
update them together. [Versions, downloads and nightlies →](docs/install.md)

## Build

With mise and your [platform's build tools](CONTRIBUTING.md#development-setup):

```sh
mise trust && mise install
mise run prepare
mise run build -- --profile dev
mise run dev:cli -- --help
```

[Contributing](CONTRIBUTING.md) · [Feather example](examples/feather/README.md) · [Security](.github/SECURITY.md)

<sub>Built from scratch by [Stokker Technologies](https://stokkertechnologies.ch), [Apache-2.0](LICENSE); see [NOTICE](NOTICE) for trademarks.</sub>
