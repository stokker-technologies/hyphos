# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***

# === Imports === #

# Standard Library Imports
from types import ModuleType
from typing import ClassVar, final

# Third Party Imports
# Local Imports
from hyphos.gateway import NODE_PAGE_SIZE as NODE_PAGE_SIZE
from hyphos.gateway import GatewayNode as GatewayNode
from hyphos.gateway import NodePage as NodePage
from hyphos.gateway import NodeSummary as NodeSummary
from hyphos.journal import RECORD_VERSION as RECORD_VERSION
from hyphos.journal import SCHEMA_VERSION as SCHEMA_VERSION
from hyphos.journal import Cursor as Cursor
from hyphos.journal import Header as Header
from hyphos.journal import Metadata as Metadata
from hyphos.journal import Record as Record
from hyphos.journal import event_name as event_name
from hyphos.journal import now_us as now_us
from hyphos.node import AUX_GPIO_COUNT as AUX_GPIO_COUNT
from hyphos.node import JOURNAL_PAGE_SIZE as JOURNAL_PAGE_SIZE
from hyphos.node import MAX_LANES as MAX_LANES
from hyphos.node import MAX_PERIPHERALS as MAX_PERIPHERALS
from hyphos.node import AuxGpioAccess as AuxGpioAccess
from hyphos.node import AuxGpioError as AuxGpioError
from hyphos.node import AuxGpioId as AuxGpioId
from hyphos.node import AuxGpioMode as AuxGpioMode
from hyphos.node import Bootloader as Bootloader
from hyphos.node import DeviceSelector as DeviceSelector
from hyphos.node import FirmwareVersion as FirmwareVersion
from hyphos.node import Invocation as Invocation
from hyphos.node import InvocationId as InvocationId
from hyphos.node import InvocationSnapshot as InvocationSnapshot
from hyphos.node import InvocationState as InvocationState
from hyphos.node import JournalEntry as JournalEntry
from hyphos.node import JournalEvent as JournalEvent
from hyphos.node import JournalPage as JournalPage
from hyphos.node import JournalSummary as JournalSummary
from hyphos.node import LaneId as LaneId
from hyphos.node import Lease as Lease
from hyphos.node import LeaseStatus as LeaseStatus
from hyphos.node import NodeDescription as NodeDescription
from hyphos.node import NodeDiagnostics as NodeDiagnostics
from hyphos.node import NodeHandle as NodeHandle
from hyphos.node import NodeId as NodeId
from hyphos.node import NodeInfo as NodeInfo
from hyphos.node import NodeStatus as NodeStatus
from hyphos.node import PeripheralReport as PeripheralReport
from hyphos.node import PeripheralState as PeripheralState
from hyphos.node import PeripheralStatus as PeripheralStatus
from hyphos.node import RequestDiagnostics as RequestDiagnostics

# Type Checking Imports

# === Public Exports === #

__all__ = [
    "AUX_GPIO_COUNT",
    "JOURNAL_PAGE_SIZE",
    "MAX_LANES",
    "MAX_PERIPHERALS",
    "NODE_PAGE_SIZE",
    "RECORD_VERSION",
    "SCHEMA_VERSION",
    "AmbiguousDeviceError",
    "AuxGpioAccess",
    "AuxGpioError",
    "AuxGpioId",
    "AuxGpioMode",
    "AuxGpioRejectedError",
    "Bootloader",
    "BusyError",
    "ConflictError",
    "Cursor",
    "DeviceNotFoundError",
    "DeviceSelector",
    "DiscoveredNode",
    "DuplicateRequestError",
    "FirmwareVersion",
    "GatewayNode",
    "Header",
    "HyphosError",
    "InvalidArgumentError",
    "InvalidInputError",
    "Invocation",
    "InvocationFailedError",
    "InvocationId",
    "InvocationSnapshot",
    "InvocationState",
    "InvocationStoppedError",
    "JournalEntry",
    "JournalEvent",
    "JournalPage",
    "JournalSummary",
    "LaneId",
    "Lease",
    "LeaseStatus",
    "LeasedError",
    "Metadata",
    "NodeDescription",
    "NodeDiagnostics",
    "NodeHandle",
    "NodeId",
    "NodeInfo",
    "NodeKind",
    "NodePage",
    "NodeStatus",
    "NodeSummary",
    "NodeUnreachableError",
    "NotFoundError",
    "OperationError",
    "PeripheralReport",
    "PeripheralState",
    "PeripheralStatus",
    "ProtocolMismatchError",
    "Record",
    "RequestDiagnostics",
    "TimeoutError",
    "TransportError",
    "UnauthorizedError",
    "UnavailableError",
    "UnexpectedResponseError",
    "UnsupportedError",
    "UsbDevice",
    "_PendingProbe",
    "discover",
    "event_name",
    "gateway",
    "journal",
    "node",
    "now_us",
    "usb_devices",
]

# === Constants === #

gateway: ModuleType

journal: ModuleType

node: ModuleType

# === Types === #

# === Classes === #

@final
class NodeKind:
    GATEWAY: ClassVar[str]

@final
class DiscoveredNode:
    @property
    def info(self) -> NodeInfo: ...
    @property
    def kind(self) -> str: ...
    @property
    def port(self) -> str: ...
    async def connect(self) -> GatewayNode | NodeHandle: ...

class HyphosError(Exception): ...
class DeviceNotFoundError(HyphosError): ...
class AmbiguousDeviceError(HyphosError): ...
class TransportError(HyphosError): ...
class TimeoutError(HyphosError): ...
class ProtocolMismatchError(HyphosError): ...
class UnexpectedResponseError(HyphosError): ...
class InvalidArgumentError(HyphosError): ...
class InvocationStoppedError(HyphosError): ...
class InvocationFailedError(HyphosError): ...
class NodeUnreachableError(HyphosError): ...

class AuxGpioRejectedError(HyphosError):
    gpio: AuxGpioId
    reason: AuxGpioError

class InvalidInputError(HyphosError): ...
class UnsupportedError(HyphosError): ...
class UnauthorizedError(HyphosError): ...
class NotFoundError(HyphosError): ...
class BusyError(HyphosError): ...
class ConflictError(HyphosError): ...
class LeasedError(HyphosError): ...
class UnavailableError(HyphosError): ...
class DuplicateRequestError(HyphosError): ...
class OperationError(HyphosError): ...

@final
class UsbDevice:
    @property
    def id(self) -> NodeId: ...
    @property
    def label(self) -> str: ...
    @property
    def port(self) -> str: ...
    def __repr__(self) -> str: ...
    def __eq__(self, other: object, /) -> bool: ...

# Test-only: exercises the `awaitable()` cancellation bridge without
# hardware. Not part of the public contract; never re-exported by `hyphos`.
@final
class _PendingProbe:
    def __new__(cls) -> _PendingProbe: ...
    async def wait(self) -> None: ...
    @property
    def dropped(self) -> bool: ...

# === Public Functions === #

async def discover(identifier: str | None = None) -> list[DiscoveredNode]: ...
def usb_devices() -> list[UsbDevice]: ...

# === Private Functions === #

# === Entry Point === #
