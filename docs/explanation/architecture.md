# Architecture

How the crates and the node runtime fit together, for people who change Hyphos. [How Hyphos Works](how-hyphos-works.md) introduces the
ideas; [Wire Protocol](../reference/wire.md) has the formats and limits.

## Crates

| Crate | Responsibility |
| --- | --- |
| `hyphos-protocol` | Shared wire types, the operation and event contract, request and response catalogs |
| `hyphos` | Public types, USB discovery, typed handles, firmware authoring exports |
| `hyphos-core` | Node runtime: invocations and lanes, leases, storage, link manager, diagnostics, UI projection, `Firmware` entry |
| `hyphos-build` | Build-script helper that links RP2040 firmware binaries |
| `hyphos-cli`, `hyphos-python` | Thin adapters over `hyphos`; the CLI also builds and flashes firmware |

Boards, peripherals, drivers, and nodes belong to the consumer. The in-repo
consumer is [`examples/feather`](../../examples/feather/README.md): the
Feather RP2040 RFM95 board with its wings, and one crate per node: the blink
and gateway starters that `hyphos new` copies, the rotator and the sidecar. It
uses only the library crates above.

### Where Things Are Registered

| Catalog | Registration | Implementations |
| --- | --- | --- |
| Node identifiers | `hyphos-protocol/src/nodes.rs` | `GATEWAY`; every other node names itself in its `METADATA` |
| Runtime requests and responses | `hyphos-protocol/src/wire.rs` | `node.rs`, `gateway.rs`, `mesh.rs` (radio framing) |
| Operation and event contract | `hyphos-protocol/src/contract.rs` | `gpio.rs`; a node's own contract lives in its crate, such as `examples/feather/nodes/rotator/src/contract.rs` |
| Runtime operation identifiers | `hyphos-protocol/src/operation.rs` | One table row per runtime operation |
| Node operation handlers | `examples/feather/nodes/<node>/src/lib.rs` | One file per operation under `operations/` |
| FeatherWings | `examples/feather/board/src/wings/mod.rs` | One file per wing: wiring, declaration, driver |

The Rust catalogs contain registrations; behavior lives in added sibling files.
There are no TOML node, request, response, or wing data catalogs.

## Runtime Topology

Each firmware binary explicitly composes long-lived Embassy residents. Bounded
channels connect link and driver owners. `Firmware::run` runs the node runner
and the link manager together in the binary's main task; the runner joins the
request loop with a fixed pool of invocation workers. Nodes spawn nothing.

```d2 title="Requests enter through the link manager and run on workers"
direction: down
usb: USB link
radio: LoRa link
links: Link manager
runtime: Shared runtime
queue: Invocation queue
a: Worker on lane A
b: Worker on lane B
da: Driver A
db: Driver B
usb <-> links
radio <-> links
links -> runtime: requests
runtime -> links: responses, events
runtime -> queue
queue -> a
queue -> b
a <-> da
b <-> db
```

### Core 0

- The link manager owns every link: the USB host link and, when the board has
  one, the radio. It reads requests from both, hands the runtime only requests
  addressed to this node (tagged with their origin link and caller), and
  delivers every response and event the runtime hands back. These are the only
  two paths between them, both one-way typed channels.
- On a routing node (a gateway is just a node with more than one link and
  routing turned on) the link manager also owns the routing state: the peer
  roster, discovery, the outbound priority queue of requests for other nodes,
  exchanges, retries, and remote invocation tracking. A USB request for another
  node goes out over the radio and its answer comes straight back to USB.
- Its USB writer sends correlated responses with a one-second timeout and drops
  the oldest of eight queued responses while the host is not reading. A stalled
  host cannot stop node dispatch. A missing radio leaves USB service available.
- One node runner owns request ordering and the runtime's managers: the
  operation manager (lease, replay cache), the event manager (per-caller event
  queues, nearby peers), and configuration storage.
- The link manager reports a USB disconnect to the runner, which ends a
  USB-held lease.
- Display residents run only after their declared wing boots successfully.
- The runner's four workers run admitted calls; a call holds its lanes, and
  the node's own locks, through execution and cleanup.

Sidecar holds its board pin tokens behind per-pin locks. Rotator calls
communicate with each axis's motor driver command and completion queues. There
is no completion pump translating motor results into node events; the awaiting
call continues its own workflow.

### Core 1

