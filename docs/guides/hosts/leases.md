# Leases

A node takes writes from one caller at a time: the holder of its lease. Everyone can still read.

## Let the First Write Take It

You rarely need to do anything. A write to a free node takes the lease, every command from you renews it, and it ends when you
close the handle or after 60 seconds of silence. It does not expire while work runs.

## Hold It for Several Writes

Take it explicitly so nobody gets in between, from 1 second to 10 minutes:

```rust
node.acquire_lease(Some(Duration::from_secs(120))).await?;
node.operation("hyphos.blink.toggle", &serde_json::json!({})).await?;
node.release_lease().await?;
```

```python
async with node.lease(120):
    await node.operation("hyphos.blink.toggle", {})
```

:::caution
Releasing the lease cancels the work started under it. Wait for the work first.
:::

## Handle a Refused Write

Another holder's write is refused with `Leased` in Rust and `LeasedError` in Python. See who holds it, and for how long:

```rust
let lease = node.lease().await?;
println!("{:?}", lease.holder);
```

```python
lease = await node.lease_status()
print(lease.held, lease.usb, lease.gateway, lease.remaining)
```

## Who Wins

- USB takes the lease from a gateway. A gateway never takes it from USB.
- A gateway that restarted gets its own lease back with its next write.
- Anyone else waits until the lease is released or expires.

Whenever a lease ends, the node cancels its work and waits for the cleanup before it accepts the next holder.
