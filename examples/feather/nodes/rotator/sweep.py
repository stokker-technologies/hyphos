# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Configure, home, and sweep both rotator axes, calling the node's operations by name.

Run it with the Hyphos Python package installed (`uv add hyphos`), against a
rotator on USB or behind a gateway:

    python sweep.py                 # the one attached node, or the gateway's one rotator
    python sweep.py --node 566114   # a rotator in the gateway's roster
"""

# === Imports === #

# Standard Library Imports
from argparse import ArgumentParser, Namespace
from asyncio import gather, run, sleep
from typing import Any

# Third Party Imports
from hyphos import GatewayNode, NodeHandle, discover
from hyphos.node import NodeId

# === Constants === #

ROTATOR = "hyphos.rotator"

STEPPER: dict[str, Any] = {
    "mechanics": {"full_steps": 200, "microsteps": "Four", "reversed": False},
    "limits": {"speed": 180, "acceleration": 360},
    "power": {"moving": 50, "holding": 10},
}

# === Public Functions === #


def parse_args() -> Namespace:
    parser = ArgumentParser(description=__doc__)
    _ = parser.add_argument("--node", type=int, help="the rotator's node ID behind a gateway")
    _ = parser.add_argument("--port", help="serial port of the attached node, when several are attached")
    _ = parser.add_argument("--angle", type=float, default=90.0, help="sweep angle in degrees")
    _ = parser.add_argument("--dwell", type=float, default=1.0, help="seconds between moves")
    _ = parser.add_argument("--cycles", type=int, default=3, help="how many back-and-forth sweeps")
    return parser.parse_args()


async def resolve(args: Namespace) -> NodeHandle:
    """The attached rotator, or a rotator reached through the attached gateway."""
    entries = [entry for entry in await discover() if args.port is None or entry.port == args.port]
    if len(entries) != 1:
        raise SystemExit("attach exactly one node, or pass --port")
    attached = await entries[0].connect()
    if not isinstance(attached, GatewayNode):
        return attached
    target = NodeId(args.node) if args.node is not None else await attached.scan_one(ROTATOR)
    node = await attached.connect_node(target)
    return node.node if isinstance(node, GatewayNode) else node


def heading(degrees: float) -> int:
    return round(degrees % 360 * 1_000_000)


async def main() -> None:
    args = parse_args()
    node = await resolve(args)
    _ = await node.operation(f"{ROTATOR}.configure", {"steppers": [STEPPER, STEPPER]})
    _ = await gather(*(node.operation(f"{ROTATOR}.set_home", {"lane": lane}) for lane in (0, 1)))
    for _cycle in range(args.cycles):
        for degrees in (args.angle, 0.0):
            # One invocation starts both axes from the same instant and completes once both settle.
            moves = [{"lane": lane, "microdegrees": heading(degrees), "settings": {"speed": None, "acceleration": None}} for lane in (0, 1)]
            _ = await node.operation(f"{ROTATOR}.move_together", {"moves": moves})
            timings = await gather(*(node.operation(f"{ROTATOR}.timing", {"lane": lane}) for lane in (0, 1)))
            for lane, timing in enumerate(timings):
                print(f"lane={lane} heading={degrees:.1f} timing={timing}")
            await sleep(args.dwell)


# === Entry Point === #

if __name__ == "__main__":
    run(main())