Rotator places both stepper timing residents and the MotorWing bus resident on
core 1. A stepper computes deadlines and issues driver commands; the wing resident
can combine pending I2C writes while preserving each axis's step accounting.
Core 0 remains responsible for transport and invocation orchestration. Core affinity is
explicit in `examples/feather/nodes/rotator/src/main.rs`.

### Task Priorities

Gateway and sidecar run two executors on core 0. The node runtime (radio, USB,
routing and its board tasks) runs on an interrupt executor bound to `SWI_IRQ_1`,
which preempts thread mode. The status screen runs in thread mode below it, so a
band redraw only runs while the node is idle and is interrupted when a radio or USB
event wakes the node. Only the screen's snapshot watch and the shared buses cross
the two executors, and both use critical-section mutexes. `board::priority` holds
the executor; each image's `main` starts it, spawns the node there, and serves the
screen the node hands over.

### Stack

Both executors, and every interrupt, share core 0's one stack, which takes the
RAM the statics leave. An async task's poll reserves its largest temporary on
every wake-up, so large values stay off it: the TFT band is a static buffer
drawn in wire order, the screen's snapshot is written and read in place under
a mutex rather than sent by value, and each image boots in one task and serves
in another so boot temporaries never widen the serving task's frame.
`Board::start` installs the MPU stack guard, so a write past the stack faults
there instead of corrupting the statics below it.

A call waiting for a timer or driver completion yields to Embassy. Blocking work
still blocks its executor and must be kept out of operation handlers. Interrupt
handlers should signal a bounded driver channel or Embassy signal; the call awaits
that driver result in its existing flow. This does not require a new node-level
event catalog.

### Lifecycle

The runtime owns the worker pool and all invocation storage; each worker is a
state machine the compiler sizes to the largest operation future. Nodes are
plain values built in the image's `main` and handed to
`node::Runtime::compose`. No task registry, spawned worker, or manual
handle/runner wiring is required.

Cancellation goes through the invocation API or `Context::cancel`, never by
aborting a worker. Dropping an observer future does not cancel the call.
Cleanup runs to completion before the lanes are released, while independent
lanes continue running. Awaiting completion alone does not make physical
start times simultaneous; the call and driver decide when physical activity
starts.

## Request Pipeline

`hyphos-core::node::Runtime<N, F, P>` owns one node definition, storage, replay,
the lease, diagnostics, and transport response queues. Splitting it
yields one runner and shareable transport handles. USB and mesh enter the same
runner; a node cannot replace the shared dispatcher by serving operations.

1. Record request activity and validate the exact protocol version.
2. Invoke `Node::before_request`. It may reject or rewrite the request.
3. Apply origin restrictions to the resulting request.
4. Record transport activity and apply the lease: a write may take it, which runs
   `Node::initialize`, or take it over, which ends the old lease first.
5. Resolve duplicate radio requests through the replay cache.
6. Answer `NotFound` for another node's request; a routing link manager sends
   those over the radio before they reach the runtime.
7. Answer shared entry points, or dispatch to the node's `Handle<O>` for the resolved operation.
8. Persist any staged configuration before returning its response.
9. Invoke `Node::after_response`, update diagnostics, and publish the correlated response.

Response middleware also sees rejections. Request middleware is synchronous and
must remain bounded. It executes on retries before replay lookup, so it must not
perform physical work or rely on exactly-once execution. Put physical effects in
operation handlers. A rewritten read cannot bypass the lease, and a rewritten
mesh request cannot bypass USB-only restrictions; both are regression-tested.

### Middleware

Optional `before_request(&self, &mut Request)` and `after_response(&self, &mut Response)`
methods provide synchronous middleware. Request rewriting runs before origin,
lease, and replay checks, so those gates see the rewritten request.
Use middleware for bounded inspection or transformation; put long work in operations.

### Shared Entry Points

Describe, status, identify, diagnostics, journal, invocation status, cancellation,
restart, polling, the catalog, and the lease belong to the runtime on every node. Describe
takes the identifier from `Node::METADATA` and each peripheral's state from the sealed boot report;
`node.peripheral` names one peripheral;
`node.catalog` reports the node's operations and events, one page at a time; and
`node.descriptor` serves the node's descriptor (`Node::METADATA`, `Node::LANES`, the declared
peripherals and every operation and event with its schemas) in windows serialized on demand,
so the node holds no encoded copy. Status includes board GPIO
allocation separately from current modes. Invocation status and cancellation
read the runtime's invocation records, whatever operation started them.

