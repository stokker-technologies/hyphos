# Feather RP2040 Board And Firmware

The board support that the example nodes and `hyphos new` use. Hardware, wiring and flashing are documented in
[`docs/`](../../../docs/index.md); this page shows where the code is.

## Layout

The crate is organized by physical board, one file each with its pins, its
peripheral declaration, its driver and, inside an `rp2040` module, the RP2040
side that touches pads and buses:

| Path | Contents |
| --- | --- |
| `src/feather.rs` | The Feather itself: header pin map, `Board::start`, the pad plan that quiesces every header pad, the red LED, restart and pad parking |
| `src/radio.rs` | The onboard RFM95: peripheral declaration, reset and interrupt lines, SPI device and LoRa link |
| `src/wings/oled.rs` | OLED FeatherWing: declaration, SH1107 panel driver, resources |
| `src/wings/tft_v2.rs` | TFT FeatherWing V2: declaration, ILI9341 panel and TSC2007 touch driver, resources |
| `src/wings/motor/` | Motor FeatherWing: declaration (`mod.rs`), PCA9685 driver, stepper engine, motion planning |
| `src/hardware.rs` | `Hardware`: the pad plan derived from what an image's peripherals claim, plus the red LED and auxiliary GPIOs |
| `src/auxiliary.rs` | Auxiliary GPIO allocation, authorization and pads |
| `src/bus.rs` | Shared I2C and SPI buses and the RP2040 I2C1 baud fix |
| `src/display/` | The status pages every screen wing shows, and their projection from node snapshots |
| `src/usb.rs`, `src/status_led.rs` | USB CDC with bootloader entry, and the status pixel |

Nodes live beside it in `examples/feather/nodes/`, one crate per node with its
library (`src/lib.rs`, testable on the host) and its RP2040 image
(`src/main.rs`).

## Hardware And GPIO Safety

[Pins, wings and images](../../../docs/reference/board.md) · [Declare hardware](../../../docs/guides/nodes/hardware.md) ·
[What the checks cover, and what they do not](../../../docs/explanation/hardware-safety.md)

## Motor Setup

[Motors](../../../docs/reference/board.md#motors)

## Identity, Indicators, And Radio

[Status light and identity](../../../docs/reference/board.md#status-light) · [Choose a radio band](../../../docs/guides/nodes/radio.md)

## Firmware Packages And Flashing

[Flash a board](../../../docs/guides/flash.md) · [Release images](../../../docs/reference/downloads.md)

### Maintenance Contract

[The parts of USB that every image must keep](../../../docs/reference/wire.md#maintenance-contract)

## Authoring A Node

[Build your first node](../../../docs/tutorials/first-node.md) · [Write operations](../../../docs/guides/nodes/operations.md) ·
[Test a node](../../../docs/guides/nodes/test.md)

## Request Pipeline

[Request order, leases and replay](../../../docs/explanation/architecture.md#request-pipeline)

## Runtime Topology

[Cores, priorities and stack](../../../docs/explanation/architecture.md#runtime-topology)

## Field Debugging

[Troubleshooting](../../../docs/guides/troubleshooting.md) · [Hardware bench](../../../docs/guides/hardware-bench.md)
