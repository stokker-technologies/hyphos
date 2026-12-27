# Feather RP2040 Board And Firmware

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

Every firmware image declares its physical attachments before the board
constructs shared buses. Declaration is an assertion about actual wiring, not
auto-detection. A successful I2C transaction cannot identify a complete wing
stack or prove that its other pins are compatible.

### Boards And Peripherals

The board and every attached device are declared as Rust types, and the
firmware does not build when they could conflict. `hyphos_core::peripheral`
defines the contract; this crate implements it for the Feather:

- `FeatherRp2040Rfm95` implements `Board`: each `FeatherWing` header role
  (`D5`, `SDA`, `A0`, ...) with its GPIO and capabilities, the 3.3 V logic
  supply, and a 500 mA current budget. The SPI and I2C pins are reserved for
  the shared buses, which a peripheral claims as `Claim::Spi` and
  `Claim::I2c`. The radio's select, reset and interrupt lines are not on the
  header.
- `LoraRadio`, `TftFeatherWing`, `OledFeatherWing` and `MotorFeatherWing`
  implement `Peripheral`: `METADATA` (a dotted identifier such as
  `adafruit.motor_featherwing`), `CLAIMS` (header pins with their safe level
  and needed capabilities, I2C addresses, a share of SPI), `ELECTRICAL`
  (tolerated logic voltage and current drawn), and `initialize`, which turns
  the move-only resources the board hands out into the ready device, or
  reports it absent or faulted.
- Each binary lists its peripherals in boot order as a tuple of `Required<P>`
  and `Optional<P>` and declares its hardware as a constant,
  `const HARDWARE: Hardware = Hardware::new::<Peripherals>();`. The build fails
  on a pin claimed twice, two devices on one I2C address, a board-reserved or
  missing pin, a pin lacking a needed capability, a voltage mismatch, or more
  current than the board supplies. Boot then initializes exactly that list
  (checked by `BootReport::declares`).
- A required peripheral that does not initialize leaves the node serving only
  runtime operations; its own operations answer `Unavailable`. An optional one
  is skipped. Rotator requires its motor wing; the radio and displays are
  optional everywhere.
- Unclaimed pins stay high impedance, and claimed pins hold their safe level
  whenever their peripheral is not driving them. Before a restart, after the
  lease's `finalize`, the board returns every header pad to its safe level.

`CLAIMS` is the only place a wing's pins are declared: `Hardware::new` derives
the pad plan from it, and `Board::start` takes the wing's pads by the same
roles. An image adds what is not a peripheral to the same constant, where a
pin that is already claimed fails the build too: `.red_led()` claims D13, and
`.auxiliary(AuxGpioId(1), ...)` allocates an auxiliary GPIO with its initial
mode, drive strength and pull. Idle pads are never driven, so the board
refuses a claim whose safe level is `Low` or `High`.

The built-in wings use their standard jumpers. For other wiring, change the
roles in the wing's file.

### Built-In Images

| Image | Declared Hardware | Auxiliary Outputs | Drive | Pull | Idle Level | Pulse Polarity |
| --- | --- | --- | --- | --- | --- | --- |
| Blink | Onboard radio, red LED (D13) | None | — | — | — | — |
| Gateway | Onboard radio, TFT FeatherWing V2 | None | — | — | — | — |
| Rotator | Onboard radio, Motor FeatherWing | None | — | — | — | — |
| Sidecar | Onboard radio, OLED FeatherWing | GPIO 1 = D11, GPIO 2 = D12 | 12 mA | Up | High (high impedance with pull-up) | Active low, then release |

Sidecar's two pins start high impedance with pull-ups. Commands can select
high impedance, push-pull high or push-pull low while retaining the pull-up.
Output drive strength is the RP2040 maximum of 12 mA; this setting is not an
overcurrent cutoff. IDs 3 and 4 address D24 and D25 but
are not allocated by any built-in image. Gateway and Rotator reject every
auxiliary GPIO command. A node's status reports `auxiliary_gpio_access`
separately from `auxiliary_gpio`, so an unavailable pin is never presented as
an available input merely because its last reported auxiliary mode is high
impedance.

### Fixed Node Hardware

Gateway uses TFT V2, Rotator uses Motor, and Sidecar uses OLED; Blink claims
only the red LED. Ordinary build
and flash tasks always use these declarations; there are no display-selection
feature flags. A different physical stack requires changing the image's
peripheral list.

```sh
mise run build -- --profile release
mise run package -- --profile release
```

Flash an existing image explicitly through
`mise run dev:cli -- flash <image.uf2>`.

### Pad Ownership

Declare every electrical participant, including an unused SD slot: its chip
select still needs a defined idle when another device uses SPI. The TFT V2
claims D9 (TFT select), D10 (data/command), D6 (touch IRQ) and D5 (SD select),
and shares SPI and I2C. A TFT and an OLED both claim D9, so an image that lists
both does not build.

Only the declared TFT, OLED and motor bundles and the red LED can be taken
from the board. They expose presence checks and panel construction without
exposing mutable raw GPIO handles. A failed presence check never tries a
different display driver and never frees pins for auxiliary use. Dropping an
unused bundle retains its idle configuration. Peripheral residents are still
explicitly spawned by the image's `main`; `board::Display::spawn` starts a
screen wing's pages.

### Status Screens

Both screen wings show one page for the node itself, then one per nearby
node, most recently seen first. Every page opens with the node's identity in
the Harmos and Dokime metadata shape: its label as the title (`Gateway`), its
dotted identifier (`hyphos.gateway`), its description and its tags, beside
the six-digit node id. A gateway learns a nearby node's label and identifier
when it describes the node; until then, and on nodes that do not route, the
page is titled `Node`.

- TFT FeatherWing V2 (`Layout::Detailed`, 320x240, Stokker dark theme): a
  raised header with label, identifier, description and tag chips (`+N` when
  they overflow), then the `Call` row and the status rows, and a footer with
  arrows and page dots. The last call's outcome is tinted: amber pending,
  green OK, red failed. Touch the left or right half to page.
- OLED FeatherWing (`Layout::Compact`, 128x64): an inverted title bar with
  the label and page position, the identifier and node id under it, then up
  to five rows. Description and tags do not fit and are left out; a failed
  call shows inverted. Buttons A and C page.

