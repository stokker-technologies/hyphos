# Call Operations

Call anything a node serves by its dotted name. Nodes describe their own operations, so there is nothing to generate or register.

## See What a Node Serves

```rust
for operation in &node.descriptor().await?.operations {
    println!("{} {}", operation.identifier, operation.description);
}
```

```python
for operation in await node.operations():
    print(operation["identifier"], operation["description"])
```

`hyphos descriptor` prints all of it as JSON, with the schema of every request and response. Save it with
`--output node.json`.

## Call by Name

```rust
let reply = node.operation("hyphos.blink.set", &serde_json::json!({ "on": true })).await?;
```

```python
reply = await node.operation("hyphos.blink.set", {"on": True})
```

```sh
hyphos call hyphos.blink.set '{"on": true}'
```

The body follows the operation's request schema, and the reply is its decoded response. The call waits until the work is done; to start it
and carry on, see [Long Work](long-work.md).

## Call With Types

Rust can use the node crate's own types. See the [Rust SDK](../sdks/rust.md#call-with-types).

## Handle Errors

| What happened | Rust `hyphos::Error` | Python |
| --- | --- | --- |
| The node does not serve that operation | `OperationMissing` | `OperationError` |
| The body does not fit the schema | `Payload` | `InvalidArgumentError` |
| The node refused the values | `InvalidInput` | `InvalidInputError` |
| Someone else holds the [lease](leases.md) | `Leased` | `LeasedError` |
| Its queue is full, or the hardware is busy | `Busy` | `BusyError` |
| Its hardware is missing or faulted, or the radio got no answer | `Unavailable` | `UnavailableError` |

Python's errors all derive from `HyphosError`. The [Rust](../../reference/rust.md#errors) and
[Python](../../reference/python.md#errors) references list the rest.

:::caution
After a timeout you cannot know whether a write started. Read the node's state before you send it again: a second call is new work.
:::

## Set a Time Limit

`with_timeout` returns a handle whose requests use another deadline:

```rust
let patient = node.with_timeout(Duration::from_secs(30));
```

```python
patient = node.with_timeout(30)
```
