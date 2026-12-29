# Switch and Pulse Pins

Drive the spare pins of a board that offers them. Of the ready images only the [Sidecar](../../reference/board.md#images) does: GPIO 1 is
D11 and GPIO 2 is D12.

:::caution
A pin gives at most 12 mA at 3.3 V, and that is not a cutoff. Read
[Hardware Safety](../../explanation/hardware-safety.md) before you connect a load.
:::

## Set a Pin

```rust
sidecar.configure_aux_gpio(AuxGpioId(1), AuxGpioMode::DriveHigh).await?;
sidecar.configure_aux_gpio(AuxGpioId(1), AuxGpioMode::HighImpedance).await?;
```

```python
await sidecar.set_gpio(hyphos.AuxGpioId(1), hyphos.AuxGpioMode.DRIVE_HIGH)
await sidecar.set_gpio(hyphos.AuxGpioId(1), hyphos.AuxGpioMode.HIGH_IMPEDANCE)
```

```sh
hyphos --node 100002 gpio 1 high
hyphos --node 100002 gpio 1 high-z
```

## Pulse a Pin

The board times the pulse, from 1 ms to 60 seconds:

```rust
let pulse = sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_millis(250)).await?;
pulse.completed().await?;
```

```python
from datetime import timedelta

pulse = await sidecar.pulse_gpio(hyphos.AuxGpioId(1), timedelta(milliseconds=250))
await pulse.completed()
```

```sh
hyphos --node 100002 gpio-pulse 1 250
```

The Sidecar's pins idle high through a pull-up, so a pulse pulls the pin low, then releases it. On a pin without a pull-up, the pulse
drives high, then low. The pin always ends at its idle level, not at the mode you set before.

You can [cancel a pulse](long-work.md#cancel), and pulse both pins at once. Setting a pin while it pulses waits for the pulse to end.

## See What a Board Allows

`status` reports each pin's access beside its mode: not allocated, reserved, input only or push-pull. A refused call names the pin and
the reason, and changes nothing.
