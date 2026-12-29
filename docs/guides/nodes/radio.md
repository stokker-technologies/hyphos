# Choose a Radio Band

The images transmit in the European 869.4–869.65 MHz band at 10 dBm. Outside Europe, choose a band that your local rules allow before you
power a radio board.

## Set the Band

In your workspace, open `board/src/radio.rs` and find `LoraLink::new(lora)`. Replace it with your own configuration:

```rust
const RADIO: LoraConfig = LoraConfig {
    band: Band {
        center_hz: 869_525_000,
        width_hz: 250_000,
        max_erp_dbm: 27,
        duty_cycle_permille: 100,
    },
    power_dbm: 10,
}
.validated();

LoraLink::with_config(lora, RADIO)
```

These are the default values; put your band's in their place. Import `Band` and `LoraConfig` from `hyphos_core::link`.

| Field | Meaning |
| --- | --- |
| `center_hz` | The channel's centre frequency |
| `width_hz` | The band's width; the channel needs 250 kHz |
| `max_erp_dbm` | The most radiated power the band allows |
| `duty_cycle_permille` | The share of each hour the radio may transmit, in thousandths; `1000` for no limit |
| `power_dbm` | Output power, from -4 to 17 |

`validated()` fails the build if the power exceeds the band's limit or the radio's. The rules themselves are yours to check.

## Flash Every Board

Boards hear each other only on the same band. Build and flash the gateway and every node with the same change.

## Expect the Duty Cycle

The node counts its own time on air and waits before a transmission that would exceed the band's limit. After a burst, calls slow down to a
steady rate. [The Mesh](../../explanation/mesh.md) says more.
