# ***
#
# Hyphos
#
# SPDX-License-Identifier: Apache-2.0
#
# ***


"""Universal node handle, connection doors, and node wire value types."""

# === Imports === #

# Standard Library Imports
# Third Party Imports
# Local Imports
from hyphos._native import AUX_GPIO_COUNT as AUX_GPIO_COUNT
from hyphos._native import JOURNAL_PAGE_SIZE as JOURNAL_PAGE_SIZE
from hyphos._native import MAX_LANES as MAX_LANES
from hyphos._native import MAX_PERIPHERALS as MAX_PERIPHERALS
from hyphos._native import AuxGpioAccess as AuxGpioAccess
from hyphos._native import AuxGpioError as AuxGpioError
from hyphos._native import AuxGpioId as AuxGpioId
from hyphos._native import AuxGpioMode as AuxGpioMode
from hyphos._native import Bootloader as Bootloader
from hyphos._native import DeviceSelector as DeviceSelector
from hyphos._native import FirmwareVersion as FirmwareVersion
from hyphos._native import Invocation as Invocation
from hyphos._native import InvocationId as InvocationId
from hyphos._native import InvocationSnapshot as InvocationSnapshot
from hyphos._native import InvocationState as InvocationState
from hyphos._native import JournalEntry as JournalEntry
from hyphos._native import JournalEvent as JournalEvent
from hyphos._native import JournalPage as JournalPage
from hyphos._native import JournalSummary as JournalSummary
from hyphos._native import LaneId as LaneId
from hyphos._native import Lease as Lease
from hyphos._native import LeaseStatus as LeaseStatus
from hyphos._native import NodeDescription as NodeDescription
from hyphos._native import NodeDiagnostics as NodeDiagnostics
from hyphos._native import NodeHandle as NodeHandle
from hyphos._native import NodeId as NodeId
from hyphos._native import NodeInfo as NodeInfo
from hyphos._native import NodeStatus as NodeStatus
from hyphos._native import PeripheralReport as PeripheralReport
from hyphos._native import PeripheralState as PeripheralState
from hyphos._native import PeripheralStatus as PeripheralStatus
from hyphos._native import RequestDiagnostics as RequestDiagnostics

# Type Checking Imports

# === Public Exports === #

__all__ = [
    "AUX_GPIO_COUNT",
    "JOURNAL_PAGE_SIZE",
    "MAX_LANES",
    "MAX_PERIPHERALS",
    "AuxGpioAccess",
    "AuxGpioError",
    "AuxGpioId",
    "AuxGpioMode",
    "Bootloader",
    "DeviceSelector",
    "FirmwareVersion",
    "Invocation",
    "InvocationId",
    "InvocationSnapshot",
    "InvocationState",
    "JournalEntry",
    "JournalEvent",
    "JournalPage",
    "JournalSummary",
    "LaneId",
    "Lease",
    "LeaseStatus",
    "NodeDescription",
    "NodeDiagnostics",
    "NodeHandle",
    "NodeId",
    "NodeInfo",
    "NodeStatus",
    "PeripheralReport",
    "PeripheralState",
    "PeripheralStatus",
    "RequestDiagnostics",
]

# === Constants === #

# === Types === #

# === Classes === #

# === Public Functions === #

# === Private Functions === #

# === Entry Point === #
