# Rust SDK

Set up a Rust program that calls nodes. To write firmware instead, start with
[Build Your First Node](../../tutorials/first-node.md).

## Install

```sh
cargo add hyphos
cargo add tokio --features macros,rt-multi-thread
cargo add serde_json
```

On Linux, [install libudev](../../getting-started/installation.md#rust) first.

## Call a Node

With one board attached over USB:

```rust
use hyphos::prelude::*;

#[tokio::main]
async fn main() -> hyphos::Result<()> {
    let node = NodeHandle::connect(DeviceSelector::Only).await?;

    let status = node.status().await?;
    println!("{:06} runs {}", status.info.id, status.info.identifier);

    let reply = node.operation("hyphos.blink.set", &serde_json::json!({ "on": true })).await?;
    println!("{reply}");
    Ok(())
}
```

The guides leave out `main` and the imports: `use hyphos::prelude::*;` brings in everything they use, and `Duration` is
`std::time::Duration`.

## Call With Types

With the node's crate as a dependency, its operation types replace the JSON:

```rust
use hyphos_node_blink::Set;

let state = node.call::<Set>(&Set { on: true }).await?;
```

The host compares fingerprints first, so types from another version of the node are refused, not misread.

## See Warnings

The crate reports through `tracing`, and your program chooses the subscriber. Programs that use `log` turn on the `log` feature.

## Next

- [Connect to a Node](../hosts/connect.md) and [Call Operations](../hosts/operations.md)
- [Rust API](../../reference/rust.md)
