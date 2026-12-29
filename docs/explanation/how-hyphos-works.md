# How Hyphos Works

A **node** is a board that serves **operations**. A **host**, which is your program or the `hyphos` command, calls them by name. A
**gateway** is a node that also carries calls to other nodes by radio.

```d2 title="A host reaches one node over USB and the others through it"
direction: right
host: Host {
  python: Python
  rust: Rust
  cli: hyphos command
}
gateway: Gateway node
blink: Blink node
rotator: Rotator node
host -> gateway: USB
gateway -> blink: LoRa
gateway -> rotator: LoRa
```

## Nodes Describe Themselves

There is no shared list of what boards can do. Each node carries a **descriptor**: its name, its operations, and the schema of every request and
response. The host reads it once and can then call the node with plain JSON, even one it has never seen. That is why the gateway and
your Python code need no change when you add an operation.

An operation has a dotted name such as `hyphos.blink.set`. The first part says who defined it. A node's own identifier, such as
`hyphos.blink`, names the firmware build for people; it promises nothing about what the node serves.

## Fingerprints Catch Mismatches

On the wire a request is a few bytes, without field names, so both sides must agree on its layout. Each operation has a **fingerprint**: a
hash of its name, its rules and its schemas. If your program was compiled against another version of the operation, the host refuses the call
instead of guessing. Calls by name use the node's own schema and always fit.

## Every Call Is an Invocation

A call may take a microsecond or a minute, and both work the same way. The node starts the work as an **invocation**. If it is done at once, the
response comes back with the answer. If not, the host gets the invocation's ID and waits for it.

Keeping the work on the board matters most over radio. A pulse of 250 ms is timed by the node, so a lost packet cannot stretch it. When work is
cancelled or fails, the node runs a **cleanup** that returns the hardware to a safe state.

## Lanes Share Hardware

A **lane** stands for something only one call may use at a time: a motor axis, a pin. Calls that need the same lane queue; others run side by
side. The author of a node declares the lanes, and callers never deal with them.

## One Writer at a Time

Two programs that write to one node would fight. The first write takes a **lease** on the node, and other writers are refused until it ends.
Readers are always welcome. If a holder disappears, its lease expires and the node cancels its work, so hardware is not left running
for a program that is gone.

A host on the USB cable outranks a gateway: whoever stands next to the board wins.

## Peripherals Are Declared

Firmware lists what is wired to the board. The compiler checks that list, so two devices on one pin never become an image. At start the node
reports which devices are present, and a node whose required device is missing still answers questions about itself.
[Hardware Safety](hardware-safety.md) has the limits of that promise.

## Where the Words Come From

Hyphos shares its vocabulary with [Harmos](https://github.com/stokker-technologies/harmos), a plugin host for desktop and server programs. The node
runtime plays the host's part, and a node's operations are compiled in.

## Read On

- [The Mesh](mesh.md): what happens between a gateway and its nodes.
- [Architecture](architecture.md): the crates and the runtime, for people who change Hyphos.