| Screen | The node itself | A nearby node |
| --- | --- | --- |
| Gateway, TFT | ![Gateway page](../../../docs/screenshots/gateway-dark.png) | ![Rotator page on the gateway](../../../docs/screenshots/gateway-nearby-dark.png) |
| Sidecar, OLED | ![Sidecar page](../../../docs/screenshots/sidecar-dark.png) | ![Gateway page on the sidecar](../../../docs/screenshots/sidecar-nearby-dark.png) |

| Last call | Pending | Failed |
| --- | --- | --- |
| Gateway, TFT | ![Gateway page with a pending call](../../../docs/screenshots/gateway-pending-dark.png) | ![Gateway page with a failed call](../../../docs/screenshots/gateway-failed-dark.png) |
| Sidecar, OLED | | ![Sidecar page with a failed call](../../../docs/screenshots/sidecar-failed-dark.png) |

`mise run screenshots` draws these pictures with the code above, from a
gateway, a rotator and a sidecar in a simulated mesh with made-up ids, and
the `hyphos` command's output from the same nodes; a review after each release
refreshes them. Both panels have only a dark theme.

### Controlling Sidecar Through Gateway

With the gateway connected over USB:

```sh
mise run dev:cli -- nodes
mise run dev:cli -- --node <sidecar-id> status
mise run dev:cli -- --node <sidecar-id> gpio 1 high
mise run dev:cli -- --node <sidecar-id> gpio 2 low
mise run dev:cli -- --node <sidecar-id> gpio 1 high-z
mise run dev:cli -- --node <sidecar-id> gpio-pulse 1 1000
```

These are ordinary node requests forwarded over LoRa; there is no separate
GPIO forwarding service. The Sidecar board checks allocation after the normal
request validation and lease admission. Direct USB commands reach the
same board check. Rejections distinguish invalid IDs, unallocated pins,
reserved pins and unsupported modes. Every rejection leaves pad state
unchanged, including a high-impedance request to a reserved pin.

#### Firmware-Timed Pulses

`NodeHandle::pulse_aux_gpio` runs `hyphos.gpio.pulse` on the selected pin's lane.
The pulse reads the pin allocation: with `Pull::Up` it drives low, awaits its
local timer, then releases to high impedance with a pulled-up high idle. With
`Pull::None` or `Pull::Down`, it drives high then low. A cancelled pulse's
cleanup returns the pin to the same idle level. Admission
returns an invocation handle; `completed()` waits through cleanup. Losing the
radio does not cancel the pulse. Ending the lease does: releasing it, or
unplugging USB when USB holds it.

```rust
use hyphos::prelude::*;
use std::time::Duration;

let gateway = GatewayNode::connect(DeviceSelector::Only).await?;
let sidecar = gateway.remote(NodeId(123_456));
let invocation = sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_secs(1)).await?;
let result = invocation.completed().await?;
assert!(result.cleanup_error.is_none());
```

Python uses `await sidecar.pulse_gpio(hyphos.AuxGpioId(1), timedelta(seconds=1))`.
Durations must be whole milliseconds from 1 through 60,000. A pin token comes
only from `Board::take_auxiliary`, once. Every drive
still checks the board's allocation. A mode change while the worker holds the
pin returns `Busy`; additional pulses can queue up to the worker's fixed bound.
The other pin remains independently controllable. After a pulse, including
cancellation cleanup, the Sidecar pin returns to its pulled-up high-impedance
idle; it does not restore the earlier mode.

A replayed radio request returns its original invocation ID without scheduling
another pulse. A host timeout leaves admission uncertain: a new request ID
would create new work. Worker history is boot-local and bounded.

### Electrical Limits

The earlier TFT investigation identified SPI contention as a likely failure
mechanism: an active chip select could let an unconfigured display consume
radio traffic and drive MISO. Firmware tests do not establish the physical
cause of damage to an individual board. The board
preserves the startup fix: park all header pads before bus creation and keep
declared active-low selects deasserted. Output transitions set the latch
before enabling the output.

This prevents firmware from authorizing contradictory uses of declared pins.
It does not prove that the connected hardware matches its declaration, detect
short circuits, handle hot-plugging, protect against overvoltage, or control
pins before firmware runs. Firmware cannot make arbitrary FeatherWings
universally safe. A protected interposer with default-disabled isolation and
appropriate fault containment is a separate hardware requirement.

The protocol version changes when the GPIO status/error encoding changes;
all participating boards and the host must use matching firmware. Each node
reports its own `Node::VERSION` as its firmware version, and its descriptor
adds the Hyphos runtime version it was built with.

## Motor Setup

The tested Rotator stack uses Adafruit Motor FeatherWing product 2927 at I2C
address `0x60` with Adafruit product 324 motors: 12 V, 350 mA, 200-step NEMA-17.
Connect motor power to the FeatherWing motor-power terminal. Each axis holds
its microstep mode, absolute speed and acceleration limits, movement and hold
duty, and electrical direction for the current boot. The host pushes these
definitions after connection. Individual invocations may request lower speed
or acceleration without changing the active limits.

Position is an open-loop estimate. Without encoders or limit switches, physical
position at boot is unknown; home every axis after every restart before
commanding movement. The Python sweep and tuning examples operate real motors.

## Identity, Indicators, And Radio

Each board derives a stable six-digit ID from its onboard flash unique ID.
The ID survives firmware updates without provisioning. The onboard NeoPixel
uses slow blue breathing for ready, a brief dim cyan tick for protocol traffic,
and three magenta pulses for identification.

The RFM95 link defaults to the EU868 sub-band 869.40–869.65 MHz
(`Band::EU868_869_4`, ERC/REC 70-03 Annex 1 band h1.6: 500 mW e.r.p., 10% duty
cycle per hour), centered at 869.525 MHz with spreading factor 7, 250 kHz
bandwidth, coding rate 4/5, and 10 dBm output power. `LoraConfig` selects
another band or power; it is checked at compile time against the band's width
and e.r.p. limit and the RFM95's continuous PA_BOOST maximum of 17 dBm (its
20 dBm mode is rated for 1% duty cycle only). The duty cycle is a property of
the band: `LoraLink` meters its own time on air with a token bucket (a short
burst, then a steady rate that keeps any hour within the allowance) and waits
before a transmission that would exceed it. Deployment outside Europe requires
choosing a band that matches local spectrum rules. Attach suitable antennas
before powering radio firmware.

