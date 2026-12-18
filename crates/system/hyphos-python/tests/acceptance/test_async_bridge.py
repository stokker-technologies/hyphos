# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Async calls (`crates/system/hyphos-python/src/runtime.rs`) are coroutines that yield to the event loop."""

# === Imports === #

# Standard Library Imports
from asyncio import get_running_loop, run
from inspect import iscoroutine

# Third Party Imports
import pytest

# Local Imports
import hyphos
from hyphos import DeviceNotFoundError, GatewayNode, NodeHandle
from hyphos.node import DeviceSelector, NodeId

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #


def test_loop_keeps_flight() -> None:
    """A `call_soon` scheduled just before a real async binding call must
    run before that call's awaitable resolves, proving the interpreter
    thread was not synchronously blocked for the call's whole duration."""

    async def scenario() -> int:
        loop = get_running_loop()
        ticks = 0

        def tick() -> None:
            nonlocal ticks
            ticks += 1
            _ = loop.call_soon(tick)

        _ = loop.call_soon(tick)
        with pytest.raises(DeviceNotFoundError):
            _ = await NodeHandle.connect(DeviceSelector.id(NodeId(998877)))
        return ticks

    ticks = run(scenario())
    assert ticks > 0, "the loop never ran a scheduled callback while the binding call was pending"


def test_entry_points_coroutines() -> None:
    """Every `async def` in the stubs is a real coroutine: callable before a loop runs and accepted by `asyncio.run`."""
    # Closed unstarted: running it would open every attached board.
    discovery = hyphos.discover()
    assert iscoroutine(discovery)
    discovery.close()
    missing = DeviceSelector.id(NodeId(998877))
    for connect in (NodeHandle.connect, GatewayNode.connect):
        with pytest.raises(DeviceNotFoundError):
            _ = run(connect(missing))


# === Private Functions === #

# === Entry Point === #
