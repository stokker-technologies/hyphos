# Built-In Operations

The operations that come with Hyphos and its ready images. Your own nodes add theirs; `hyphos descriptor` lists what a node serves.

## Every Node

The runtime answers these on every node. The SDKs have a method for each, so you rarely name them.

| Operation | Write | Does |
| --- | --- | --- |
| `node.describe` | no | Identity, label and peripherals |
| `node.status` | no | Identity and pins |
| `node.identify` | no | Pulses the status light |
| `node.diagnostics` | no | Uptime and counters |
| `node.journal` | no | A page of the journal |
| `node.invocation_status` | no | One invocation's snapshot |
| `node.cancel_invocation` | yes | Cancels an invocation |
| `node.restart` | yes | Restarts the board |
| `node.poll` | no | Checks that the node answers |
| `node.catalog` | no | Keys and fingerprints of its operations and events |
| `node.descriptor` | no | Its descriptor, in chunks |
| `node.peripheral` | no | One peripheral's name and state |
| `node.lease` | no | Who holds the lease |
| `node.lease.acquire` | yes | Takes or renews the lease |
| `node.lease.release` | no | Releases the caller's lease |

A write needs the [lease](../guides/hosts/leases.md).

## Gateway

| Operation | Write | Does |
| --- | --- | --- |
| `gateway.nodes` | no | A page of the nodes it knows; over USB only |

## Blink

| Operation | Request | Response |
| --- | --- | --- |
| `hyphos.blink.set` | `{"on": true}` | `{"on": true}` |
| `hyphos.blink.toggle` | `{}` | `{"on": false}` |

Both are writes.

## Sidecar

| Operation | Request | Response |
| --- | --- | --- |
| `hyphos.gpio.configure` | `{"gpio": 1, "mode": "DriveHigh"}` | The same, as applied |
| `hyphos.gpio.pulse` | `{"gpio": 1, "duration_ms": 250}` | `null` |

`mode` is `HighImpedance`, `DriveHigh` or `DriveLow`. A pulse lasts 1 to 60,000 ms. Both are writes.

## Rotator

Lanes `0` and `1` are the two axes. Angles are millionths of a degree, speeds degrees per second and accelerations degrees per second
squared.

| Operation | Request | Does |
| --- | --- | --- |
| `hyphos.rotator.configure` | `{"steppers": [<stepper>, <stepper>]}` | Configures both axes and forgets their positions |
| `hyphos.rotator.set_home` | `{"lane": 0}` | Takes the current position as home |
| `hyphos.rotator.move_to` | `{"lane": 0, "microdegrees": 90000000, "settings": <settings>}` | Turns an axis to a heading |
| `hyphos.rotator.move_relative` | the same | Turns an axis by a delta |
| `hyphos.rotator.move_together` | `{"moves": [<move_to>, <move_to>]}` | Starts both axes at one instant |
| `hyphos.rotator.stop` | `{"lane": 0}` | Cancels an axis's move and stops its motor |
| `hyphos.rotator.timing` | `{"lane": 0}` | How punctually the last move stepped; the only read |

`<settings>` is `{"speed": null, "acceleration": null}`, or lower limits for one move. `<stepper>` holds `mechanics`, `limits` and `power`;
[`sweep.py`](https://github.com/stokker-technologies/hyphos/blob/dev/examples/feather/nodes/rotator/sweep.py) has a complete one, and
drives both axes.

:::caution
The Rotator does not know where its axes are after a restart. Set home before every first move.
:::