## Firmware Packages And Flashing

On Linux, `mise run build` compiles the images and `mise run package` converts them to UF2 without
recompiling. The images and their archive, `hyphos-firmware-feather-rp2040.zip`, land in
`target/package/<profile>/linux-x86_64/rust/firmware/`. The archive contains:

```text
LICENSE
README.txt
hyphos-node-blink.uf2
hyphos-node-gateway.uf2
hyphos-node-rotator.uf2
hyphos-node-sidecar.uf2
debug/
  hyphos-node-blink.elf
  hyphos-node-gateway.elf
  hyphos-node-rotator.elf
  hyphos-node-sidecar.elf
```

The README identifies the profile, role hardware, and flashing procedure. ELF
files retain the exact build's symbols for diagnostics; UF2s are the flashable
images. Individual UF2s remain beside the ZIP for local flashing. A release publishes the archive as
`hyphos-firmware-<version>-thumbv6m-none-eabi.zip`. Host CLI downloads and Python
wheels remain separate. Release-level `SHA256SUMS` and `release.json` cover the
firmware archive with the other assets.

Flash one board at a time. A blank board enters BOOTSEL by holding BOOTSEL
while connecting USB. A compatible running node can enter the same mode with
`mise run dev:cli -- --device <id> restart --bootloader`. Copy the selected
role's UF2 to the mounted `RPI-RP2` volume, or run:

```sh
mise run dev:cli -- flash target/package/dev/linux-x86_64/rust/firmware/hyphos-node-sidecar.uf2
```

`hyphos build` builds a firmware package's node binaries itself: it
cross-compiles each binary for `thumbv6m-none-eabi` in release and writes
`target/hyphos/<binary>.uf2`. `hyphos flash <binary>` then takes the
binary's name in place of a path, for example
`mise run dev:cli -- build -p 'hyphos-node-*' -F firmware` followed by
`mise run dev:cli -- flash hyphos-node-sidecar`. Outside this repository,
install the same tool with mise from the GitHub release (see
[Installing Hyphos](../../../docs/install.md)) and run `hyphos build` in the firmware workspace.

`hyphos call <operation> '<json>'` invokes any operation a node serves,
custom ones included, with a JSON request shaped by its schema
(`hyphos descriptor` lists them), waits for the invocation, and prints
the JSON response.

