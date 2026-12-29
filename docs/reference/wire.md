# Wire Protocol

What travels between a host, a gateway and a node, with the exact numbers. For people who change Hyphos or debug it on the air; the code is in
[`hyphos-protocol`](../../crates/common/hyphos-protocol/src/lib.rs).

## Operation Identifiers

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

## Fingerprints

An operation's fingerprint hashes its identifier, its rules, and the postcard
schemas of its request and response; an event's hashes its identifier and
schema. The host refuses an operation whose fingerprint differs from its own
definition (`Error::OperationMismatch`) instead of guessing at the encoding,
as a Harmos host refuses a mismatched plugin contract. Every operation call
also carries one check byte folded from the fingerprint, so a node answers a
stale host with `UnknownOperation`; the host then reloads the catalog once and
retries.

## Versions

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

## Descriptors

`node.descriptor { offset, length }` serves the node's descriptor: its
metadata, firmware `version` and Hyphos `runtime` versions, lanes and declared peripherals, then every operation with its
metadata, rules and postcard request and response schemas, then every event
with its schema. The node serializes it on demand and answers one window
(`DescriptorChunk`: fingerprint, total length, offset, bytes) of at most 192
bytes over USB and 63 over the mesh, so the worst-case answer fits one radio
packet; `length: 0` asks for the link's full window. The fingerprint is the
FNV-1a hash of the whole encoding, so hosts fetch a descriptor once per
firmware build and only on demand.

## Nodes and Names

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
identifier followed by a body, never as an enum position.

## USB

USB has one framing reader and writer and correlates concurrent requests by
request ID. Callers do not hold a connection-wide lock while awaiting responses;
completed requests can return out of order. A corrupt frame costs one frame,
not the connection.

A request's deadline includes queueing, writing and waiting for the response. A stalled or partly written frame ends the connection and
releases the port; reconnect before the next command. GPIO writes and pulses are never sent again after an uncertain answer.

A serial port that does not enumerate as a Hyphos device is opened by sending `node.describe` to `NodeId::BROADCAST`, which the attached node
answers itself. The host then uses the ID it reports. USB product strings start with `Hyphos Node`, which discovery matches.

## Radio Exchanges

LoRa exchanges use a random boot-session ID, a 32-bit request ID, three bounded
interactive attempts, a fixed low-latency retry interval, and receiver-side
response replay. Retries reuse the same session/request pair. Background
discovery and maintenance use one short attempt rather than a foreground retry
budget. Every operation call answers with its invocation snapshot; status reads
the invocation's state, including cleanup errors.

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

## Discovery

Every leaf, including enrolled leaves, replies to broadcast discovery after a
0-500 ms deterministic jitter that changes with the sweep request ID. The Gateway
collects for 650 ms; search sweeps are two seconds apart, settling to sixty seconds
after the thirty-second enrollment window. A due sweep waits until the host has
sent nothing for two seconds, at most thirty seconds, so its collection window
does not hold up a host that is still calling. A host call that arrives during the
window goes out once the known nodes have answered the sweep: a node hears nothing
before its own answer, and a second receive window could miss the others. A sweep that waited the whole thirty seconds keeps the radio to itself,
so new nodes still enroll while a host calls without pause. This is contention avoidance, not
allocated TDMA slots or carrier sensing. Overlapping transmissions can still lose
replies.

## Gateway Limits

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

Transport establishes request origin; caller metadata does not establish it.
Gateway brokerage arriving over radio is rejected before replay and dispatch.
Ordinary node reads remain open over radio; writes need the node's
[lease](../guides/hosts/leases.md). A radio source ID is a transport identity, not a
cryptographically authenticated principal.

## Maintenance Contract

Maintenance contract v1 keeps bootloader entry independent of the wire
protocol and of the request dispatcher, so any host can flash any board that
carries it. It is versioned separately from `PROTOCOL_VERSION`, and every image
must keep it unchanged:

- **Identity.** USB vendor `0xC0DE`, product `0x484E`, the `Hyphos Node`
  product prefix, and the six-digit node ID as the serial number.
- **1200 baud touch.** Setting the CDC line coding to 1200 baud enters the USB
  bootloader about 100 ms later. Opening and closing the port at 1200 baud is
  enough; the USB device stack handles it before any frame is decoded.
- **Double-tap reset.** Pressing RESET twice within 500 ms enters the USB
  bootloader. A marker in RAM that boot leaves uninitialized carries across
  the first press.

The constants live in `hyphos_protocol::usb`. Boards running firmware
from before the contract need one last flash through the protocol restart or
the BOOTSEL button; every later flash needs neither.
