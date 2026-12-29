---
title: Hyphos
description: Write operations for RP2040 boards in Rust, then call them by name over USB or LoRa.
---

Hyphos turns microcontroller boards into nodes you call by name. You write a node's operations in Rust, flash it, and
call them from Python, Rust or a terminal, over USB or across a field by radio.

```sh
hyphos --node 100004 call hyphos.blink.set '{"on": true}'
```

![A gateway's screen with its last call, round-trip time and two nearby devices](screenshots/gateway-dark.png)

## Start Here

- **New to Hyphos?** [Install it](getting-started/installation.md), then put two boards on the air in the
  [Quickstart](getting-started/quickstart.md).
- **Writing firmware?** Follow [Build Your First Node](tutorials/first-node.md). It needs no board until the last step.
- **Writing host software?** Set up [Rust](guides/sdks/rust.md) or [Python](guides/sdks/python.md), then
  [connect to a node](guides/hosts/connect.md).
- **Looking something up?** See the [command line](reference/cli.md), the [Python API](reference/python.md), the
  [Rust API](reference/rust.md) or the [Feather board](reference/board.md).

## What It Does

| | |
| --- | --- |
| **Describe itself** | A node carries its operations with their schemas, so a host calls one it has never seen. [Call Operations](guides/hosts/operations.md) |
| **Work for a while** | A pulse or a motor move is timed on the board. Wait for it or cancel it. [Long Work](guides/hosts/long-work.md) |
| **Take one writer** | The first write leases the node; everyone else can still read. [Leases](guides/hosts/leases.md) |
| **Reach further** | A gateway on USB forwards calls to the other boards over LoRa. [The Mesh](explanation/mesh.md) |
| **Refuse bad wiring** | Two devices on one pin fail the build, not the board. [Declare Hardware](guides/nodes/hardware.md) |
| **Test without a board** | Run a node's handlers in a unit test, or the whole node on your computer. [Test a Node](guides/nodes/test.md) |

Hyphos is open source under Apache-2.0. It is young: a release can change the API, and your computer and every board must
run the same wire version, so update them together.
