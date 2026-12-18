# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Adapts native calls to Python coroutines."""

# === Imports === #

# Standard Library Imports
from collections.abc import Awaitable, Callable
from typing import Any

# Third Party Imports

# Local Imports

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #


async def run(begin: Callable[[], Awaitable[Any]]) -> Any:
    """Starts a native call once awaited and returns its result."""
    return await begin()


# === Private Functions === #

# === Entry Point === #
