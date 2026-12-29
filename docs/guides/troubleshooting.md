# Troubleshooting

Find what you see, then try the fix.

## The Board Is Not Found

- **No Hyphos USB device found.** Try another cable: many only charge. A new board has no Hyphos yet; [flash it](flash.md#a-new-board).
- **Permission denied on Linux.** [Give your user access](../getting-started/installation.md#allow-access-to-the-board) and log in again.
- **The port exists but cannot be opened.** Another program holds it. Only one can use a board at a time.
- **Several candidates matched.** [Pick one](hosts/connect.md#pick-one-of-several) with `--device` or `--port`.

## The Protocol Version Does Not Match

The board and your computer run different wire versions. Update the command or package, then [flash the board](flash.md) with the same
release. Flashing works across versions.

## A Node Is Missing From the Gateway's List

Finding a node takes a few seconds, and up to a minute once the gateway has been running for a while.

1. Plug the node in over USB and run `hyphos --device <id> status`. If it answers, the node itself is fine.
2. Run `hyphos --device <id> describe`. If the radio is `absent` or `faulted`, the board has a hardware problem.
3. Check the antennas, and that both boards use the same [band](nodes/radio.md) and Hyphos version.

`hyphos nodes` shows how long ago each node was heard. The list is what the gateway remembers: a node that was switched off stays on it for some
minutes.

## A Call Fails

| Message | Meaning | What to do |
| --- | --- | --- |
| Leased | Another program or gateway is writing | Wait, or see [Leases](hosts/leases.md#who-wins) |
| Unavailable | No answer by radio, or a device on the board is missing or faulted | Run `describe` on the node |
| Unreachable | The gateway has not heard the node for 12 seconds or more | Check its power and range |
| Busy | The node's queue is full | Try again after its work ends |
| Does not serve operation | The name is wrong, or the board runs other firmware | List them with `descriptor` |
| Fingerprint differs | Your Rust types come from another version of the node | Rebuild the program or flash the node |
| Timed out | The outcome is unknown | Read the state before you repeat a write |

## Calls Are Slow

The European band allows 10% of the time on air. A burst of calls uses that up, and the following ones wait. Space them out, or measure
with:

```sh
hyphos --node 100004 bench rtt
```

## Collect Evidence

Do this **before you restart the board**: its journal lives in memory and is lost on a reset.

```sh
hyphos --device 100001 diagnostics
hyphos --device 100001 events
hyphos --device 100001 record gateway.jsonl
```

- `diagnostics` shows uptime and request counters.
- `events` shows the last 64 entries of the journal: radio transmissions, retries, round trips and boot results.
- `record` follows the journal into a file until Ctrl-C.

Add `--node <id>` to read a remote node.

## Report It

[Open an issue](https://github.com/stokker-technologies/hyphos/issues) with the Hyphos version, your operating system, the images, the attached
hardware and what you collected. For several boards, add their distance and the order you powered them in.
