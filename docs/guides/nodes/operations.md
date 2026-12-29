# Write Operations

Give a node operations that check their input, take time, stop cleanly and share hardware. For a first operation from start to finish, see
[Build Your First Node](../../tutorials/first-node.md).

## Declare the Contract

An operation is a type that names its request, its response and its rules:

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Schema)]
pub struct Open {
    pub percent: u8,
}

impl Operation for Open {
    type Request = Self;
    type Response = Position;
    const METADATA: Metadata = Metadata::new("acme.valve.open", "Open").description("Opens the valve to a percentage.");
    const WRITE: bool = true;
    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(30));
}
```

| Rule | Default | Meaning |
| --- | --- | --- |
| `WRITE` | `false` | It changes the node, so the caller needs the [lease](../hosts/leases.md) |
| `TIMEOUT` | `None` | The longest one run may take, without the time it queued |
| `PRIORITY` | `128` | Lower is more important; `0` is reserved for the runtime |
| `USB`, `MESH` | `true` | Whether calls may arrive over that link |

List the type in the node's `Operations` tuple. A malformed identifier, a duplicate or an invalid rule fails the build.

:::caution
Changing a type or a rule changes the operation's fingerprint. Rebuild every host that uses it [with types](../sdks/rust.md#call-with-types);
hosts that call by name read the new schema themselves.
:::

## Refuse Bad Requests Early

`lanes` runs before the call queues, so check the values there:

```rust
fn lanes(&self, request: &Open) -> Result<LaneSet, RequestError> {
    if request.percent > 100 {
        return Err(RequestError::InvalidInput);
    }
    Ok(LaneSet::one(LaneId(0)))
}
```

## Share Hardware With Lanes

A lane is one thing that only one call may use at a time, such as a motor axis or a pin. Declare each in `Node::LANES`; `LaneId(n)` is its
place in that list, and a node has at most eight.

- Calls that share a lane run in turn, by priority and then by arrival.
- Calls that share none run in parallel, up to four at once. Eight more can wait; the next is refused as busy.
- A call that holds no lane, which is the default, never waits for one.

Handlers take `&self` because several run at once. Keep the state they change behind a lock, such as an `embassy_sync` `Mutex` per
lane.

## Take Time

Await timers and drivers in `call`, as long as you need. Never block: a busy loop stops the radio and USB too.

```rust
async fn call(&self, _cx: &Context<'_, Self>, request: Open) -> Result<Position, RequestError> {
    let mut valve = self.valve.lock().await;
    valve.travel_to(request.percent).await.map_err(|_| RequestError::Unavailable)?;
    Ok(Position { percent: request.percent })
}
```

## Clean Up

`cleanup` runs once after a call fails, times out or is cancelled, and never after success. The call's future is dropped first, so its
locks are free. Return the hardware to a safe state:

```rust
async fn cleanup(&self, _cx: &Context<'_, Self>) -> Result<(), RequestError> {
    self.valve.lock().await.stop().map_err(|_| RequestError::Unavailable)
}
```

Its error is reported beside the call's own, as `cleanup_error`.

## Stop Other Work

A stop must not queue behind the move it stops. Hold no lane, cancel the lane's work and wait for its cleanup:

```rust
async fn call(&self, cx: &Context<'_, Self>, _request: Stop) -> Result<(), RequestError> {
    cx.cancel(LaneSet::one(LaneId(0)));
    cx.idle(LaneSet::one(LaneId(0))).await;
    Ok(())
}
```

Give it a `PRIORITY` below 64 too: gateways keep room for such calls when they are full.

## React to the Lease

`Node::initialize` runs when a caller takes the lease, before its first write. `Node::finalize` runs when the lease ends, after all work was
cancelled and cleaned up. Use them to power a driver only while someone uses it. Both do nothing by default.

## Report Status

Override `Node::status` to add rows to the board's [screen](../../reference/board.md#status-screens).

## Examples to Read

- [Blink](https://github.com/stokker-technologies/hyphos/blob/dev/examples/feather/nodes/blink/src/lib.rs): two instant operations.
- [Sidecar](https://github.com/stokker-technologies/hyphos/blob/dev/examples/feather/nodes/sidecar/src/lib.rs): two pins on two lanes, with
  timed pulses.
- [Rotator](https://github.com/stokker-technologies/hyphos/blob/dev/examples/feather/nodes/rotator/src/lib.rs): stepper axes with moves,
  limits and a stop.