Node operations, GPIO included, are served by the node. The runtime resolves an
operation call's identifier through `Node::CATALOG`, checks its fingerprint
check byte and admission, decodes the request, calls the node's `Handle<O>`,
and encodes the response. An identifier the node does not serve answers
`UnknownOperation`. Gateway brokerage requires a routing link manager.

### Origin Restrictions

Gateway roster requests are direct-USB-only. Runtime and node operation
requests can arrive over USB or radio as their operation rules allow. Version and origin refusals do not trust event
acknowledgment claims. Transport origin is supplied by the link manager,
not accepted from the caller's payload.

### Lease as Activation

A lease is the node's activation, as in Harmos. `Node::initialize(holder)` runs
when a caller takes the lease, before its first write runs; an error refuses
that write. `Node::finalize(end)` runs exactly once after every attempted
`initialize`, with the reason it ended: `Released`, `Expired`, `TakenOver`,
`Disconnected`, `InitializeFailed`, or `Restart`. Before `finalize`, the runtime
cancels every running invocation and waits for each operation's `cleanup`, so
`finalize` always sees idle hardware. Both default to doing nothing. When the
USB host disconnects, a lease it holds ends with `Disconnected`; a gateway's
lease is unaffected.

### Replay Protection

Non-broadcast radio requests are keyed by source node, source boot session, and
request ID. A repeated identical request returns the cached response; reuse of
the same identity for another payload returns `DuplicateRequestConflict`.
Lease renewal precedes replay, so retries retain the lease without repeating
physical effects. A pulse retry returns the original invocation ID rather than
queuing another pulse. A host timeout still means admission is uncertain;
a new request ID is new work, not a retry of the original admission.

### Invocations and Cancellation

Every operation call is admitted as an invocation: the runtime asks the
handler for its lanes, queues the call or refuses it with `Busy`, and polls it
once before answering with its snapshot, `Completed` with the response or
`Active`. Admission does not mean physical completion. Invocation history
belongs to the runtime; no completion-event callback or per-node storage is
needed.

Calls on a shared lane run one at a time; Sidecar's two pins and Rotator's two
axes are separate lanes. Queued calls are cancelled without running or
cleanup. Cancelling running work drops its future, then awaits cleanup before
publishing terminal status. Settled invocations queue an invocation event to
the mesh peer that called them.

Invocation snapshots carry `operation`, `lanes`, `state`, `error`,
`cleanup_error`, and, once completed, the encoded `response`. Cancelled work
reports `Stopped`, timed-out or failed work reports `Failed`, and cleanup
failures are separately visible. `Invocation::status` exposes the full
snapshot; `completed` and `settled` provide the host wait policies.

The common cancellation request is available as `invocation.cancel()` in Rust
and Python. Every lease end cancels running work: a release, an expiry, a
takeover, or unplugging USB when USB holds the lease. Firmware reboot
loses queues and retained history, which are boot-local.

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

### Responses and Backpressure

USB responses are correlated by request ID and use a bounded queue with
oldest-response eviction. The independent writer has a timeout; a host that
stops reading cannot wedge the dispatcher. Mesh uses its own reply path and a
single half-duplex radio owner. Active remote invocation status is fetched from
the node; only terminal snapshots can be served from the gateway's cache.

Journal records describe observed behavior for diagnosis. They are not a second
authoring mechanism for advancing work. Settled invocations reach the mesh
caller as invocation events over the generic piggyback/acknowledgment
envelope; hosts also reconcile through invocation status.

## Gateway Scheduling

An operation call carries an admission copied from the operation's
definition: its priority. The Gateway forwards calls, responses, and events
without decoding them. It queues calls by priority, aging a waiting call one
step every 250 ms so nothing starves, keeps a reserve for calls with a
priority below 64 (such as `hyphos.rotator.stop`), and tracks every forwarded
call that answers `Active` until it settles, so new operations need no
Gateway changes.

There is no fleet-readiness API: the fleet is dynamic, and one absent leaf must not delay local gateway use.

## Adapters

The runtime reaches hardware through two adapter traits, so the link manager
and the runtime do not depend on a particular radio or flash part:

