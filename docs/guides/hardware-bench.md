# Hardware Bench

Check a change on real boards. Tests on a computer do not model radio capture, overlapping transmissions, signal strength or board
timing, so changes to the mesh need this before they land. Flashing and radio tests need an explicit decision and a suitable setup.

## Soak After Every Mesh Change

A 10-minute hardware soak (`examples/feather/nodes/rotator/sweep.py --angle 10 --dwell 0.2 --cycles 300`,
continuously reversing both axes) is the mandatory validation for any
change touching mesh or routing behavior before it lands. Code review
and unit tests catch a real class of defects; they have not caught every
mesh timing defect this project has hit on real hardware, including the
broadcast-collision signature below, which was invisible to every test that
does not put two radios on the same bench.

## Multi-Node Bench

Use firmware of one wire version and distinct node IDs. Start with one Gateway and
one leaf, then repeat with two and three leaves, powering leaves together and
adding one while traffic is active. First repeat the application's immediate
`connect` / `remote` / typed-handle conversion, recording elapsed time, destination,
and the exact error; then alternate read-only `describe` calls across all IDs.
Repeat after enrollment settles so startup and steady-state failures are distinct.

Capture these commands before rebooting; select the Gateway explicitly when
several boards are attached over USB:

```sh
mise run dev:cli -- --device <gateway-id> nodes
mise run dev:cli -- --device <gateway-id> diagnostics
mise run dev:cli -- --device <gateway-id> events
mise run dev:cli -- --device <gateway-id> record gateway.jsonl
mise run dev:cli -- --device <gateway-id> --node <leaf-id> describe
```

Stop recording with Ctrl-C. Capture each leaf's `describe`, `diagnostics`, and
`events` directly over USB (`--device <leaf-id>`) as well, so failed radio reads do
not hide leaf evidence. Keep firmware revisions, IDs, boot order, board count,
distances, antennas, and any second Gateway in the report. The 64-entry journals
wrap quickly: collect leaf evidence promptly and record Gateway events throughout.
Use one owner per USB port; stop the application before a CLI opens the same port.

Correlate `MeshTransmit`, `RequestRetried`, and `MeshRoundTrip` at the Gateway with
`MeshRequestReceived` and `MeshResponseSent` at each leaf by peer and request ID.
A Gateway transmit without a leaf receive narrows the fault to delivery/receive;
a leaf response without a Gateway round trip narrows it to the return path.
Local timestamps have different boot origins. Silence alone cannot distinguish
RF loss, collision, dispatcher delay, and a reset.

## Soak Bench

`bench soak` holds the Gateway's USB port for a long run and calls each leaf
through it at a fixed pace, so failures that need hours to appear (stack
growth, wedged links, reboots) show up with timings attached:

```sh
mise run dev:cli -- --device <gateway-id> bench soak --remote <leaf-id> --minutes 120
```

Each tick calls one leaf (`node.status`, alternating with `hyphos.blink.set` on
blink nodes, whose answer must echo the requested LED state), reads the Gateway's
own status over USB, and follows the Gateway journal, which costs no airtime.
Every `--snapshot-s` (60) it reads `diagnostics` from every node and the Gateway
roster. The default one call per second stays well under the 10% duty cycle;
lower `--interval-ms` to load the link harder. Leave out `--remote` to call every
leaf the Gateway reports. Do not write to a leaf over its own USB during the run:
that lease makes routed writes fail as leased for a minute.

Logs land in `.stkr/soak/<start>/` (or `--output`): `calls.jsonl` has one line per
call with its latency and error, `snapshots.jsonl` the diagnostics, rosters, and
reconnects, `gateway-journal.jsonl` the journal in the `record` schema, and
`windows.jsonl` latency percentiles per `--window-minutes` (10). `summary.json`
holds per-operation latency (min, mean, p50, p95, p99, max), Gateway mesh round
trips, retries and transmit timings, and per-node reboots, request and journal
counter deltas, longest outage, and roster silence. The run fails, exiting 3,
when a node rebooted (its uptime went back), a blink write answered the wrong
state, a leaf left the roster or was evicted, the Gateway's USB connection
dropped, or an operation failed more than `--max-failure-percent` (1) of calls.
Ctrl-C stops early and still writes the summary.

Only the bench can establish collision rates, near/far capture, radio
turnaround, real dispatcher latency, and whether the reported field refusal has
the malformed-packet signature. Follow with the ten-minute soak above.

## Past Failures Worth Recognizing

Three real failures, worth recognizing on sight because their fixes are
already in the tree and their symptoms are easy to mistake for something
else:

**Stalled-USB-host wedge.** A host that opens a node's CDC port but never
reads from it used to be able to wedge the node's dispatcher. Fixed: the
link manager's USB writer holds a one-second write
timeout and drops the oldest queued response on stall rather than backing
up, so a non-draining host can wedge its own view of the node but never the
node's dispatcher, mesh service, or motion. See [Runtime Topology](../explanation/architecture.md#runtime-topology): the USB reader and writer are
separate loops of the link manager, so a blocked write never stops reading.

**Windows exclusive-open handle leak on implicit connect.** Probing every
attached port to find the sole Hyphos device used to leave every _losing_
probe's port handle open for the process's entire life on Windows (an
"Access is denied" class failure on a second attempt to open that port).
Fixed host-side: the winning connection is reused rather than reopened, and
every losing probe's connection is deterministically closed.

**Broadcast reply-slot collision.** Root-caused on a bench with a third
board: the jittered delay a node waits before replying to a broadcast
discovery sweep used to be derived only from the node's identity and its
random boot session -- frozen per boot. Two nodes could draw slots close
enough together (within one packet's airtime, tens of milliseconds) to
collide on _every single sweep_ for that boot, so neither node could ever
enroll. The symptom looked like a hard mesh fault: both nodes alive and
answering over USB, invisible on radio, the gateway's broadcasts absorbing
zero replies -- and it was "fixed" by power-cycling either board, which
reads exactly like a flaky hardware issue rather than a deterministic
collision. Fixed: the request ID is mixed into the jitter delay and
re-rolled on every sweep, so a same-slot pairing costs one sweep instead of
colliding on every sweep for a boot's lifetime.