The CLI refuses to copy unless exactly one BOOTSEL volume is mounted.
`mise run dev:cli -- --device <id> flash <image.uf2>` combines the selected
node's bootloader entry, volume wait, copy, and post-flash status check. It
uses the maintenance contract below first and falls back to the protocol
restart only for boards flashed before it.
After flashing, inspect `status`, `describe`, and, for a Gateway, `nodes`.
Protocol changes require matching hosts and firmware on every board; see
[Flashing Across A Protocol Bump](#flashing-across-a-protocol-bump).

### Maintenance Contract

Maintenance contract v1 keeps bootloader entry independent of the wire
protocol and of the request dispatcher, so any host can flash any board that
carries it. It is versioned separately from `PROTOCOL_VERSION`, and every image
must keep it unchanged:

- **Identity.** USB vendor `0xC0DE`, product `0x484E`, the `Hyphos Node`
  product prefix, and the six-digit node ID as the serial number.
- **1200 baud touch.** Setting the CDC line coding to 1200 baud enters the USB
  bootloader about 100 ms later. Opening and closing the port at 1200 baud is
  enough; the USB device stack handles it before any frame is decoded.
- **Double-tap reset.** Pressing RESET twice within 500 ms enters the USB
  bootloader. A marker in RAM that boot leaves uninitialized carries across
  the first press.

The constants live in `hyphos_protocol::usb`. Boards running firmware
from before the contract need one last flash through the protocol restart or
the BOOTSEL button; every later flash needs neither.

## Authoring A Node

### Starting A Downstream Firmware Repository

Custom nodes live in their own repository. `hyphos new <directory>`
(installed with mise) writes a workspace pinned to the installed release,
with a `mise.toml` that pins the same command and Rust and runs its `test`,
`build` and `flash` tasks. It holds a copy of this board to adapt to your
hardware, and two starter nodes copied from `examples/feather/nodes/`, named
after the directory: `nodes/blink`, two operations on the red LED with host
tests, and `nodes/gateway`. Each folder under `nodes/` is one node crate with
its own image; copy one to add a node. Its third-party versions are the ones
that Hyphos release builds with; move them together with Hyphos.

Each node declares `const VERSION: FirmwareVersion =
FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));`, so it reports its own
release; its descriptor adds the Hyphos runtime version. Operation request
and response types derive `serde`'s `Serialize` and `Deserialize` and
`postcard_schema::Schema`, so the nodes crate depends on `serde` and
`postcard-schema` (feature `derive`) directly, at the versions Hyphos uses.

### Error Boundaries

Each firmware library exports `Error` and `Result<T>`. Domain errors stay in their
own modules and become typed causes at crate boundaries. Driver connection
and boot registration return their owning crate's root error.

`hyphos_core::Error<E>` retains a flash device's concrete error without allocation;
`E` must implement `Debug` and be `'static` when wrapped at that boundary.
Invocation snapshots keep a call's error and its cleanup error separately.

Published HAL and radio errors that expose only `Debug` remain typed terminal
causes. Radio failures retain the original `lora_phy::RadioError` rather than
collapsing every cause into one marker. Root errors use `thiserror` without
requiring `std`. The Python adapter translates host errors into its existing
`HyphosError` exception hierarchy.

Native firmware tests use `defmt`'s byte-capture test runtime through development
dependencies. RP2040 images use `defmt-rtt` through the normal firmware graph.

A node implements `hyphos::Node`, and serves each operation `O` it lists
by implementing `hyphos::Handle<O>`. There are no macros, statics, or
worker tasks to write: the shared runtime owns the protocol entry points,
transport rules, replay protection, diagnostics, the worker pool, and every
invocation record. Firmware authors depend on `hyphos` with
`default-features = false` and `features = ["firmware"]`.

### Sidecar

The Sidecar holds one lock per GPIO and declares one lane per GPIO, in
[`src/lib.rs`](../nodes/sidecar/src/lib.rs):

```rust
pub struct Sidecar {
    pins: [Mutex<NoopRawMutex, Option<AuxiliaryPin>>; 2],
}

impl Node for Sidecar {
    type Config = ();
    type Operations = (gpio::Configure, gpio::Pulse);
    type Events = ();

    const METADATA: Metadata = METADATA;
    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));
    const LANES: &'static [Lane] = &[Lane::new("hyphos.sidecar.gpio_1", "GPIO 1"), Lane::new("hyphos.sidecar.gpio_2", "GPIO 2")];
}
```

Its image, `examples/feather/nodes/sidecar/src/main.rs`, declares the
OLED wing and two auxiliary pins, starts the board, initializes
Sidecar with the pins the board granted, and starts the shared runtime residents.
A pin the board did not grant stays `None`, and calls on it answer
`Unavailable`. One node instance is initialized per firmware boot.

### Node Identity And Lanes

Each implementation declares its metadata, the operations it serves, the
events it emits, and its lanes:

```rust
impl hyphos::Node for Rotator {
    type Config = ();
    type Operations = (MoveTo, MoveRelative, MoveTogether, Stop, SetHome, Configure, ReadTiming);
    type Events = ();

    const METADATA: hyphos::Metadata = hyphos::Metadata::new("hyphos.rotator", "Rotator");
    const LANES: &'static [hyphos::Lane] = &[Lane::new("hyphos.rotator.axis_1", "Axis 1"), Lane::new("hyphos.rotator.axis_2", "Axis 2")];
}
```

`METADATA.identifier` is a dotted label of at most 24 bytes; it names the
build and implies no API. `Operations` lists the operations the node serves:
the tuple's order assigns their identifiers from `0x40`, and `node.catalog`
reports them. `Node::CATALOG` is derived at compile time, so a malformed
identifier, a duplicated operation, or more than `MAX_LANES` lanes fails the
build. The runtime owns the instance's distinct `NodeId`; two Sidecars share
an identifier but have different device identities. Handlers read their
device ID through `Context::node_id()`. Live status rows are supplied through
`Node::status()`.

A lane is a unit of exclusion, such as one motor axis or one pin. `LANES`
gives each one `Metadata`; `LaneId(n)` is its zero-based index. Calls that
hold no common lane run in parallel; calls that share a lane run one at a
time, in priority order and then arrival order.

### Operation Handlers

One file per operation lives in the node's `operations/` module, such as the Sidecar's
[`pulse.rs`](../nodes/sidecar/src/operations/pulse.rs):

```rust
impl Handle<gpio::Pulse> for Sidecar {
    fn lanes(&self, request: &gpio::Pulse) -> Result<LaneSet, RequestError> {
        if !(1..=60_000).contains(&request.duration_ms) {
            return Err(RequestError::InvalidInput);
        }
        Self::lane(request.gpio)
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: gpio::Pulse) -> Result<(), RequestError> {
        let mut pin = self.pin(request.gpio)?.lock().await;
        let pin = pin.as_mut().ok_or(RequestError::Unavailable)?;
        let (active, idle) = pin.allocation().pulse_modes();
        pin.set(active)?;
        Timer::after(Duration::from_millis(u64::from(request.duration_ms))).await;
        pin.set(idle)?;
        Ok(())
    }

    // `cleanup` returns a pulse that was cut short to its idle level.
}
```

`lanes(&request)` runs at admission and names the lanes the call holds;
validation that needs no hardware belongs there, so a bad request is refused
before it queues. The default holds no lane. `call` is the work: an ordinary
async function over `&self` that returns the operation's response, which the
runtime encodes. It may finish at once, like `hyphos.gpio.configure`, or run
for minutes, like a move; either way the call is one invocation. Handlers take
`&self` because several calls run at once: state they change lives behind the
node's own locks, such as an `embassy_sync` `Mutex` per lane.

`cleanup` runs once after a call fails, times out, or is cancelled, after its
future has been dropped, and returns the hardware to a safe state. It does not
run after success. Its error is reported as the invocation's `cleanup_error`
and never replaces the call's own result.

`Context` carries the call's `invocation()`, `lanes()`, `origin()`,
`request_id()`, `node_id()`, and `diagnostics()`, the node's stored `config()`,
and two lane controls: `cancel(lanes)` cancels the work on those lanes, and
`idle(lanes).await` waits until they are free. `hyphos.rotator.stop` holds no
lane, so it never queues behind the move it stops: it cancels the axis's lane,
waits for that move's cleanup, then stops the motor itself.

`Operation::TIMEOUT` bounds one invocation's run; the default is none. Time
spent queued does not count. Expiry drops the call, runs cleanup, and fails
the invocation with `Timeout`. It is cooperative and cannot preempt
synchronous code. Sidecar's Pulse allows 61 seconds, the longest pulse plus
one second; this is a software bound, not a hardware pulse-width guarantee.

The runtime runs `WORKERS` (four) calls at once, queues up to `MAX_QUEUED`
(eight) more, and keeps the last `MAX_RECORDS` (16) invocation records. A full
queue answers `Busy`; storage never grows.

### Testing A Node Without Hardware

Two host tools ship with `hyphos-core`. `node::testing::Harness`
(feature `std`) runs a node's handlers in a unit test: `call::<O>(&request)`
admits one invocation, `status(id)` returns its snapshot with the encoded
response, and `cancel(id)` cancels it. Enable `embassy-time`'s
`generic-queue-8` and `mock-driver` and `critical-section`'s `std` in the
test's development dependencies.

`simulator::Simulator` (feature `simulator`, Linux and macOS) runs the whole
node runtime on the host behind a pseudo-terminal, so the CLI and the Python
package reach it through `--port` or `DeviceSelector.port(...)` exactly as
they would a board over USB:

```rust
use hyphos_core::simulator::Simulator;

fn main() -> std::io::Result<()> {
    let simulator = Simulator::new(Lamp::new()).open()?;
    println!("{}", simulator.port());
    simulator.run()
}
```

Put it in a host-only binary or crate beside the firmware: the feature
selects `embassy-time`'s mock driver, which the simulator advances from the
wall clock, so it never belongs in an RP2040 image. The simulated node has no
auxiliary GPIOs, keeps its configuration in memory, and exits on `restart`.

### Rotator

The Rotator owns its whole contract in `nodes/rotator/src/contract.rs`: the
`hyphos.rotator.*` operations and their request and response types, built on
the motor wing's `Mechanics`, `Microsteps`, `Power` and `Timing`. Nothing about
motion lives in the Hyphos library; hosts call these operations by name
(`node.operation("hyphos.rotator.move_to", ...)`) or typed, with the rotator
crate as a dependency. [`sweep.py`](../nodes/rotator/sweep.py) drives it from
Python.

The Rotator holds each axis (its motor endpoint, completion queue,
configuration, and position) behind one lock, on its own lane. A move holds its
axis's lane and lock until the motor reports the move settled. If it is
cancelled, cleanup sends a stop with a distinct control identity and awaits
that exact acknowledgment, so a late move completion cannot be mistaken for
it; a failed stop leaves the axis faulted until reboot. `hyphos.rotator.move_to`
and `move_relative` answer `Reached { microdegrees }`, where the axis settled,
and `hyphos.rotator.timing { lane }` reads how punctually that axis's last
completed move stepped (`Timing`), kept outside the axis lock so it never
waits on a running move.
`hyphos.rotator.move_together` holds both lanes, validates both moves under
both locks, and starts both motors at one requested instant as one invocation;
that shared deadline is not a hardware simultaneity guarantee.
`hyphos.rotator.configure` holds both lanes and checks both driver mailboxes
before changing either.

### Guaranteed Entry Points And Middleware

Describe, status, identify, diagnostics, journal, invocation status,
cancellation, restart, polling, the catalog, and the lease operations always
enter through the runtime, which owns every invocation record and the lease.
Every other operation reaches the node only through its `Operations` tuple; a
call for an operation the node does not list answers `UnknownOperation`.

Optional `before_request(&self, &mut Request)` and `after_response(&self, &mut Response)`
methods provide synchronous middleware. Request rewriting runs before origin,
lease, and replay checks, so those gates see the rewritten request.
Use middleware for bounded inspection or transformation; put long work in operations.
See [Request Pipeline](#request-pipeline) for ordering.

### Adding A Node Or Operation In A Fork

1. Declare each new operation as a type implementing `hyphos::Operation`:
   a `METADATA` with a dotted identifier, `type Request` and `type Response`
   deriving `Serialize`, `Deserialize`, and `Schema`, and any rule constants
   that differ from the defaults (`USB`, `MESH`, `WRITE`, `PRIORITY`,
   `TIMEOUT`). Its key and fingerprint derive at compile time.
2. Copy `examples/feather/nodes/blink` to a new folder under
   `examples/feather/nodes/` and rename its package. Its `src/lib.rs` holds the
   node, with an `operations/` module of one `Handle<O>` file per operation
   once it has several. Set
   `METADATA` to a new dotted identifier, list its operations in `Operations`,
   and declare its `LANES`. Hold its hardware as normal Rust fields behind
   locks.
3. In its `src/main.rs`, declare the complete hardware assembly,
   take each resource once, compose the runtime and the link manager into
   statics, and end in `Firmware::new(runtime, links).run().await`. Add the crate to the
   workspace members and its name to the firmware packaging. Its `build.rs` calls
   `hyphos_build::configure()`, which writes the RP2040 `memory.x` and
   links the image with `cortex-m-rt` and `defmt`.
4. Hosts need no rebuild to reach the node: it connects as
   `ConnectedNode::Generic`, and `NodeHandle::call` (Rust) or
   `operation` by name (Rust, Python) drives its
   operations. The Gateway forwards operations without changes. A typed host
   wrapper in `hyphos` and Python is optional.

The Rust catalogs contain registrations; behavior lives in added sibling files.
There are no TOML node, request, response, or wing data catalogs.

## Request Pipeline

`hyphos-core::node::Runtime<N, F, P>` owns one node definition, storage, replay,
the lease, diagnostics, and transport response queues. Splitting it
yields one runner and shareable transport handles. USB and mesh enter the same
runner; a node cannot replace the shared dispatcher by serving operations.

### Request Order

1. Record request activity and validate the exact protocol version.
2. Invoke `Node::before_request`. It may reject or rewrite the request.
3. Apply origin restrictions to the resulting request.
4. Record transport activity and apply the lease: a write may take it, which runs
   `Node::initialize`, or take it over, which ends the old lease first.
5. Resolve duplicate radio requests through the replay cache.
6. Answer `NotFound` for another node's request; a routing link manager sends
   those over the radio before they reach the runtime.
7. Answer shared entry points, or dispatch to the node's `Handle<O>` for the resolved operation.
8. Persist any staged configuration before returning its response.
9. Invoke `Node::after_response`, update diagnostics, and publish the correlated response.

Response middleware also sees rejections. Request middleware is synchronous and
must remain bounded. It executes on retries before replay lookup, so it must not
perform physical work or rely on exactly-once execution. Put physical effects in
operation handlers. A rewritten read cannot bypass the lease, and a rewritten
mesh request cannot bypass USB-only restrictions; both are regression-tested.

### Shared Entry Points

Describe, status, identify, diagnostics, journal, invocation status, cancellation,
restart, polling, the catalog, and the lease belong to the runtime on every node. Describe
takes the identifier from `Node::METADATA` and each peripheral's state from the sealed boot report;
`node.peripheral` names one peripheral;
`node.catalog` reports the node's operations and events, one page at a time; and
`node.descriptor` serves the node's descriptor (`Node::METADATA`, `Node::LANES`, the declared
peripherals and every operation and event with its schemas) in windows serialized on demand,
so the node holds no encoded copy. Status includes board GPIO
allocation separately from current modes. Invocation status and cancellation
read the runtime's invocation records, whatever operation started them.

Node operations, GPIO included, are served by the node. The runtime resolves an
operation call's identifier through `Node::CATALOG`, checks its fingerprint
check byte and admission, decodes the request, calls the node's `Handle<O>`,
and encodes the response. An identifier the node does not serve answers
`UnknownOperation`. Gateway brokerage requires a routing link manager.

### Origin Restrictions

Gateway roster requests are direct-USB-only. Runtime and node operation
requests can arrive over USB or radio as their operation rules allow. Version and origin refusals do not trust event
acknowledgment claims. Transport origin is supplied by the link manager,
not accepted from the caller's payload.

### Leases And Lifecycle

Writes need the node's lease; reads stay open. A write on a free node takes the
lease for its caller (a USB host, or a gateway in one boot session), every
command from the holder renews it, and it expires after 60 s of silence by
default. Expiry is frozen while any invocation runs. USB takes the lease from a
gateway, never the reverse; a rebooted gateway reclaims its own lease on its
next write; any other write answers `Leased { holder }`. See the host
[lease contract](../../../crates/system/hyphos/README.md#leases) for the operations.

A lease is the node's activation, as in Harmos. `Node::initialize(holder)` runs
when a caller takes the lease, before its first write runs; an error refuses
that write. `Node::finalize(end)` runs exactly once after every attempted
`initialize`, with the reason it ended: `Released`, `Expired`, `TakenOver`,
`Disconnected`, `InitializeFailed`, or `Restart`. Before `finalize`, the runtime
cancels every running invocation and waits for each operation's `cleanup`, so
`finalize` always sees idle hardware. Both default to doing nothing. When the
USB host disconnects, a lease it holds ends with `Disconnected`; a gateway's
lease is unaffected.

### Replay Protection

Non-broadcast radio requests are keyed by source node, source boot session, and
request ID. A repeated identical request returns the cached response; reuse of
the same identity for another payload returns `DuplicateRequestConflict`.
Lease renewal precedes replay, so retries retain the lease without repeating
physical effects. A pulse retry returns the original invocation ID rather than
queuing another pulse. A host timeout still means admission is uncertain;
a new request ID is new work, not a retry of the original admission.

### Invocations And Cancellation

Every operation call is admitted as an invocation: the runtime asks the
handler for its lanes, queues the call or refuses it with `Busy`, and polls it
once before answering with its snapshot, `Completed` with the response or
`Active`. Admission does not mean physical completion. Invocation history
belongs to the runtime; no completion-event callback or per-node storage is
needed.

Calls on a shared lane run one at a time; Sidecar's two pins and Rotator's two
axes are separate lanes. Queued calls are cancelled without running or
cleanup. Cancelling running work drops its future, then awaits cleanup before
publishing terminal status. Settled invocations queue an invocation event to
the mesh peer that called them.

Invocation snapshots carry `operation`, `lanes`, `state`, `error`,
`cleanup_error`, and, once completed, the encoded `response`. Cancelled work
reports `Stopped`, timed-out or failed work reports `Failed`, and cleanup
failures are separately visible. `Invocation::status` exposes the full
snapshot; `completed` and `settled` provide the host wait policies.

The common cancellation request is available as `invocation.cancel()` in Rust
and Python. Every lease end cancels running work: a release, an expiry, a
takeover, or unplugging USB when USB holds the lease. Firmware reboot
loses queues and retained history, which are boot-local.

### Responses And Backpressure

USB responses are correlated by request ID and use a bounded queue with
oldest-response eviction. The independent writer has a timeout; a host that
stops reading cannot wedge the dispatcher. Mesh uses its own reply path and a
single half-duplex radio owner. Active remote invocation status is fetched from
the node; only terminal snapshots can be served from the gateway's cache.

Journal records describe observed behavior for diagnosis. They are not a second
authoring mechanism for advancing work. Settled invocations reach the mesh
caller as invocation events over the generic piggyback/acknowledgment
envelope; hosts also reconcile through invocation status.

## Runtime Topology

Each firmware binary explicitly composes long-lived Embassy residents. Bounded
channels connect link and driver owners. `Firmware::run` runs the node runner
and the link manager together in the binary's main task; the runner joins the
request loop with a fixed pool of invocation workers. Nodes spawn nothing.

### Core 0

- The link manager owns every link: the USB host link and, when the board has
  one, the radio. It reads requests from both, hands the runtime only requests
  addressed to this node (tagged with their origin link and caller), and
  delivers every response and event the runtime hands back. These are the only
  two paths between them, both one-way typed channels.
- On a routing node (a gateway is just a node with more than one link and
  routing turned on) the link manager also owns the routing state: the peer
  roster, discovery, the outbound priority queue of requests for other nodes,
  exchanges, retries, and remote invocation tracking. A USB request for another
  node goes out over the radio and its answer comes straight back to USB.
- Its USB writer sends correlated responses with a one-second timeout and drops
  the oldest of eight queued responses while the host is not reading. A stalled
  host cannot stop node dispatch. A missing radio leaves USB service available.
- One node runner owns request ordering and the runtime's managers: the
  operation manager (lease, replay cache), the event manager (per-caller event
  queues, nearby peers), and configuration storage.
- The link manager reports a USB disconnect to the runner, which ends a
  USB-held lease.
- Display residents run only after their declared wing boots successfully.
- The runner's four workers run admitted calls; a call holds its lanes, and
  the node's own locks, through execution and cleanup.

```mermaid
flowchart LR
    USB[USB Link] <--> Links[Link Manager]
    Radio[LoRa Link] <--> Links
    Links -- requests --> Runtime[Shared Runtime]
    Runtime -- responses, events --> Links
    Runtime --> Queue[Invocation Queue]
    Queue --> WA[Worker: call on lane A]
    Queue --> WB[Worker: call on lane B]
    WA <--> DA[Motor Driver A]
    WB <--> DB[Motor Driver B]
```

Sidecar holds its board pin tokens behind per-pin locks. Rotator calls
communicate with each axis's motor driver command and completion queues. There
is no completion pump translating motor results into node events; the awaiting
call continues its own workflow.

### Core 1

Rotator places both stepper timing residents and the MotorWing bus resident on
core 1. A stepper computes deadlines and issues driver commands; the wing resident
can combine pending I2C writes while preserving each axis's step accounting.
Core 0 remains responsible for transport and invocation orchestration. Core affinity is
explicit in `examples/feather/nodes/rotator/src/main.rs`.

### Task Priorities

Gateway and sidecar run two executors on core 0. The node runtime (radio, USB,
routing and its board tasks) runs on an interrupt executor bound to `SWI_IRQ_1`,
which preempts thread mode. The status screen runs in thread mode below it, so a
band redraw only runs while the node is idle and is interrupted when a radio or USB
event wakes the node. Only the screen's snapshot watch and the shared buses cross
the two executors, and both use critical-section mutexes. `board::priority` holds
the executor; each image's `main` starts it, spawns the node there, and serves the
screen the node hands over.

### Stack

Both executors, and every interrupt, share core 0's one stack, which takes the
RAM the statics leave. An async task's poll reserves its largest temporary on
every wake-up, so large values stay off it: the TFT band is a static buffer
drawn in wire order, the screen's snapshot is written and read in place under
a mutex rather than sent by value, and each image boots in one task and serves
in another so boot temporaries never widen the serving task's frame.
`Board::start` installs the MPU stack guard, so a write past the stack faults
there instead of corrupting the statics below it.

A call waiting for a timer or driver completion yields to Embassy. Blocking work
still blocks its executor and must be kept out of operation handlers. Interrupt
handlers should signal a bounded driver channel or Embassy signal; the call awaits
that driver result in its existing flow. This does not require a new node-level
event catalog.

### Lifecycle

The runtime owns the worker pool and all invocation storage; each worker is a
state machine the compiler sizes to the largest operation future. Nodes are
plain values built in the image's `main` and handed to
`node::Runtime::compose`. No task registry, spawned worker, or manual
handle/runner wiring is required.

Cancellation goes through the invocation API or `Context::cancel`, never by
aborting a worker. Dropping an observer future does not cancel the call.
Cleanup runs to completion before the lanes are released, while independent
lanes continue running. Awaiting completion alone does not make physical
start times simultaneous; the call and driver decide when physical activity
starts.

### Adapters

The runtime reaches hardware through two adapter traits, so the link manager
and the runtime do not depend on a particular radio or flash part:

- `link::Link` carries radio frames. It declares `MTU`, the largest frame it
  carries, and implements `send`, `receive(buffer, timeout)`,
  `ready_in(length)`, and `longest_send(length)`. The adapter owns its medium's
  rules: airtime and duty-cycle accounting, half-duplex turnaround, and any
  listen-before-talk or backoff. `ready_in` tells the link manager how long
  until a frame may be sent, so a routing node listens instead of scheduling
  while the medium is closed. `longest_send` bounds how long a peer may hold
  its answer, which sets how long the manager waits for one. The `Transceiver`
  encodes envelopes and listens again until its own deadline when a link
  returns early. A node that does not route receives with `Duration::MAX`, which
  a link serves without a gap until a frame arrives: between two receive windows
  a radio misses a frame. `LoraLink` drives the RFM95 through `lora-phy`;
  `link::simulated::SimulatedLink` (feature `std`) is a scripted, deterministic
  link for tests. `link::usb::UsbLink` is the full-duplex, reliable USB host
  link over any `FrameRead`/`FrameWrite` pair. `LinkManager::new(usb, radio)`
  takes any radio link; `.routing(routes)` turns on routing with a `&'static
  mut Routes`.
- `node::storage::Storage` persists the configuration document with
  synchronous `load` and `store`; `FlashStorage` adapts NOR flash, keeping two
  checksummed, generation-numbered slots in the last two sectors. A document
  that cannot be written is dropped: the node keeps the stored one, and a call
  still waiting for its reply fails with `Unavailable`.
  `Runtime::compose` takes any storage.

## Field Debugging

Notes from the field, not a reference. Verify any specific number here
against the tree before relying on it in a bug report -- these are the
observations and tools that have actually found real defects.

### Roster Liveness

`mise run dev:cli -- nodes` shows a per-node `last_seen=Ns ago`, served from the
gateway's own registry at response time, not from a live radio probe: the
gateway already tracks silence for its own scheduling, so surfacing it to a
caller costs nothing extra on the radio.

Waits against a specific node fail fast instead of hanging until eviction:
once the gateway's roster shows a node silent for more than 12 seconds
(checked on a 5-second cadence), an in-flight wait against that node returns
`NodeUnreachable { node, silent_for_s }` instead of hanging until the
roster's much longer eviction timeout. A node that has simply gone quiet
(powered off, out of range, crashed) is reported quickly; a node still
answering normally is unaffected.

### Journals

Every node dispatcher owns a bounded, RAM-only journal (64 entries) of
`MeshTransmit`/`MeshRoundTrip` timings, event delivery,
peripheral states at boot (by boot-order index), and driver-level events like an applied I2C
baud change. `mise run dev:cli -- events` (optionally `--node <id>` to reach a
remote node over the mesh) reads it; `mise run dev:cli -- record journal.jsonl`
follows it into a JSONL file using the versioned record schema in
`hyphos::journal`. A node journals every radio request it answers except journal
reads, so following a remote node catches up with it.

Because the journal is RAM-only, **capture it before power-cycling a node**.
A journal that would have explained a failure is gone the moment the board
resets -- there is no persistent journal to reconstruct after the fact.

### Multi-Node Bench

Use firmware of one wire version and distinct node IDs. Start with one Gateway and
one leaf, then repeat with two and three leaves, powering leaves together and
adding one while traffic is active. First repeat the application's immediate
`connect` / `remote` / typed-handle conversion, recording elapsed time, destination,
and the exact error; then alternate read-only `describe` calls across all IDs.
Repeat after enrollment settles so startup and steady-state failures are distinct.

Capture these commands before rebooting; select the Gateway explicitly when
several boards are attached over USB:

```sh
mise run dev:cli -- --device <gateway-id> nodes
mise run dev:cli -- --device <gateway-id> diagnostics
mise run dev:cli -- --device <gateway-id> events
mise run dev:cli -- --device <gateway-id> record gateway.jsonl
mise run dev:cli -- --device <gateway-id> --node <leaf-id> describe
```

Stop recording with Ctrl-C. Capture each leaf's `describe`, `diagnostics`, and
`events` directly over USB (`--device <leaf-id>`) as well, so failed radio reads do
not hide leaf evidence. Keep firmware revisions, IDs, boot order, board count,
distances, antennas, and any second Gateway in the report. The 64-entry journals
wrap quickly: collect leaf evidence promptly and record Gateway events throughout.
Use one owner per USB port; stop the application before a CLI opens the same port.

Correlate `MeshTransmit`, `RequestRetried`, and `MeshRoundTrip` at the Gateway with
`MeshRequestReceived` and `MeshResponseSent` at each leaf by peer and request ID.
A Gateway transmit without a leaf receive narrows the fault to delivery/receive;
a leaf response without a Gateway round trip narrows it to the return path.
Local timestamps have different boot origins. Silence alone cannot distinguish
RF loss, collision, dispatcher delay, and a reset.

### Soak Bench

`bench soak` holds the Gateway's USB port for a long run and calls each leaf
through it at a fixed pace, so failures that need hours to appear (stack
growth, wedged links, reboots) show up with timings attached:

```sh
mise run dev:cli -- --device <gateway-id> bench soak --remote <leaf-id> --minutes 120
```

Each tick calls one leaf (`node.status`, alternating with `hyphos.blink.set` on
blink nodes, whose answer must echo the requested LED state), reads the Gateway's
own status over USB, and follows the Gateway journal, which costs no airtime.
Every `--snapshot-s` (60) it reads `diagnostics` from every node and the Gateway
roster. The default one call per second stays well under the 10% duty cycle;
lower `--interval-ms` to load the link harder. Leave out `--remote` to call every
leaf the Gateway reports. Do not write to a leaf over its own USB during the run:
that lease makes routed writes fail as leased for a minute.

Logs land in `.stkr/soak/<start>/` (or `--output`): `calls.jsonl` has one line per
call with its latency and error, `snapshots.jsonl` the diagnostics, rosters, and
reconnects, `gateway-journal.jsonl` the journal in the `record` schema, and
`windows.jsonl` latency percentiles per `--window-minutes` (10). `summary.json`
holds per-operation latency (min, mean, p50, p95, p99, max), Gateway mesh round
trips, retries and transmit timings, and per-node reboots, request and journal
counter deltas, longest outage, and roster silence. The run fails, exiting 3,
when a node rebooted (its uptime went back), a blink write answered the wrong
state, a leaf left the roster or was evicted, the Gateway's USB connection
dropped, or an operation failed more than `--max-failure-percent` (1) of calls.
Ctrl-C stops early and still writes the summary.

Every leaf, including enrolled leaves, replies to broadcast discovery after a
0-500 ms deterministic jitter that changes with the sweep request ID. The Gateway
collects for 650 ms; search sweeps are two seconds apart, settling to sixty seconds
after the thirty-second enrollment window. A due sweep waits until the host has
sent nothing for two seconds, at most thirty seconds, so its collection window
does not hold up a host that is still calling. A host call that arrives during the
window goes out once the known nodes have answered the sweep: a node hears nothing
before its own answer, and a second receive window could miss the others. A sweep that waited the whole thirty seconds keeps the radio to itself,
so new nodes still enroll while a host calls without pause. This is contention avoidance, not
allocated TDMA slots or carrier sensing. Overlapping transmissions can still lose
replies. Only the bench can establish collision rates, near/far capture, radio
turnaround, real dispatcher latency, and whether the reported field refusal has
the malformed-packet signature. Follow with the existing ten-minute soak below.

### Flashing Across A Protocol Bump

`mise run build -- --profile release` produces ELFs; `mise run package -- --profile release`
is the one that produces flashable UF2 images. `hyphos flash <uf2> --device
<id>` (or `hyphos --device <id> flash <uf2>`) schedules the bootloader restart
and copies the image.

Boards on the [maintenance contract](#maintenance-contract) cross a
`PROTOCOL_VERSION` bump without help: `flash` enters their bootloader with the
1200 baud touch, which never speaks the protocol. Only `restart --bootloader`
and the fallback for older boards speak it, so a CLI built against a new
version cannot restart a board that predates the contract and still runs the
old version. For those boards, keep a CLI built against the prior version as a
bridge, double-tap RESET, or hold BOOTSEL while plugging the board in.

### Known Failure Signatures

Three real failures, worth recognizing on sight because their fixes are
already in the tree and their symptoms are easy to mistake for something
else:

**Stalled-USB-host wedge.** A host that opens a node's CDC port but never
reads from it used to be able to wedge the node's dispatcher. Fixed: the
link manager's USB writer holds a one-second write
timeout and drops the oldest queued response on stall rather than backing
up, so a non-draining host can wedge its own view of the node but never the
node's dispatcher, mesh service, or motion. See [Runtime Topology](#runtime-topology): the USB reader and writer are
separate loops of the link manager, so a blocked write never stops reading.

**Windows exclusive-open handle leak on implicit connect.** Probing every
attached port to find the sole Hyphos device used to leave every _losing_
probe's port handle open for the process's entire life on Windows (an
"Access is denied" class failure on a second attempt to open that port).
Fixed host-side: the winning connection is reused rather than reopened, and
every losing probe's connection is deterministically closed.

**Broadcast reply-slot collision.** Root-caused on a bench with a third
board: the jittered delay a node waits before replying to a broadcast
discovery sweep used to be derived only from the node's identity and its
random boot session -- frozen per boot. Two nodes could draw slots close
enough together (within one packet's airtime, tens of milliseconds) to
collide on _every single sweep_ for that boot, so neither node could ever
enroll. The symptom looked like a hard mesh fault: both nodes alive and
answering over USB, invisible on radio, the gateway's broadcasts absorbing
zero replies -- and it was "fixed" by power-cycling either board, which
reads exactly like a flaky hardware issue rather than a deterministic
collision. Fixed: the request ID is mixed into the jitter delay and
re-rolled on every sweep, so a same-slot pairing costs one sweep instead of
colliding on every sweep for a boot's lifetime.

### Soak Discipline

A 10-minute hardware soak (`nodes/rotator/sweep.py --angle 10 --dwell 0.2 --cycles 300`,
continuously reversing both axes) is the mandatory validation for any
change touching mesh or routing behavior before it lands. Code review
and unit tests catch a real class of defects; they have not caught every
mesh timing defect this project has hit on real hardware, including the
broadcast-collision signature above, which was invisible to every test that
does not put two radios on the same bench.

