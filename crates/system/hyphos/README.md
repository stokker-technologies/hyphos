# Hyphos Host Contracts

Hyphos calls operations on RP2040 boards by name, over USB or LoRa. New here? Start with the
[Hyphos README](https://github.com/stokker-technologies/hyphos#readme); this page is the reference for the host
API and the wire rules.

`hyphos` is the one public Rust facade, used by host applications and firmware
authors. Host support is the default feature. Firmware uses
`default-features = false, features = ["firmware"]`. The Python adapter mirrors
the typed host API through PyO3.

## Crate Boundaries

The optional `testing` feature supplies an in-process byte-stream backend under
`hyphos::testing`. Host integration stories use it to drive the real framing,
request, typed-handle, and invocation logic without USB hardware. The local
`test:rust:extended` task enables this feature; ordinary host and Python users
use the default features.

| Crate | Responsibility |
| --- | --- |
| `hyphos-protocol` | Shared wire types, the operation and event contract, request and response catalogs |
| `hyphos` | Public types, USB discovery, typed handles, firmware authoring exports |
| `hyphos-core` | Node runtime: invocations and lanes, leases, storage, link manager, diagnostics, UI projection, `Firmware` entry |
| `hyphos-build` | Build-script helper that links RP2040 firmware binaries |
| `hyphos-cli`, `hyphos-python` | Thin adapters over `hyphos`; the CLI also builds and flashes firmware |

Boards, peripherals, drivers, and nodes belong to the consumer. The in-repo
consumer is [`examples/feather`](../../../examples/feather/README.md): the
Feather RP2040 RFM95 board with its wings, and one crate per node: the blink
and gateway starters that `hyphos new` copies, the rotator and the sidecar. It
uses only the library crates above.

## Identity, Nodes, And Operations

Hyphos mirrors a Harmos host. The node runtime is the host: it owns
admission, invocations, events, the journal, and the mesh. A node is a Rust
type implementing `hyphos::Node`: its `METADATA`, the tuple of
operations it serves, and the tuple of events it emits. Each operation is a
type implementing `hyphos::Operation`, with a dotted identifier such as
`hyphos.gpio.pulse`, explicit request and response types, and its rules
as associated constants; the node serves it by implementing `Handle<O>`. No
macros are involved. The Gateway is an opaque router, and the host library is
the client.

`NodeInfo` contains `id`, `identifier`, and `firmware`. `firmware` is the
node build's own version, its required `Node::VERSION` (usually
`FirmwareVersion::parse(env!("CARGO_PKG_VERSION"))` in the crate that defines
the node), so a downstream firmware reports its own release. The node's
descriptor carries the same `version` and the Hyphos `runtime` it was built
with (`RUNTIME_VERSION`). `identifier` is the
node's `METADATA.identifier`, a dotted label of at most 24 bytes such as
`hyphos.gateway`, `hyphos.rotator`, or `hyphos.sidecar`
(`hyphos::kinds`). It names a firmware build for people and selection;
it implies no API. What a node serves is its runtime operations plus the
operations `node.catalog` reports, so a host may control a node it has never
seen.

`Metadata` follows the Harmos shape: `identifier`, `label`, `description`, and
`tags`, built with `Metadata::new(identifier, label)` and the `description`
and `tags` builders. Nodes, operations, and events all carry one; only the
identifier reaches the wire, through keys and fingerprints.

