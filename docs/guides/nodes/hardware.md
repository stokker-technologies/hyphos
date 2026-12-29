# Declare Hardware

Tell the build what is wired to the board, so that two devices on one pin fail to compile. This guide uses the Feather support code that
`hyphos new` puts in `board`.

## List the Peripherals

In the node's `src/main.rs`, name everything attached:

```rust
type Peripherals = (Optional<LoraRadio>, Required<MotorFeatherWing>);

const HARDWARE: Hardware = Hardware::new::<Peripherals>();
```

- `Required`: without it, the node refuses its own operations as unavailable and still answers `status` and `describe`.
- `Optional`: the node carries on without it.

The order is the boot order: initialize each one in `main` in the same order, as the starter does with the radio. Declare everything that
is physically there, even a card slot you never use.

## Use the Red LED or a Spare Pin

```rust
const OUTPUT: Auxiliary = Auxiliary::PushPull {
    initial: AuxGpioMode::HighImpedance,
    drive: Drive::Ma12,
    pull: Pull::Up,
};

const HARDWARE: Hardware = Hardware::new::<Peripherals>().red_led().auxiliary(AuxGpioId(1), OUTPUT);
```

Take each once at start with `board.take_red_led()` and `board.take_auxiliary(AuxGpioId(1))`. Auxiliary pins 1 to 4 are D11, D12, D24 and
D25. To let hosts switch them, serve the library's `gpio::Configure` and `gpio::Pulse` operations, as the
[Sidecar](https://github.com/stokker-technologies/hyphos/blob/dev/examples/feather/nodes/sidecar/src/lib.rs) does.

## Add Your Own Device

Give each device one file in `board/src/wings`, with its wiring and its driver. Implement `Peripheral`:

```rust
impl Peripheral for SoilSensor {
    const METADATA: Metadata = Metadata::new("acme.soil_sensor", "Soil sensor");
    const CLAIMS: &'static [Claim] = &[
        Claim::I2c { address: 0x36 },
        Claim::Pin { role: Role::D10, safe: Level::PullUp, needs: Capabilities::DIGITAL },
    ];
    const ELECTRICAL: Electrical = Electrical::LOGIC_3V3.drawing(15);

    type Resources = SoilSensorResources;
    type Ready = SoilSensorResources;
    type Fault = ();

    async fn initialize(mut resources: SoilSensorResources) -> Outcome<SoilSensorResources, ()> {
        if resources.detect().await { Outcome::Ready(resources) } else { Outcome::Absent }
    }
}
```

`CLAIMS` lists every pin and bus address the device uses, each pin with the level that is safe while nobody drives it. A pin's safe level can
be a pull-up, a pull-down or high impedance; the board never drives an idle pin. Then hand the device its pins and buses in `Board::start`,
as `src/feather.rs` does for the OLED wing.

For another jumper setting on a wing that is already there, change the roles in its file.

## What Fails the Build

- a pin or an I2C address claimed twice
- a pin the board lacks or keeps for its buses
- a pin without a capability the device needs
- a logic voltage that does not match
- more than 500 mA in total

The build checks your declaration, not your wiring. [Hardware Safety](../../explanation/hardware-safety.md) explains what that leaves to
you, and [Feather Board](../../reference/board.md) lists the pins.
