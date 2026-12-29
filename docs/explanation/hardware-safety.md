# Hardware Safety

Hyphos stops many wiring mistakes before they reach a board. It cannot see the wires, so some remain yours to avoid.

## What the Build Checks

Firmware declares every device on the board: its pins, bus addresses, voltage and current. The build fails when two devices claim one pin, when
an address is taken twice, when voltages do not match or when the devices need more current than the board has.

The declaration states what you wired. It does not detect it. A device that answers on the bus proves only that something answers there.

## What the Board Does

- At start it holds every header pin at its declared safe level before it opens a bus. A chip select left floating can make an
  unconfigured display disturb the radio.
- It never drives an idle pin; safe levels are pull-ups, pull-downs or high impedance.
- It sets a pin's level before it turns the output on, so there is no glitch.
- When a lease ends or before a restart, work is cancelled and cleaned up, and the pins return to their safe levels.
- A command for a pin the firmware did not allocate is refused and changes nothing.

## What Remains Yours

Firmware cannot:

- prove that the wiring matches the declaration
- detect a short circuit, or protect against too much voltage
- limit the current: 12 mA is a pin's drive strength, not a cutoff
- protect a device that you plug in while the power is on
- control the pins before it runs, during power-up and in the bootloader

A load that must stay off when the firmware is not running needs its own circuit: a pull resistor, a driver with a default-off input, or
an isolated relay. Never connect a motor or a relay coil to a pin directly.

## Motors

The Rotator's positions are estimates counted from the last home. After a restart it does not know where its axes are. Set home first, keep
clear of moving parts, and add limit switches or a hardware stop where a wrong move could hurt someone or break something.

## Radio

Fit an antenna before you power a radio board, and use a [band](../guides/nodes/radio.md) that is legal where you are.
