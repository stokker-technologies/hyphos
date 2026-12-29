# Feather Example

The in-repo consumer of Hyphos: everything a downstream project owns,
built against the library crates only. CI builds it, and release packaging
takes its UF2 images from here.

| Path | Contents |
| --- | --- |
| `board/` | Feather RP2040 RFM95 board, one file per physical board: the Feather (pins, USB, flash, pad plan), its radio, and each FeatherWing with its driver |
| `nodes/<node>/` | One crate per node: the node and its operations in `src/lib.rs` (tested on the host), its RP2040 image in `src/main.rs` |
| `screenshots/` | Draws the nodes' screens and the `hyphos` command into `docs/screenshots` on the host (`mise run screenshots`) |

The nodes are `blink` and `gateway`, the starters `hyphos new` copies into a
new workspace, and `rotator` and `sidecar`.

The packages depend on `hyphos` (feature `firmware`),
`hyphos-core`, and `hyphos-protocol`, and each node's `build.rs` calls
`hyphos_build::configure()`. Each image composes its board and
peripherals, then runs `Firmware::new(runtime, links).run().await`.

Build every node image and flash one:

```sh
mise run dev:cli -- build -p 'hyphos-node-*' -F firmware
mise run dev:cli -- --device <id> flash hyphos-node-sidecar
```

`build` writes `target/hyphos/<binary>.uf2`. The
[documentation](../../docs/index.md) covers wiring, hardware safety, flashing,
node authoring, and field debugging.
