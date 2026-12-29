# Test a Node

Run a node on your computer: its handlers in a unit test, or the whole node behind a serial port.

## Test the Handlers

`Harness` calls operations and drives them on a clock you move:

```rust
use hyphos_core::node::testing::{Harness, clock};

#[test]
fn pulse_ends_by_itself() {
    let _clock = clock();
    let mut harness = Harness::new(Lamp::new());

    let id = harness.call::<Pulse>(&Pulse { duration_ms: 500 }).unwrap();
    assert_eq!(harness.status(id).state, InvocationState::Active);

    MockDriver::get().advance(Duration::from_millis(500));
    harness.spin();
    assert_eq!(harness.status(id).state, InvocationState::Completed);
}
```

| Call | Does |
| --- | --- |
| `clock()` | Resets the clock and keeps other tests off it; hold it for the whole test |
| `harness.call::<O>(&request)` | Admits one call and polls it once |
| `harness.spin()` | Lets waiting work continue |
| `harness.status(id)` | Reads the snapshot, with the encoded response once it completed |
| `harness.cancel(id)` | Cancels, then runs the cleanup |

A workspace from `hyphos new` has the dependencies already. Elsewhere, enable `std` on `hyphos-core`, `mock-driver` and `generic-queue-8` on
`embassy-time`, and `std` on `critical-section`, all under `[dev-dependencies]`.

Keep the hardware behind `embedded-hal` traits, as the blink starter does, and a test can pass a fake pin.

## Run the Whole Node

`Simulator` runs the node behind a pseudo-terminal, so the command, Python and Rust reach it as they would a board. It works on Linux and
macOS. Enable the `simulator` feature of `hyphos-core`, and put this in an example or a host-only crate:

```rust
use hyphos_core::simulator::Simulator;

fn main() -> std::io::Result<()> {
    let simulator = Simulator::new(Lamp::new()).open()?;
    println!("{}", simulator.port());
    simulator.run()
}
```

Then connect to the port it prints:

```sh
hyphos --port /dev/pts/3 describe
```

The [tutorial](../../tutorials/first-node.md#5-run-it-on-your-computer) has a complete example. A simulated node has no auxiliary pins,
forgets its configuration when it stops, and exits on `restart`.

:::caution
Never enable `simulator` in firmware. It replaces the clock.
:::