- `link::Link` carries radio frames. It declares `MTU`, the largest frame it
  carries, and implements `send`, `receive(buffer, timeout)`,
  `ready_in(length)`, and `longest_send(length)`. The adapter owns its medium's
  rules: airtime and duty-cycle accounting, half-duplex turnaround, and any
  listen-before-talk or backoff. `ready_in` tells the link manager how long
  until a frame may be sent, so a routing node listens instead of scheduling
  while the medium is closed. `longest_send` bounds how long a peer may hold
  its answer, which sets how long the manager waits for one. The `Transceiver`
  encodes envelopes and listens again until its own deadline when a link
  returns early. A node that does not route receives with `Duration::MAX`, which
  a link serves without a gap until a frame arrives: between two receive windows
  a radio misses a frame. `LoraLink` drives the RFM95 through `lora-phy`;
  `link::simulated::SimulatedLink` (feature `std`) is a scripted, deterministic
  link for tests. `link::usb::UsbLink` is the full-duplex, reliable USB host
  link over any `FrameRead`/`FrameWrite` pair. `LinkManager::new(usb, radio)`
  takes any radio link; `.routing(routes)` turns on routing with a `&'static
  mut Routes`.
- `node::storage::Storage` persists the configuration document with
  synchronous `load` and `store`; `FlashStorage` adapts NOR flash, keeping two
  checksummed, generation-numbered slots in the last two sectors. A document
  that cannot be written is dropped: the node keeps the stored one, and a call
  still waiting for its reply fails with `Unavailable`.
  `Runtime::compose` takes any storage.

## Errors

Each firmware library exports `Error` and `Result<T>`. Domain errors stay in their
own modules and become typed causes at crate boundaries. Driver connection
and boot registration return their owning crate's root error.

`hyphos_core::Error<E>` retains a flash device's concrete error without allocation;
`E` must implement `Debug` and be `'static` when wrapped at that boundary.
Invocation snapshots keep a call's error and its cleanup error separately.

Published HAL and radio errors that expose only `Debug` remain typed terminal
causes. Radio failures retain the original `lora_phy::RadioError` rather than
collapsing every cause into one marker. Root errors use `thiserror` without
requiring `std`. The Python adapter translates host errors into its existing
`HyphosError` exception hierarchy.

Native firmware tests use `defmt`'s byte-capture test runtime through development
dependencies. RP2040 images use `defmt-rtt` through the normal firmware graph.

## Mesh Tests

The deterministic firmware harness in `hyphos-core/tests/runtime/mesh.rs` drives
the production gateway dispatcher, routing link manager, transceiver, and codec over
`SimulatedLink`, a scripted link that schedules packet arrivals on the mock clock. It covers 2, 3, 4, 8, and 17 total nodes, roster paging,
addressing, lost-reply replay, queue saturation, malformed frames, and receive
deadlines. Host transport coverage checks concurrent typed handles and reversed
responses at the same sizes. These tests prescribe packet delivery; they do not
model RF capture, airtime overlap, signal strength, or board scheduling.

## Rotator

The Rotator owns its whole contract in `nodes/rotator/src/contract.rs`: the
`hyphos.rotator.*` operations and their request and response types, built on
the motor wing's `Mechanics`, `Microsteps`, `Power` and `Timing`. Nothing about
motion lives in the Hyphos library; hosts call these operations by name
(`node.operation("hyphos.rotator.move_to", ...)`) or typed, with the rotator
crate as a dependency. [`sweep.py`](../../examples/feather/nodes/rotator/sweep.py) drives it from
Python.

The Rotator holds each axis (its motor endpoint, completion queue,
configuration, and position) behind one lock, on its own lane. A move holds its
axis's lane and lock until the motor reports the move settled. If it is
cancelled, cleanup sends a stop with a distinct control identity and awaits
that exact acknowledgment, so a late move completion cannot be mistaken for
it; a failed stop leaves the axis faulted until reboot. `hyphos.rotator.move_to`
and `move_relative` answer `Reached { microdegrees }`, where the axis settled,
and `hyphos.rotator.timing { lane }` reads how punctually that axis's last
completed move stepped (`Timing`), kept outside the axis lock so it never
waits on a running move.
`hyphos.rotator.move_together` holds both lanes, validates both moves under
both locks, and starts both motors at one requested instant as one invocation;
that shared deadline is not a hardware simultaneity guarantee.
`hyphos.rotator.configure` holds both lanes and checks both driver mailboxes
before changing either.
