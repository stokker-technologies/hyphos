# Python API

Everything the `hyphos` package exports for calling nodes. For setup, see the [Python SDK](../guides/sdks/python.md). The package ships
type stubs.

Methods marked *async* are coroutines: they start when awaited.

## Find and Connect

| Item | Does |
| --- | --- |
| `usb_devices()` | Lists attached Hyphos USB devices without opening them, with `id`, `label` and `port` |
| *async* `discover(identifier=None)` | The attached boards that answer within two seconds, or those of one kind |
| `DiscoveredNode` | `info`, `kind`, `port` and *async* `connect()`, which returns a `GatewayNode` or a `NodeHandle` |
| `DeviceSelector` | `only()`, `id(NodeId)` or `port(str)` |
| `NodeKind.GATEWAY` | The gateway's identifier, `hyphos.gateway` |

## `NodeHandle`

| Member | Does |
| --- | --- |
| *async* `connect(selector=None, *, port=None, device=None)` | Opens an attached board |
| `id`, `is_remote` | The node's ID, and whether a gateway forwards to it |
| `with_timeout(seconds)` | A handle whose requests use this deadline |
| *async* `describe()`, `status()` | Identity, label and peripherals; identity and pins |
| *async* `peripherals()` | Each declared peripheral by name, with its state |
| *async* `identify()` | Makes the board show itself |
| *async* `operations()` | A list of dicts: identifier, label, description, tags and rules |
| *async* `descriptor()`, `catalog()` | The whole descriptor, or the keys and fingerprints, as dicts |
| *async* `operation(name, body=None)` | Calls by name, waits, and returns the decoded response |
| *async* `start_operation(name, body=None)` | Calls by name and returns the `Invocation` |
| *async* `set_gpio(gpio, mode)` | Sets a pin |
| *async* `pulse_gpio(gpio, duration)` | Starts a pulse; `duration` is a `timedelta` of 1 ms to 60 s |
| `lease(duration=None)` | Holds the [lease](../guides/hosts/leases.md) for an `async with` block |
| *async* `acquire_lease(duration=None)`, `release_lease()`, `lease_status()` | Takes, releases and reads the lease; seconds |
| `invocation(id)`, *async* `invocation_status(id)` | An earlier invocation by its ID |
| *async* `diagnostics()`, `journal()`, `journal_page(after_sequence)` | Counters; the journal, whole or one page |
| *async* `restart(bootloader=None)` | Restarts the board, into its bootloader with `Bootloader.USB` |

## `Invocation`

| Member | Does |
| --- | --- |
| `id` | The invocation's ID |
| *async* `status()` | Reads the snapshot as it is now |
| *async* `completed()` | Waits for success; raises if the work stopped or failed |
| *async* `settled()` | Waits for any end and returns the snapshot |
| *async* `cancel()` | Cancels the work and returns the snapshot cancellation left |

An `InvocationSnapshot` has `state` (`ACTIVE`, `COMPLETED`, `STOPPED` or `FAILED`), `error`, `cleanup_error`, `lanes` and the encoded
`response`.

## `GatewayNode`

| Member | Does |
| --- | --- |
| *async* `connect(selector=None, *, port=None, device=None)` | Opens an attached gateway; the single gateway among several boards by default |
| `node`, `id` | The gateway's own `NodeHandle` and ID |
| *async* `scan()`, `scan_page(after=None)` | The nodes the gateway knows, all or one page, each with `info` and `silent_for_s` |
| *async* `scan_one(kind=None)` | The only one of a kind, or an error |
| `remote(id)` | A handle for a node behind the gateway, without asking it |
| *async* `connect_node(target)` | The same for a scan result; for an ID, it asks the node first |

## Errors

All derive from `HyphosError`.

| Exception | Meaning |
| --- | --- |
| `DeviceNotFoundError` | No such board is attached |
| `AmbiguousDeviceError` | Several matched; the message lists them |
| `TransportError` | The port could not be opened, or the connection broke |
| `TimeoutError` | No answer in time, or the operation ran past its limit |
| `ProtocolMismatchError` | Host and board run different wire versions |
| `UnexpectedResponseError` | The answer does not match the request |
| `InvalidArgumentError` | Refused before sending: a bad argument, or a body that does not fit the schema |
| `InvalidInputError` | The node refused the values |
| `OperationError` | The node does not serve the operation, or serves another version of it |
| `InvocationStoppedError`, `InvocationFailedError` | The work was cancelled or failed |
| `AuxGpioRejectedError` | A pin was refused; see its `gpio` and `reason` |
| `BusyError` | The queue is full or the resource is in use |
| `LeasedError` | Another holder has the lease |
| `UnavailableError` | Missing or faulted hardware, or no answer by radio |
| `NodeUnreachableError` | The gateway has not heard the node for a while |
| `NotFoundError` | The node, lane or invocation does not exist |
| `UnsupportedError`, `UnauthorizedError`, `ConflictError` | The node cannot do this, not for this caller, or not in this state |
| `DuplicateRequestError` | A request ID came back with other contents |

`hyphos.TimeoutError` is not Python's built-in `TimeoutError`.

## Journal

`hyphos.journal` follows a node's journal: `Cursor` returns the entries since the last call, and `Header` and `Record` are the lines that
`hyphos record` writes.
