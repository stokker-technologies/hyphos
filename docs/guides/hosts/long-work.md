# Long Work

Start work that takes a while, then wait for it or cancel it. The board keeps the time, so losing the radio does not stop a pulse
halfway.

## Start and Wait

```rust
let pulse = sidecar.start_operation("hyphos.gpio.pulse", &serde_json::json!({ "gpio": 1, "duration_ms": 5000 })).await?;
pulse.completed().await?;
```

```python
pulse = await sidecar.start_operation("hyphos.gpio.pulse", {"gpio": 1, "duration_ms": 5000})
await pulse.completed()
```

You get an *invocation*: one run of the operation. It starts as soon as the node admits it, or queues behind work that
holds the same lane.

| Call | Waits for | If the work stopped or failed |
| --- | --- | --- |
| `completed()` | Success | An error |
| `settled()` | Any end | Returns the snapshot, for you to read `state` and `error` |
| `status()` | Nothing | Returns the snapshot as it is now |

## Cancel

```rust
pulse.cancel().await?;
let end = pulse.settled().await?;
```

```python
await pulse.cancel()
end = await pulse.settled()
```

The node drops the work and runs its cleanup, which returns the hardware to a safe state. `cancel` can answer while cleanup still runs, so
await `settled()` for the end. If the cleanup itself failed, `end.cleanup_error` says so.

## Run Two at Once

Work on separate lanes, such as two motor axes or two pins, runs in parallel. Calls on one lane run in turn.

```rust
let first = serde_json::json!({ "gpio": 1, "duration_ms": 1000 });
let second = serde_json::json!({ "gpio": 2, "duration_ms": 1000 });
tokio::try_join!(sidecar.operation("hyphos.gpio.pulse", &first), sidecar.operation("hyphos.gpio.pulse", &second))?;
```

```python
await asyncio.gather(
    sidecar.operation("hyphos.gpio.pulse", {"gpio": 1, "duration_ms": 1000}),
    sidecar.operation("hyphos.gpio.pulse", {"gpio": 2, "duration_ms": 1000}),
)
```

## Keep the Lease Until It Ends

Work belongs to the [lease](leases.md) it started under. Releasing the lease, or unplugging the USB cable that holds it, cancels the
work. Keep your program connected until long work completes. The `hyphos` command waits by itself.
