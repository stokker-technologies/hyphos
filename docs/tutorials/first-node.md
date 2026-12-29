# Build Your First Node

You will create a firmware workspace, add an operation that flashes an LED, test it, call it from Python and put it on a
board. Everything before the last step runs on your computer.

## Before You Start

- The [`hyphos` command](../getting-started/installation.md) and [mise](https://mise.jdx.dev).
- For step 5, Linux or macOS. Windows has no simulator: go from step 4 to step 7.
- For step 7, a [Feather RP2040 with RFM95](../reference/board.md) and its antenna.

## 1. Create the Workspace

```sh
hyphos new my-firmware
cd my-firmware
mise trust && mise install
mise run test
```

The directory's name becomes the prefix of your packages and identifiers. You now have a blink node in `nodes/blink`, a gateway in
`nodes/gateway` and the board's support code in `board`, and their tests pass.

## 2. Declare an Operation

An operation is a Rust type: its fields are the request. Open `nodes/blink/src/lib.rs` and add this below `Toggle`:

```rust
/// `my_firmware.blink.flash`: flashes the LED once a second.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Flash {
    pub times: u8,
}
```

Give it a name and rules next to the other `impl Operation` blocks. `WRITE` says that it changes the node:

```rust
impl Operation for Flash {
    type Request = Self;
    type Response = State;
    const METADATA: Metadata = Metadata::new("my_firmware.blink.flash", "Flash").description("Flashes the LED once a second.");
    const WRITE: bool = true;
}
```

In `impl Node for Blink`, serve it and declare a lane. Calls that hold the same lane run one after the other, so two of them
never fight over the LED:

```rust
    type Operations = (Set, Toggle, Flash);
    const LANES: &'static [Lane] = &[Lane::new("my_firmware.blink.led", "LED")];
```

## 3. Handle It

The handler is an ordinary `async` function. Waiting on a timer lets the node serve other calls meanwhile. Add this after the other
handlers:

```rust
impl<L: OutputPin + 'static> Handle<Flash> for Blink<L> {
    fn lanes(&self, request: &Flash) -> Result<LaneSet, RequestError> {
        if request.times == 0 {
            return Err(RequestError::InvalidInput);
        }
        Ok(LaneSet::one(LaneId(0)))
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: Flash) -> Result<State, RequestError> {
        for _ in 0..request.times {
            self.set(true)?;
            Timer::after_millis(500).await;
            self.set(false)?;
            Timer::after_millis(500).await;
        }
        Ok(State { on: false })
    }

    async fn cleanup(&self, _cx: &Context<'_, Self>) -> Result<(), RequestError> {
        self.set(false).map(|_| ())
    }
}
```

- `lanes` runs first. It refuses a bad request and names the lanes the call holds.
- `call` does the work and returns the response.
- `cleanup` runs if the call is cancelled or fails, so the LED never stays lit.

Bring in the names it uses. In `src/lib.rs`, add `use embassy_time::Timer;` and extend the `hyphos` import with
`Lane, LaneId, LaneSet`. In `nodes/blink/Cargo.toml`, add the timer crate under `[dependencies]`:

```toml
embassy-time = { workspace = true }
```

## 4. Test It

The tests run handlers on a clock you move by hand, so they take no time. Add this to `nodes/blink/tests/blink.rs`, with
`use embassy_time::{Duration, MockDriver};` and `Flash` among the imports:

```rust
#[test]
fn flash_runs_until_done_or_cancelled() {
    let _clock = clock();
    let mut harness = Harness::new(Blink::new(Some(Led::default())));

    let id = harness.call::<Flash>(&Flash { times: 1 }).unwrap();
    assert_eq!(harness.status(id).state, InvocationState::Active);
    for _ in 0..2 {
        MockDriver::get().advance(Duration::from_millis(500));
        harness.spin();
    }
    assert_eq!(response::<State>(&harness, id), State { on: false });

    let id = harness.call::<Flash>(&Flash { times: 200 }).unwrap();
    harness.cancel(id).unwrap();
    harness.spin();
    assert_eq!(harness.status(id).state, InvocationState::Stopped);
}
```

`catalog_lists_operations` in the same file pins the list of operations; add `"my_firmware.blink.flash"` to it. Then:

```sh
mise run test
```

## 5. Run It on Your Computer

The simulator runs the whole node behind a serial port, as a board would. Add `"simulator"` to the features of `hyphos-core`
under `[dev-dependencies]` in `nodes/blink/Cargo.toml`:

```toml
hyphos-core = { workspace = true, features = ["std", "simulator"] }
```

Create `nodes/blink/examples/simulate.rs`, with an LED that prints:

```rust
use core::convert::Infallible;

// Link the host's critical section and defmt's test logger.
use critical_section as _;
use defmt as _;
use embedded_hal::digital::{ErrorType, OutputPin};
use hyphos_core::simulator::Simulator;
use my_firmware_node_blink::Blink;

struct Printed;

impl ErrorType for Printed {
    type Error = Infallible;
}

impl OutputPin for Printed {
    fn set_high(&mut self) -> Result<(), Infallible> {
        println!("LED on");
        Ok(())
    }

    fn set_low(&mut self) -> Result<(), Infallible> {
        println!("LED off");
        Ok(())
    }
}

fn main() -> std::io::Result<()> {
    let simulator = Simulator::new(Blink::new(Some(Printed))).open()?;
    println!("{}", simulator.port());
    simulator.run()
}
```

Start it and leave it running:

```sh
cargo run -p my-firmware-node-blink --example simulate
```

It prints its port, such as `/dev/pts/3`. Call your operation there from a second terminal, and watch the first:

```sh
mise x -- hyphos --port /dev/pts/3 call my_firmware.blink.flash '{"times": 3}'
```

## 6. Call It from Python

In a Python project with [`hyphos` installed](../getting-started/installation.md#python), save this as `flash.py`:

```python
import asyncio
import hyphos


async def main():
    node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.port("/dev/pts/3"))

    flashing = await node.start_operation("my_firmware.blink.flash", {"times": 100})
    await asyncio.sleep(3)
    await flashing.cancel()
    print((await flashing.settled()).state)


asyncio.run(main())
```

The LED flashes three times, the call is cancelled, and `cleanup` turns the LED off. You wrote no Python bindings: the node
described its operation itself.

## 7. Put It on a Board

Build the images:

```sh
mise run build
```

Hold **BOOTSEL** while you plug in a blank board, then flash it and read its ID:

```sh
mise x -- hyphos flash my-firmware-node-blink
mise x -- hyphos status
```

Call it as before, without `--port`. In the Python script, use `hyphos.DeviceSelector.only()`.

```sh
mise x -- hyphos call my_firmware.blink.flash '{"times": 3}'
```

From now on, `mise run flash <id>` updates the board and needs no button.

## Next

- [Write Operations](../guides/nodes/operations.md) covers timeouts, priorities and working on several lanes.
- [Declare Hardware](../guides/nodes/hardware.md) adds a FeatherWing or a pin.
- Flash `my-firmware-node-gateway` onto a second board to
  [reach the first over LoRa](../guides/hosts/connect.md#reach-a-node-through-a-gateway).
