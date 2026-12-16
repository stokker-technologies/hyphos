/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Transportable diagnostic journal entries.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use serde::{Deserialize, Serialize};

// Local Imports
use crate::{
    node::{EventId, InvocationId, NodeId, RequestId},
    peripheral::PeripheralState,
};

/* === Constants === */

pub const JOURNAL_PAGE_SIZE: usize = 2;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RequestDiagnostics {
    pub received: u32,

    pub succeeded: u32,

    pub failed: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct JournalSummary {
    pub retained: u8,

    pub oldest_sequence: u32,

    pub latest_sequence: u32,

    pub overwritten: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeDiagnostics {
    pub node: NodeId,

    pub uptime_ms: u64,

    pub requests: RequestDiagnostics,

    pub journal: JournalSummary,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub sequence: u32,

    pub timestamp_ms: u64,

    pub event: JournalEvent,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct JournalPage {
    pub entries: heapless::Vec<JournalEntry, JOURNAL_PAGE_SIZE>,

    pub latest_sequence: u32,
}

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum JournalEvent {
    /// An event queued for a peer: its identifier and its kind byte (`0x01` invocation, the node's event kind otherwise).
    EventQueued {
        peer: NodeId,
        event: EventId,
        kind: u8,
    },

    EventReturned {
        peer: NodeId,
        request_id: RequestId,
        event: EventId,
        kind: u8,
    },

    RequestRetried {
        peer: NodeId,
        request_id: RequestId,
        retry: u8,
    },

    MeshRoundTrip {
        peer: NodeId,
        request_id: RequestId,
        duration_ms: u32,
    },

    MeshRequestReceived {
        peer: NodeId,
        request_id: RequestId,
    },

    MeshResponseSent {
        peer: NodeId,
        request_id: RequestId,
    },

    MeshTransmit {
        peer: NodeId,
        request_id: RequestId,
        turnaround_ms: u32,
        preparation_ms: u32,
        transmit_ms: u32,
    },

    NodeEvicted {
        node: NodeId,
    },

    /// A peripheral finished initializing; `index` is its boot-order position, as `node.peripheral` reads it.
    PeripheralState {
        index: u8,
        state: PeripheralState,
    },

    InvocationCacheSaturated {
        node: NodeId,
        invocation: InvocationId,
    },

    I2cBaudApplied {
        frequency_hz: u32,
        hcnt: u16,
        lcnt: u16,
        spklen: u8,
    },
}

/* === Traits === */

/* === Implementations === */

impl JournalEvent {
    #[must_use]
    pub const fn involves(self, node: NodeId) -> bool {
        match self {
            Self::EventQueued { peer, .. }
            | Self::EventReturned { peer, .. }
            | Self::RequestRetried { peer, .. }
            | Self::MeshRoundTrip { peer, .. }
            | Self::MeshRequestReceived { peer, .. }
            | Self::MeshResponseSent { peer, .. }
            | Self::MeshTransmit { peer, .. } => peer.0 == node.0,
            Self::NodeEvicted { node: evicted } | Self::InvocationCacheSaturated { node: evicted, .. } => evicted.0 == node.0,
            Self::PeripheralState { .. } | Self::I2cBaudApplied { .. } => false,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::EventQueued { .. } => "hyphos.event.queued",
            Self::EventReturned { .. } => "hyphos.event.returned",
            Self::RequestRetried { .. } => "hyphos.request.retried",
            Self::MeshRoundTrip { .. } => "hyphos.mesh.round-trip",
            Self::MeshRequestReceived { .. } => "hyphos.mesh.request-received",
            Self::MeshResponseSent { .. } => "hyphos.mesh.response-sent",
            Self::MeshTransmit { .. } => "hyphos.mesh.transmit",
            Self::NodeEvicted { .. } => "hyphos.node.evicted",
            Self::PeripheralState { .. } => "hyphos.peripheral.state",
            Self::InvocationCacheSaturated { .. } => "hyphos.invocation-cache.saturated",
            Self::I2cBaudApplied { .. } => "hyphos.i2c.baud-applied",
        }
    }

    #[must_use]
    pub const fn peer(&self) -> Option<NodeId> {
        match self {
            Self::EventQueued { peer, .. }
            | Self::EventReturned { peer, .. }
            | Self::RequestRetried { peer, .. }
            | Self::MeshRoundTrip { peer, .. }
            | Self::MeshRequestReceived { peer, .. }
            | Self::MeshResponseSent { peer, .. }
            | Self::MeshTransmit { peer, .. } => Some(*peer),
            Self::NodeEvicted { node } | Self::InvocationCacheSaturated { node, .. } => Some(*node),
            Self::PeripheralState { .. } | Self::I2cBaudApplied { .. } => None,
        }
    }

    #[must_use]
    pub const fn request_id(&self) -> Option<RequestId> {
        match self {
            Self::EventReturned { request_id, .. }
            | Self::RequestRetried { request_id, .. }
            | Self::MeshRoundTrip { request_id, .. }
            | Self::MeshRequestReceived { request_id, .. }
            | Self::MeshResponseSent { request_id, .. }
            | Self::MeshTransmit { request_id, .. } => Some(*request_id),
            Self::EventQueued { .. }
            | Self::NodeEvicted { .. }
            | Self::PeripheralState { .. }
            | Self::InvocationCacheSaturated { .. }
            | Self::I2cBaudApplied { .. } => None,
        }
    }

    #[must_use]
    pub const fn invocation(&self) -> Option<InvocationId> {
        match self {
            Self::InvocationCacheSaturated { invocation, .. } => Some(*invocation),
            _ => None,
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accessors_agree_involves() {
        let event = JournalEvent::RequestRetried {
            peer: NodeId(42),
            request_id: RequestId(9),
            retry: 1,
        };
        assert_eq!(event.name(), "hyphos.request.retried");
        assert_eq!(event.peer(), Some(NodeId(42)));
        assert_eq!(event.request_id(), Some(RequestId(9)));
        assert_eq!(event.invocation(), None);
        assert!(event.involves(NodeId(42)));

        let event = JournalEvent::InvocationCacheSaturated {
            node: NodeId(3),
            invocation: InvocationId(7),
        };
        assert_eq!(event.name(), "hyphos.invocation-cache.saturated");
        assert_eq!(event.peer(), Some(NodeId(3)));
        assert_eq!(event.request_id(), None);
        assert_eq!(event.invocation(), Some(InvocationId(7)));

        let event = JournalEvent::PeripheralState { index: 0, state: PeripheralState::Ready };
        assert_eq!(event.name(), "hyphos.peripheral.state");
        assert_eq!(event.peer(), None);

        let event = JournalEvent::I2cBaudApplied {
            frequency_hz: 400_000,
            hcnt: 126,
            lcnt: 187,
            spklen: 11,
        };
        assert_eq!(event.name(), "hyphos.i2c.baud-applied");
        assert_eq!(event.peer(), None);
        assert_eq!(event.request_id(), None);
        assert_eq!(event.invocation(), None);
        assert!(!event.involves(NodeId(42)));
    }
}
