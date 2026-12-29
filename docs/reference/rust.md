# Rust API

The host API of the `hyphos` crate. For setup, see the [Rust SDK](../guides/sdks/rust.md). Signatures and types are on
[docs.rs](https://docs.rs/hyphos).

## Features

| Feature | Default | Adds |
| --- | --- | --- |
| `host` | yes | Discovery, handles and USB |
| `log` | no | Host events for programs that use `log` instead of `tracing` |
| `firmware` | no | The types nodes are written with; use it with `default-features = false` |
| `testing` | no | An in-process byte stream for tests of the transport |

`hyphos::prelude::*` exports what each enabled feature needs.

## Find and Connect

| Item | Does |
| --- | --- |
| `usb_devices()` | Lists attached Hyphos USB devices without opening them |
| `discover()` | Opens every attached board at once and returns those that answer within two seconds |
| `discover_identifier(identifier)` | The same, for one kind of node |
| `DiscoveredNode::connect()` | Checks the board is still the same one, then returns a `ConnectedNode` |
| `ConnectedNode` | `Gateway(GatewayNode)` or `Generic(NodeHandle)`; `node()` gives the handle of either |
| `DeviceSelector` | `Only`, `Id(NodeId)` or `Port(String)` |
| `touch_bootloader(selector)` | Puts a board into its bootloader |

## `NodeHandle`

Cheap to clone. Clones share one connection and one lease, and the last one to be dropped releases it.

| Method | Does |
| --- | --- |
| `connect(selector)` | Opens an attached board |
| `id()`, `is_remote()` | The node's ID, and whether a gateway forwards to it |
| `with_timeout(duration)` | A handle whose requests use this deadline |
| `describe()`, `status()` | Identity, label and peripherals; identity and pins |
| `peripherals(&description)` | Names each declared peripheral, with its state |
| `identify()` | Makes the board show itself |
| `descriptor()`, `catalog()` | The operations with schemas; their keys and fingerprints |
| `operation(identifier, &json)` | Calls by name and waits for the JSON response |
| `start_operation(identifier, &json)` | Calls by name and returns the `Invocation` |
| `call::<O>(&request)` | Calls with types and waits for the response |
| `start::<O>(&request)` | Calls with types and returns the `Invocation` |
| `configure_aux_gpio(gpio, mode)` | Sets a pin |
| `pulse_aux_gpio(gpio, duration)` | Starts a pulse of 1 ms to 60 s, in whole milliseconds |
| `acquire_lease(duration)`, `release_lease()`, `lease()` | Takes, releases and reads the [lease](../guides/hosts/leases.md) |
| `invocation(id)`, `invocation_status(id)` | An earlier invocation by its ID |
| `diagnostics()`, `journal()`, `journal_page(after)` | Counters; the journal, whole or one page |
| `restart(bootloader)` | Restarts the board, into its bootloader with `Some(Bootloader::Usb)` |
| `request(call)` | Sends any runtime request with its typed answer |

The host reads a node's catalog and descriptor once and keeps them, the descriptor by its fingerprint. If the node was reflashed since,
the next call reads them again and retries once.

## `Invocation`

| Method | Does |
| --- | --- |
| `id()` | The invocation's ID |
| `status()` | Reads the snapshot as it is now |
| `completed()` | Waits for success; an error if the work stopped or failed |
| `settled()` | Waits for any end and returns the snapshot |
| `response::<T>()` | Waits for success and decodes the response |
| `cancel()` | Cancels the work and returns the snapshot cancellation left |

An `InvocationSnapshot` has `state` (`Active`, `Completed`, `Stopped` or `Failed`), `error`, `cleanup_error`, `lanes` and the encoded
`response`.

## `GatewayNode`

| Method | Does |
| --- | --- |
| `connect(selector)` | Opens an attached gateway; with `Only`, the single gateway among several boards |
| `node()` | The gateway's own `NodeHandle` |
| `scan()`, `scan_page(after)` | The nodes the gateway knows, all or one page |
| `scan_one(kind)` | The only one of a kind, or an error |
| `remote(id)` | A handle for a node behind the gateway, without asking it |
| `connect_node(target)` | The same for a scan result; for an ID, it asks the node first |

## Errors

Every call returns `hyphos::Result`. `hyphos::Error` has these variants:

| Variant | Meaning |
| --- | --- |
| `DeviceNotFound`, `DeviceIdNotFound` | No such board is attached |
| `AmbiguousDevices` | Several matched; it lists them |
| `Device`, `Connection` | The port could not be opened, or the connection broke |
| `Timeout` | No answer in time, or the operation ran past its limit |
| `ProtocolMismatch` | Host and board run different wire versions |
| `UnexpectedResponse` | The answer does not match the request |
| `InvalidArgument`, `Payload` | Refused before sending: a bad argument, or a body that does not fit the schema |
| `InvalidInput` | The node refused the values |
| `OperationMissing`, `OperationMismatch` | The node does not serve the operation, or serves another version of it |
| `UnknownOperation` | No descriptor describes the operation |
| `InvocationStopped`, `InvocationFailed` | The work was cancelled or failed |
| `AuxGpio` | A pin was refused; it names the pin and the reason |
| `Busy` | The queue is full or the resource is in use |
| `Leased` | Another holder has the lease |
| `Unavailable` | Missing or faulted hardware, or no answer by radio |
| `NodeUnreachable` | The gateway has not heard the node for a while |
| `NotFound` | The node, lane or invocation does not exist |
| `Unsupported`, `Unauthorized`, `Conflict` | The node cannot do this, not for this caller, or not in this state |
| `DuplicateRequest` | A request ID came back with other contents |

## Journal

`hyphos::journal` follows a node's journal. `Cursor::next(&node)` returns the entries since the last call; `Header` and `Record` are the
lines that `hyphos record` writes. A record's `id` is its event's name, such as `hyphos.mesh.transmit`; files recorded by 0.1.9 and earlier
say `hnm.` instead of `hyphos.`.
