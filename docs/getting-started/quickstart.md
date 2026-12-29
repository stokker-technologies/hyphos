# Quickstart

Flash two boards with ready images and light an LED on one through the other. It takes a few minutes.

## Before You Start

- The [`hyphos` command](installation.md).
- Two [Feather RP2040 boards with an RFM95 radio](../reference/board.md), an antenna on each, and a USB cable. With one
  board, stop after step 2.
- `hyphos-firmware-<version>-thumbv6m-none-eabi.zip` from the
  [release](https://github.com/stokker-technologies/hyphos/releases/latest) that matches your command, unpacked.

:::caution
Fit the antenna before you power a radio board. The images transmit in the European 869.4–869.65 MHz band; elsewhere,
[choose a band](../guides/nodes/radio.md) that local rules allow.
:::

## 1. Flash the Blink Node

A new board has no Hyphos yet, so its bootloader takes the image. Hold **BOOTSEL** while you plug the board in, then:

```sh
hyphos flash hyphos-node-blink.uf2
```

The board restarts as a node. Read the six-digit ID it gave itself:

```sh
hyphos status
```

The first line reads `node=100004 identifier=hyphos.blink`, with your board's ID in place of `100004`.

## 2. Call It

```sh
hyphos call hyphos.blink.set '{"on": true}'
```

The red LED lights and the command prints the answer:

```json
{
  "on": true
}
```

## 3. Flash the Gateway

Unplug the blink board and power it from anywhere: a charger or a battery will do. Plug in the second board with **BOOTSEL**
held:

```sh
hyphos flash hyphos-node-gateway.uf2
```

## 4. Call Across the Air

Ask the gateway which nodes it hears. Finding a new one can take a few seconds.

```sh
hyphos nodes
```

![The nodes a gateway reaches, each with its ID, identifier and when it was last heard](../screenshots/command-nodes-dark.png)

Add `--node` to any command and the gateway carries it to that board:

```sh
hyphos --node 100004 call hyphos.blink.set '{"on": false}'
```

## Next

- [Connect to a node](../guides/hosts/connect.md) from Python or Rust.
- [Build Your First Node](../tutorials/first-node.md) replaces the blink image with yours.
- [How Hyphos Works](../explanation/how-hyphos-works.md) explains nodes, gateways and operations.
