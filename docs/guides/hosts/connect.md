# Connect to a Node

Open the attached board, pick one of several, or reach a board over LoRa.

## Open the Attached Board

```rust
let node = NodeHandle::connect(DeviceSelector::Only).await?;
```

```python
node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.only())
```

With several boards attached, this fails and lists them. `GatewayNode::connect`, `GatewayNode.connect` in Python and the `hyphos`
command take the gateway if exactly one is attached.

## Pick One of Several

Select by ID, or by serial port:

```rust
let node = NodeHandle::connect(DeviceSelector::Id(NodeId(100_004))).await?;
let node = NodeHandle::connect(DeviceSelector::Port("/dev/ttyACM1".into())).await?;
```

```python
node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.id(hyphos.NodeId(100004)))
node = await hyphos.NodeHandle.connect(hyphos.DeviceSelector.port("/dev/ttyACM1"))
```

In a terminal, `--device` and `--port` go before or after any command:

```sh
hyphos --device 100004 status
hyphos --port /dev/ttyACM1 status
```

A port need not look like a Hyphos USB device. Use it for a USB-serial bridge, a forwarded port or a
[simulated node](../nodes/test.md#run-the-whole-node).

## Find Boards by What They Run

```rust
for device in hyphos::discover_identifier("hyphos.sidecar").await? {
    let connected = device.connect().await?;
    println!("{:06}", connected.node().id());
}
```

```python
for device in await hyphos.discover("hyphos.sidecar"):
    node = await device.connect()
    print(node.id, device.port)
```

Leave out the identifier to list every attached board. One that does not answer within two seconds is logged and left out.

## Reach a Node Through a Gateway

Connect to the gateway, list what it hears, then address a node by its ID:

```rust
let gateway = GatewayNode::connect(DeviceSelector::Only).await?;
for summary in gateway.scan().await? {
    println!("{:06} {}", summary.info.id, summary.info.identifier);
}
let blink = gateway.remote(NodeId(100_004));
```

```python
gateway = await hyphos.GatewayNode.connect(hyphos.DeviceSelector.only())
for summary in await gateway.scan():
    print(summary.info.id, summary.info.identifier, summary.silent_for_s)
blink = gateway.remote(hyphos.NodeId(100004))
```

```sh
hyphos nodes
hyphos --node 100004 status
```

A remote handle has the same methods as a local one. `scan` reads the gateway's list, and `remote` sends nothing, so neither proves
that the node answers now. Call `describe()` for that.

When you know the kind but not the ID, `scan_one` returns the only node of that kind and fails if there are none or several:

```rust
let summary = gateway.scan_one(Some("hyphos.rotator")).await?;
let rotator = gateway.connect_node(summary).await?.node().clone();
```

```python
summary = await gateway.scan_one("hyphos.rotator")
rotator = await gateway.connect_node(summary)
```

## One Program per Port

Only one program can hold a board's USB port. Close yours before you run the `hyphos` command on the same board.
