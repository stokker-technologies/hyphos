/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Convenient imports for Hyphos host applications and firmware.

/* === Modules === */

/* === Re-Exports === */

pub use crate::{
    AuxGpioAccess, AuxGpioError, AuxGpioId, AuxGpioMode, Bootloader, CancelInvocation, Describe, Error, Event, Fingerprint,
    FirmwareVersion, Identify, InvocationId, InvocationSnapshot, InvocationState, InvocationStatus, JournalEntry, JournalEvent,
    JournalPage, JournalSummary, Key, Lane, LaneId, LaneSet, LeaseHolder, LeaseStatus, Metadata, NodeDescription, NodeDiagnostics, NodeId,
    NodeIdentifier, NodeInfo, NodeLabel, NodeResponse, NodeStatus, NodeSummary, Operation, OperationDefinition, PeripheralReport,
    PeripheralState, PeripheralStatus, Poll, ReadDiagnostics, ReadJournal, Request, RequestDiagnostics, RequestError, RequestId, Response,
    Restart, Result, SessionId, Status, gpio, kinds,
};

#[cfg(feature = "host")]
pub use crate::{
    Call, CallError, Candidate, ConnectedNode, DeviceSelector, DiscoveredNode, GatewayNode, Invocation, NodeHandle, NodePage, NodeTarget,
    UsbDevice, discover, discover_identifier, usb_devices,
};

#[cfg(feature = "firmware")]
pub use crate::{BootReport, Context, Diagnostics, Firmware, Handle, Node, Operations, Origin, StatusRow, StatusRows, StatusValue};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_identity() {
        let id: crate::NodeId = NodeId(42);
        assert_eq!(id, NodeId(42));
    }

    #[cfg(feature = "host")]
    #[test]
    fn host_identity() {
        let _: Option<GatewayNode> = None::<crate::GatewayNode>;
        let _: Option<DeviceSelector> = None::<crate::DeviceSelector>;
    }

    #[cfg(feature = "firmware")]
    #[test]
    fn firmware_identity() {
        let _: Option<Origin> = None::<crate::Origin>;
        let _: Option<LaneSet> = None::<crate::LaneSet>;
    }
}