Requests, responses, event payloads, and errors encode as a one-byte
identifier followed by a body, never as an enum position; see
[Operations And Invocations](#operations-and-invocations).

The Rust catalog locations are:

| Catalog | Registration | Implementations |
| --- | --- | --- |
| Node identifiers | `hyphos-protocol/src/nodes.rs` | `GATEWAY`; every other node names itself in its `METADATA` |
| Runtime requests and responses | `hyphos-protocol/src/wire.rs` | `node.rs`, `gateway.rs`, `mesh.rs` (radio framing) |
| Operation and event contract | `hyphos-protocol/src/contract.rs` | `gpio.rs`; a node's own contract lives in its crate, such as `examples/feather/nodes/rotator/src/contract.rs` |
| Runtime operation identifiers | `hyphos-protocol/src/operation.rs` | One table row per runtime operation |
| Node operation handlers | `examples/feather/nodes/<node>/src/lib.rs` | One file per operation under `operations/` |
| FeatherWings | `examples/feather/board/src/wings/mod.rs` | One file per wing: wiring, declaration, driver |

### Operations And Invocations

Hyphos follows the Harmos vocabulary. An operation is what a host calls: a
dotted identifier such as `node.status` or `hyphos.gpio.pulse`, its USB,
mesh, write, and priority rules, and its typed request and response. An
invocation is one run of an operation, identified by its `InvocationId`: every
call is one invocation, whether it completes at once or keeps running, such as
a move or a pulse. The node's `Handle<O>::call` is the work itself; there is no
separate job.

An operation declares its rules as associated constants with defaults:
`USB = true`, `MESH = true`, `WRITE = false`, `PRIORITY = 128` (lower numbers
are more important, `0` is reserved for the runtime), and `TIMEOUT = None`.
A timeout fails the invocation with `Error::Timeout` once it has run that
long.
`DEFINITION` derives its key (FNV-1a of the identifier) and fingerprint at
compile time; a malformed identifier or rule fails the build.

Operation identifiers are one byte, split in two ranges:

- `0x00`-`0x3F` are runtime operations. `wire::operation::OPERATIONS` lists
  them; firmware admission reads the same table, and the
  `operation_table_frozen` test pins it. A change to anything a runtime
  operation carries gives it a new identifier; never reuse or renumber one.
- `0x40`-`0xFE` are node operations, assigned per node: operation `n` of the
  node's `Operations` tuple takes `0x40 + n`, and event `n` of its `Events`
  tuple takes event kind `0x40 + n`. `node.catalog { start }` returns one page
  of at most eight entries, operations first and then events, each with its
  key and fingerprint. `0xFF` stays the error response tag.

An operation's fingerprint hashes its identifier, its rules, and the postcard
schemas of its request and response; an event's hashes its identifier and
schema. The host refuses an operation whose fingerprint differs from its own
definition (`Error::OperationMismatch`) instead of guessing at the encoding,
as a Harmos host refuses a mismatched plugin contract. Every operation call
also carries one check byte folded from the fingerprint, so a node answers a
stale host with `UnknownOperation`; the host then reloads the catalog once and
retries.

A node declares its lanes as `Node::LANES`, at most `MAX_LANES` (8), each
with `Metadata`; a `LaneId` is the zero-based index into that list. For each
call, `Handle<O>::lanes(&request)` names the lanes it holds (`LaneSet`, none
by default). Calls whose lanes do not overlap run in parallel on a fixed pool
of `WORKERS` (4); a call waiting for a lane queues in priority order, then
arrival order, and reserves that lane against less important calls behind it.
`MAX_QUEUED` (8) calls may wait at once, and the node keeps the last
`MAX_RECORDS` (16) invocation records.

The runtime polls a call once before answering. Every call answers with
`Response::Operation(InvocationSnapshot)`: `Completed` with its encoded
response if the handler finished on that poll, otherwise `Active`, and the
host awaits completion through `node.invocation_status` and invocation events.
An error on that first poll answers as the error itself. When a call fails,
times out, or is cancelled, its future is dropped and then
`Handle<O>::cleanup` runs to return its hardware to a safe state; a cleanup
failure is reported separately as `cleanup_error`. Handlers take `&self`:
state that a call changes lives behind the node's own locks, and
`Context::cancel(lanes)` and `Context::idle(lanes)` let an operation such as
the example Rotator's `hyphos.rotator.stop` cancel and wait out the work on a lane it does not hold.

An operation call carries an admission copied from the operation's
definition: its priority. The Gateway forwards calls, responses, and events
without decoding them. It queues calls by priority, aging a waiting call one
step every 250 ms so nothing starves, keeps a reserve for calls with a
priority below 64 (such as `hyphos.rotator.stop`), and tracks every forwarded
call that answers `Active` until it settles, so new operations need no
Gateway changes.

`node.describe` returns the node's label from its metadata
(`NodeDescription::label`, such as `Gateway`, at most 24 bytes; a gateway
shows it on its nearby-node screen pages), the runtime operations a node serves
(`NodeDescription::operations`) and the state of each declared peripheral in
boot order (`NodeDescription::peripherals`: required or optional, and ready,
absent or faulted); `node.peripheral { index }` names one
(`PeripheralReport`, with its dotted identifier such as
`adafruit.motor_featherwing`). While a required peripheral is not ready, the
node answers its own operations with `Unavailable` and still serves every
runtime operation. `node.cancel_invocation` answers with the
invocation's snapshot as cancellation left it: terminal, or still `Active`
while its cleanup runs, matching Harmos's cancel.

`node.descriptor { offset, length }` serves the node's descriptor: its
metadata, firmware `version` and Hyphos `runtime` versions, lanes and declared peripherals, then every operation with its
metadata, rules and postcard request and response schemas, then every event
with its schema. The node serializes it on demand and answers one window
(`DescriptorChunk`: fingerprint, total length, offset, bytes) of at most 192
bytes over USB and 63 over the mesh, so the worst-case answer fits one radio
packet; `length: 0` asks for the link's full window. The fingerprint is the
FNV-1a hash of the whole encoding, so hosts fetch a descriptor once per
firmware build and only on demand.

Wire version 24 keeps the frame header (version, request ID, destination) and
these rules:

- A new runtime operation is a new table row with an unused identifier. Older
  firmware answers it with `UnknownOperation` instead of failing the whole
  frame, so the host reports `Unsupported`.
- A frame from another wire version, or with an unreadable body, is answered
  with `UnsupportedVersion` or `InvalidInput` carrying its request ID, over
  USB and over the mesh.
- New error codes and event kinds carry no payload that later fields depend
  on: a host decodes an unknown code as `Error::Unknown` and an unknown event
  as `EventPayload::Unknown`, which still advances the event cursor.
- An operation request body holds at most 96 bytes; over the mesh, the whole
  request must also fit one 96-byte packet with its header.

## Rust Host API

Use `hyphos::prelude::*` for shared protocol types, host discovery
and typed handles, and firmware authoring types when their features are enabled.
Board and wing types additionally require an ARM target and the `firmware` feature.
The same items remain available through their existing crate paths.

```rust
use hyphos::prelude::*;
use std::time::Duration;

let devices = hyphos::discover_identifier("hyphos.sidecar").await?;
let device = devices.first().ok_or(hyphos::Error::DeviceNotFound)?;
let ConnectedNode::Generic(sidecar) = device.connect().await? else {
    unreachable!("the discovery entry rechecks identity and kind")
};
let invocation = sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_millis(250)).await?;
let snapshot = invocation.completed().await?;
assert!(snapshot.cleanup_error.is_none());
let status = sidecar.status().await?;
```

`discover()` enumerates and handshakes all attached Hyphos USB devices at once,
giving each two seconds to describe itself. A device that does not answer is logged and left out;
the call fails only when none answers.
`discover_identifier(kinds::GATEWAY)` filters by the node identifier the firmware reports.
Opening a discovered entry rechecks both its device ID and identifier.
`NodeHandle::connect` and `GatewayNode::connect` accept a `DeviceSelector` for
direct selection.

Gateway returns the same enum for mesh nodes:

```rust
use hyphos::prelude::*;

let gateway = GatewayNode::connect(DeviceSelector::Only).await?;
let summary = gateway.scan_one(Some("hyphos.rotator")).await?;
let rotator = gateway.connect_node(summary).await?;
let reached = rotator.node().operation("hyphos.rotator.move_to", &move_to_json).await?;
```

`NodeHandle` exposes runtime requests, the typed `request<C: Call>` escape
hatch, node operations, and the library's GPIO operations
(`configure_aux_gpio`, `pulse_aux_gpio`); mesh scans belong to `GatewayNode`.
Every node other than a gateway connects as `ConnectedNode::Generic(NodeHandle)`:
what it can do comes from its descriptor, not from a typed class in this
library.

Node operations are called typed or by identifier:

```rust
use hyphos::prelude::*;

// Typed, with the node crate's own operation types as a dependency:
node.call::<Stop>(&Stop { lane: LaneId(1) }).await?;
let invocation = node.start::<MoveTo>(&move_to).await?;
// Or by name, from the node's descriptor:
let reply = node.operation("hyphos.rotator.stop", &serde_json::json!({ "lane": 1 })).await?;
```

`call::<O>` encodes `O::Request`, awaits the invocation, and decodes
`O::Response`; `start::<O>` returns the `Invocation` handle as soon as the
node admits the call, and `Invocation::response::<T>()` awaits and decodes it
later. Typed calls resolve the operation's per-node identifier through
`node.catalog()`, which reads every catalog page and caches the result.

`operation` and `start_operation` need nothing registered: they encode the
JSON body against the node's own `NodeDescriptor`, which
`node.descriptor()` reads chunk by chunk and caches in the process by
fingerprint, so a second node running the same build costs one read. An
identifier the node does not serve is `OperationMissing`. `NodeDescriptor::to_json` exports a descriptor for
offline tools (`hyphos descriptor --output node.json` on the CLI), and
`OperationDescriptor::of::<O>()` builds one operation's entry from firmware
sources.

Both kinds of call recover from a reflash the same way: when the cached
catalog or descriptor does not fit the call, or the node refuses it as
unknown, the host reads it again and tries once more. One that was already read
for that same call is not read twice.

## Python Host API

```python
import asyncio
from datetime import timedelta
import hyphos

async def main():
    devices = await hyphos.discover("hyphos.sidecar")
    sidecar = await devices[0].connect()
    assert isinstance(sidecar, hyphos.NodeHandle)

    invocation = await sidecar.pulse_gpio(hyphos.AuxGpioId(1), timedelta(milliseconds=250))
    snapshot = await invocation.completed()
    assert snapshot.cleanup_error is None
    print(sidecar.id, devices[0].kind)
    print([operation["label"] for operation in await sidecar.operations()])

asyncio.run(main())
```

Every asynchronous call is a coroutine: it starts when awaited, so
`asyncio.run(hyphos.discover())` and `asyncio.create_task(node.status())` work.
`discover(identifier=None)` filters attached nodes by their metadata
identifier. Use `await hyphos.discover(hyphos.NodeKind.GATEWAY)` to find gateways. For mesh
selection, `await gateway.scan_one("hyphos.rotator")` followed by
`await gateway.connect_node(summary)` returns a `NodeHandle`. Identifiers are
plain strings, so any dotted label works. The published stubs express the
connection result as `GatewayNode | NodeHandle`, allowing `isinstance`
narrowing.

`await node.operations()` lists a node's operations with their identifiers,
labels, descriptions, tags, per-node ids and rules; `await node.descriptor()`
returns the whole descriptor as a dict, and `await node.catalog()` lists the
operations and events with their keys and fingerprints. `await
node.operation("hyphos.rotator.stop", {"lane": 1})` calls any operation the
node describes with a JSON-compatible body and returns its decoded response
once the invocation completes; nothing is registered on the host.
`start_operation` takes the same arguments and returns the `Invocation` as soon as
the node admits it, so the work can be cancelled with `await invocation.cancel()`.
Missing or mismatched operations raise `OperationError`. `NodeInfo.identifier` is the node's dotted identifier.

Host warnings, such as an attached board that `discover()` leaves out because it
did not answer, reach Python's `logging` under the `hyphos` logger. Python prints
them on standard error unless the application configures logging;
`logging.getLogger("hyphos").setLevel(logging.DEBUG)` adds failed requests. A
thread of their own delivers them, so a slow handler never stalls a connection.

## Leases

A node runs writes for one holder at a time: its lease holder, a USB host or a
gateway in one boot session. Reads stay open to everyone.

- A write on a free node takes the lease implicitly, saving a LoRa round
  trip. `node.lease.acquire { duration_ms }` takes it explicitly or changes
  its duration (60 s by default, 1 s to 10 minutes), `node.lease.release`
  ends it, and `node.lease` reads the holder and the time left.
- Every command from the holder renews the lease. Expiry is frozen while any
  invocation runs, so a long move needs no renewal; the countdown resumes
  when the node is idle.
- USB always outranks a gateway: a USB write takes the lease from a gateway
  holder, never the reverse. A rebooted gateway reclaims its own lease on its
  next write. Any other write from someone else answers `Leased { holder }`.
- Every lease end, release included, cancels the work started under it and
  waits for each operation's cleanup before the node's `finalize` runs. A host
  that wants long work to finish keeps the lease until it completes.

In Rust, `NodeHandle::acquire_lease(duration)`, `release_lease()`, and
`lease()` map to these operations. A handle that called an operation releases
the lease, best effort, when its last clone drops; expiry is the guarantee if
that release never arrives. In Python, `async with node.lease():` holds the
lease for a block, with `acquire_lease`, `release_lease`, and `lease_status`
alongside; a refused write raises `LeasedError`.
`NodeHandle::peripherals(&description)` (Python `await node.peripherals()`)
names every peripheral the description declares, with its state. The CLI waits for each command's
work to finish before it exits and releases.

## Device Selection

The CLI uses one command tree. With exactly one node attached over USB, that
node is selected automatically. With several attached, the single Gateway
takes precedence; otherwise select the attachment with `--device <id>` or
`--port <serial-port>`. IDs have six decimal digits. `--node <id>` addresses a
remote node through the selected Gateway; without it, commands address the
attached node itself.

```sh
mise run dev:cli -- --device 273282 status
mise run dev:cli -- --device 273282 --node 566114 status
mise run dev:cli -- --port /dev/ttyACM1 status
```

`--port` (`DeviceSelector::Port`) also opens a serial port that does not
enumerate as a Hyphos USB device, such as a USB-serial bridge, a forwarded
port, or a node runtime simulated on the host behind a pseudo-terminal
(`hyphos_core::simulator`, feature `simulator`). The
host then sends `node.describe` to `NodeId::BROADCAST`, which the attached node
answers itself, and addresses the node by the ID it reports.
A port that does not exist is `DeviceNotFound`; one that exists but cannot be
opened, for example because another program holds it, is `Error::Device` with
the port and the reason.

Ambiguous-device errors list the attached nodes. Remote addressing requires a
Gateway, and gateway brokerage commands such as `nodes` remain gateway-only.
USB product strings start with the `Hyphos Node` prefix, which discovery
matches. Node kinds use the `hyphos.*` labels above.

On Linux, grant the current user access to the serial device. Fedora and Debian
family systems commonly use `sudo usermod -aG dialout $USER`, followed by a new
login. Windows exposes the node as a COM port without an additional driver.

The Python distribution is named `hyphos` and imports as `hyphos`.
Build with `mise run build -- --profile dev`; `mise run dev:python` installs the
extension for local development. Wheels are ABI3 packages for each native host.
Stable releases publish Rust libraries to crates.io, ABI3 wheels to PyPI, and CLI archives, firmware, wheels, compliance notices, `release.json` and `SHA256SUMS` to GitHub. The CLI (binary `hyphos`) is not on crates.io; consumers install it with mise from the GitHub release (`github:stokker-technologies/hyphos`, asset `hyphos-cli-*-<target>`).
Protected `ci.yml` jobs use trusted publishing in the `release` environment.
Source builds do not require a published package.

## Operation Ownership

`NodeHandle` owns the GPIO calls (`set_gpio` and `pulse_gpio` in Python) and
calls any other operation by name or typed. Python invocations are native awaitables, so calls on
independent lanes can run with `asyncio.gather`. `invocation.cancel()` requests cleanup without
terminating the worker and returns the snapshot cancellation left; await
`settled()` for the final state. Unplugging
USB ends a lease that USB holds, which cancels its work; work started through a
gateway goes on while the host is away (see [Leases](#leases)).
Execution and cleanup failures remain distinct in invocation snapshots.

Universal requests live on `NodeHandle`; `GatewayNode` reaches its own through
the `node()` accessor in Rust and `node` property in Python.
Firmware hardware belongs to the node, behind its own locks; the runtime's
worker pool runs handlers and owns all invocation storage. Completion futures
compose with Embassy `join`.

## Transport And Diagnostics

USB has one framing reader and writer and correlates concurrent requests by
request ID. Callers do not hold a connection-wide lock while awaiting responses;
completed requests can return out of order. A corrupt frame costs one frame,
not the connection. The half-duplex radio resident exclusively owns the RFM95
and executes one selected transaction at a time.

LoRa exchanges use a random boot-session ID, a 32-bit request ID, three bounded
interactive attempts, a fixed low-latency retry interval, and receiver-side
response replay. Retries reuse the same session/request pair. Background
discovery and maintenance use one short attempt rather than a foreground retry
budget. Every operation call answers with its invocation snapshot; status reads
the invocation's state, including cleanup errors.

### Remote Readiness And Refusals

`GatewayNode::connect` verifies the USB gateway only. `remote(id)` constructs an
addressed handle without probing it; `describe()` sends `Describe` and returns
what the node reports. Neither gateway connection nor a cached roster
entry guarantees a live radio exchange. `scan` reads that cached roster.

For a registered node, an exhausted radio exchange returns `Unavailable`; an
unsuccessful probe of an unknown ID returns `NotFound`. The gateway asks three
times, 20 ms apart, and listens for 200 ms each time, so a lost frame is retried
soon. A node that has spent its duty cycle holds its answer until it may
transmit, and hears nothing until then. So some attempts also wait out the
longest such hold, about 1.1 seconds in total: the third for a node that was
quiet for that long, every retry for one that was not, and all three while the
node is holding its answers. A node that missed its last exchange gets 200 ms
per attempt until it answers again, so one dead node refuses even 16 calls
before the host's 20-second remote timeout; several nodes lost at once can
exceed it.

A malformed packet, or a request from another wire version, is discarded within
the same receive window; unrelated packets do not restart its deadline. A radio
driver failure ends that attempt, and the remaining attempts still run.

Retrying a read such as `Describe` is safe, within the caller's existing overall
deadline. A new mutation call uses a new request ID: do not blindly retry an
uncertain admission, because its physical work may already have started. Firmware
retries retain the original ID and replay the response. `Unavailable` also covers
missing or faulted hardware, failed configuration persistence, and motor
driver failure or completion timeout; an operation's own `TIMEOUT` fails with
`Timeout`. Repeated calls cannot repair
every cause. A stale roster entry can persist until both eight consecutive
failures and four minutes of silence justify eviction.

There is no fleet-readiness API today. Prefer a future explicit, deadline-bounded
remote probe over waiting for the entire fleet inside USB gateway connection:
the fleet is dynamic, and one absent leaf must not delay local gateway use.
Such an API would establish only that one node answered a read at that instant.

### Multi-Node Bounds

The Gateway has capacity for 16 registered nodes and 32 pending radio requests,
including two slots reserved for calls with a priority below 64. Selection
orders work by priority (interactive 128, invocation polling 160, maintenance
192, discovery 224, or the call's own admission priority), aged one step per
250 ms of waiting, then oldest first and least-recently served node. Maintenance deadlines are staggered over thirty seconds,
and any answered exchange with a node counts as its poll. A missed poll is retried after two seconds, doubling per
miss up to thirty seconds; an
arriving host request takes precedence over new background work. Node listings
are paged in stable ID order. Best-effort broadcast discovery continues while
nodes are registered so newly powered nodes can join without a Gateway restart.

These are shared bounds, not per-node credits: the host allows 16 in-flight USB
requests, and the gateway holds those waiting for the radio in the queue above.
Excess requests return `Busy`. Firmware has eight input slots, eight USB response
slots with oldest-response eviction, six cached radio replies per node, and one
mesh reply slot for its single radio resident. Nearby/UI observations hold 16
peers. Each node runs four workers, queues eight calls, and keeps 16
invocation records; the gateway tracks 32 running invocations across leaves.
The two motor/GPIO lanes and two reserved slots are not two-peer limits.

Radio routing is a gateway-to-leaf star on one channel, not multi-hop relaying.
Each leaf has its own request sequence at the gateway; duplicate detection uses
source ID, source boot session, and request ID at the receiving node. Distinct
physical boards must have distinct six-digit IDs; there is no duplicate-ID
negotiation. Each leaf has its own lease, so adding another leaf does not take
another leaf's lease. `Leased` rejects writes from another gateway; reads,
including the typed-handle `Describe`, remain open.

The deterministic firmware harness in `hyphos-core/tests/runtime/mesh.rs` drives
the production gateway dispatcher, routing link manager, transceiver, and codec over
`SimulatedLink`, a scripted link that schedules packet arrivals on the mock clock. It covers 2, 3, 4, 8, and 17 total nodes, roster paging,
addressing, lost-reply replay, queue saturation, malformed frames, and receive
deadlines. Host transport coverage checks concurrent typed handles and reversed
responses at the same sizes. These tests prescribe packet delivery; they do not
model RF capture, airtime overlap, signal strength, or board scheduling.

Transport establishes request origin; caller metadata does not establish it.
Gateway brokerage arriving over radio is rejected before replay and dispatch.
Ordinary node reads remain open over radio; writes need the node's
[lease](#leases). A radio source ID is a transport identity, not a
cryptographically authenticated principal.

The command prints results on standard output, and errors and host warnings, such as
an attached board that does not answer, on standard error.

`diagnostics` projects the selected node's live request counters; `events` reads
its bounded in-memory journal. `record journal.jsonl` follows events into the
versioned `hyphos::journal` record schema until Ctrl-C, which stops it at once
even while it is catching up. A record's `id` is its event's name, such as
`hyphos.mesh.transmit`; files recorded by 0.1.9 and earlier say `hnm.` instead of
`hyphos.`. Recording does not await or fill the behavioral mailbox. Journal sequence
numbers and boot-relative timestamps are local to each node; compare intervals and
ordering rather than absolute timestamps between boards. Capture evidence before rebooting.

`restart` reboots the selected attached node; `--node <id> restart` forwards
the request and needs the node's lease like any write; the lease ends,
cancelling its work, before the node restarts. `--bootloader` enters
the selected node's USB BOOTSEL mode.

Connection requests include queueing, USB writing and response waiting in their existing deadline.
A stalled or partially written USB frame terminates the driver and its reader, releasing the transport; reconnect before issuing another command.
GPIO writes and pulses are never replayed automatically after an uncertain acknowledgement.
Host `tracing` events report the node, request type, remote route, deadline and failure; failed discovery probes name the USB port instead.
The application owns subscriber installation and capturing those messages. Serial-open errors include the port in their returned error.
