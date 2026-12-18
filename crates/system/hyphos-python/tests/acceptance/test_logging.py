# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Host warnings reach Python `logging` (`crates/system/hyphos-python/src/logging.rs`) without stalling the host."""

# === Imports === #

# Standard Library Imports
import logging
import sys
from asyncio import run
from pathlib import Path
from subprocess import run as run_process
from threading import Event

# Third Party Imports
import pytest

# Local Imports
from hyphos import HyphosError, NodeHandle

# Type Checking Imports

# === Public Exports === #

# === Constants === #

# === Types === #

# === Classes === #


class StuckHandler(logging.Handler):
    """Keeps the first record's delivery waiting until the test releases it."""

    def __init__(self) -> None:
        super().__init__()
        self.entered: Event = Event()
        self.freed: Event = Event()
        self.names: list[str] = []
        self.delivered: bool = False

    def emit(self, record: logging.LogRecord) -> None:
        self.names.append(record.name)
        self.entered.set()
        _ = self.freed.wait(10)
        self.delivered = True


# === Public Functions === #


def test_handlers_never_stall(refused_port: str) -> None:
    """A connection finishes while a handler is still stuck on the record that the connection logged."""
    handler = StuckHandler()
    logger = logging.getLogger("hyphos")
    logger.addHandler(handler)
    logger.setLevel(logging.DEBUG)
    try:
        with pytest.raises(HyphosError):
            _ = run(NodeHandle.connect(port=refused_port))
        assert handler.entered.wait(30)
        assert not handler.delivered
        assert handler.names == ["hyphos.transport.connection"]
    finally:
        handler.freed.set()
        logger.removeHandler(handler)
        logger.setLevel(logging.NOTSET)


def test_exit_delivers_records(refused_port: str) -> None:
    """A script that ends right after a call still prints what the call logged."""
    script = """
import asyncio, logging, sys, hyphos
logging.basicConfig(level=logging.DEBUG)
try:
    asyncio.run(hyphos.NodeHandle.connect(port=sys.argv[1]))
except hyphos.HyphosError:
    pass
"""
    result = run_process([sys.executable, "-c", script, refused_port], capture_output=True, text=True, timeout=60, check=True)
    assert "DEBUG:hyphos.transport.connection:retrying exclusive USB open" in result.stderr


# === Private Functions === #


@pytest.fixture
def refused_port(tmp_path: Path) -> str:
    """A path the system refuses to open, which the host retries and logs."""
    if sys.platform == "win32":
        return str(tmp_path)
    port = tmp_path / "port"
    port.touch(mode=0)
    try:
        port.open().close()
    except PermissionError:
        return str(port)
    pytest.skip("this user may open any file")


# === Entry Point === #
