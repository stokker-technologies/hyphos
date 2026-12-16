/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Shared identity, status, GPIO payloads, and invocation lifecycle requests.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt;

// Third Party Imports
use postcard_schema::Schema;
use serde::{Deserialize, Serialize};

// Local Imports
use crate::{
    contract::CatalogPage,
    descriptor::DescriptorChunk,
    diagnostics::{JournalPage, NodeDiagnostics},
    nodes::NodeIdentifier,
    peripheral::{MAX_PERIPHERALS, PeripheralReport, PeripheralStatus},
};

/* === Constants === */

/// The most lanes one node declares; a [`LaneSet`] holds one bit per lane.
pub const MAX_LANES: usize = 8;
pub const MAX_NODE_LABEL: usize = 24;
pub const AUX_GPIO_COUNT: usize = 4;
const AUX_GPIO_MAX_ID: u8 = 4;
pub const MAX_AUX_GPIO_PULSE_MS: u32 = 60_000;

/// The Hyphos node runtime's own version, reported beside each node's firmware version.
pub const RUNTIME_VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));

/* === Macros === */

wrap_requests!(
    Node: Describe,
    Status,
    Identify,
    ReadDiagnostics,
    ReadJournal,
    InvocationStatus,
    CancelInvocation,
    Restart,
    Poll,
    Catalog,
    ReadLease,
    AcquireLease,
    ReleaseLease,
    ReadPeripheral,
    ReadDescriptor,
);

/* === Type Aliases === */

pub type NodeLabel = heapless::String<MAX_NODE_LABEL>;

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[repr(transparent)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[repr(transparent)]
pub struct SessionId(pub u16);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize, Schema)]
#[repr(transparent)]
pub struct LaneId(pub u8);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize, Schema)]
#[repr(transparent)]
pub struct AuxGpioId(pub u8);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[repr(transparent)]
pub struct RequestId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize, Schema)]
#[repr(transparent)]
pub struct InvocationId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[repr(transparent)]
pub struct EventId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FirmwareVersion {
    pub major: u8,

    pub minor: u8,

    pub patch: u8,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeInfo {
    /// The node's dotted metadata identifier, such as `hyphos.rotator`; capabilities come from its catalog.
    pub identifier: NodeIdentifier,

    pub id: NodeId,

    /// The node firmware's own version, its `Node::VERSION`; the node's descriptor adds the Hyphos runtime version.
    pub firmware: FirmwareVersion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeSummary {
    pub info: NodeInfo,

    pub silent_for_s: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeDescription {
    pub info: NodeInfo,

    /// The node's human-readable label from its metadata, such as `Gateway`; screens title nearby nodes with it.
    pub label: NodeLabel,

    /// Every declared peripheral in boot order; `node.peripheral` names one.
    pub peripherals: heapless::Vec<PeripheralStatus, MAX_PERIPHERALS>,

    /// The runtime operations this node serves; `node.catalog` lists the node's own operations and events.
    pub operations: crate::operation::OperationSet,
}

/// The lanes an invocation holds, as a bit set over lane identifiers.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize, Schema)]
#[repr(transparent)]
pub struct LaneSet(pub u8);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NodeStatus {
    pub info: NodeInfo,

    pub auxiliary_gpio: [AuxGpioMode; AUX_GPIO_COUNT],

    pub auxiliary_gpio_access: [AuxGpioAccess; AUX_GPIO_COUNT],
}

/// One invocation as the node runtime tracks it; an operation call answers with its first snapshot.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InvocationSnapshot {
    pub id: InvocationId,

    /// The node operation's identifier (`0x40` onward).
    pub operation: u8,

    pub lanes: LaneSet,

    pub state: InvocationState,

    pub error: Option<crate::error::Error>,

    pub cleanup_error: Option<crate::error::Error>,

    /// The operation's encoded response, present once the invocation completed.
    pub response: Option<crate::contract::Payload>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CancelInvocation {
    pub invocation: InvocationId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Describe;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Status;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Identify;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReadDiagnostics;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReadJournal {
    pub after_sequence: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InvocationStatus {
    pub invocation: InvocationId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Restart {
    pub bootloader: Option<Bootloader>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Poll;

/// Reads one peripheral's identifier and state by its boot-order index.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReadPeripheral {
    pub index: u8,
}

/// Reads up to `length` bytes of the node's descriptor encoding from `offset`; `0` asks for as many as one answer
/// carries over the caller's link.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReadDescriptor {
    pub offset: u32,

    pub length: u8,
}

/// Reads who holds the node's lease.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReadLease;

/// Takes the node's lease, or renews it for its holder, for `duration_ms` (default 60 s) of silence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct AcquireLease {
    pub duration_ms: Option<u32>,
}

/// Ends the caller's lease, cancelling its running work; releasing a free node succeeds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReleaseLease;

/// The node's lease: its holder, how long it lasts without a command, and how much of that is left.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct LeaseStatus {
    pub holder: Option<LeaseHolder>,
    pub duration_ms: u32,
    /// Time left before expiry; the full duration while work started under the lease runs.
    pub remaining_ms: u32,
}

/// Reads one page of the node's catalog, starting at entry `start`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    pub start: u8,
}

/* === Enums === */

/// Who holds a node's lease: a USB host, or a gateway in one boot session.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum LeaseHolder {
    Usb,

    Gateway { node: NodeId, session: SessionId },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub enum AuxGpioMode {
    HighImpedance,

    DriveHigh,

    DriveLow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum AuxGpioAccess {
    NotAllocated,

    Reserved,

    InputOnly,

    PushPull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum AuxGpioError {
    InvalidId,

    NotAllocated,

    Reserved,

    ModeNotAllowed,

    InvalidDuration,

    Busy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum InvocationState {
    Active,

    Completed,

    Stopped,

    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Bootloader {
    Usb,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Describe(Describe),

    Status(Status),

    Identify(Identify),

    ReadDiagnostics(ReadDiagnostics),

    ReadJournal(ReadJournal),

    InvocationStatus(InvocationStatus),

    CancelInvocation(CancelInvocation),

    Restart(Restart),

    Poll(Poll),

    Catalog(Catalog),

    ReadLease(ReadLease),

    AcquireLease(AcquireLease),

    ReleaseLease(ReleaseLease),

    ReadPeripheral(ReadPeripheral),

    ReadDescriptor(ReadDescriptor),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Description(NodeDescription),

    Status(NodeStatus),

    Identified,

    Diagnostics(NodeDiagnostics),

    Journal(JournalPage),

    InvocationStatus(InvocationSnapshot),

    /// The invocation as cancellation left it: terminal, or still `Active` while its cleanup runs.
    InvocationCancelled(InvocationSnapshot),

    RestartScheduled {
        bootloader: Option<Bootloader>,
    },

    Polled,

    Catalog(CatalogPage),

    Lease(LeaseStatus),

    LeaseReleased,

    Peripheral(PeripheralReport),

    Descriptor(DescriptorChunk),
}

/* === Traits === */

/* === Implementations === */

impl NodeInfo {
    #[must_use]
    pub fn identifier(&self) -> &str {
        &self.identifier
    }
}

impl core::fmt::Display for LeaseHolder {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Usb => formatter.write_str("a USB host"),
            Self::Gateway { node, session } => write!(formatter, "gateway {:06} (session {})", node.0, session.0),
        }
    }
}

impl LaneSet {
    pub const EMPTY: Self = Self(0);

    #[must_use]
    pub const fn one(lane: LaneId) -> Self {
        assert!((lane.0 as usize) < MAX_LANES, "lane identifiers are below MAX_LANES");
        Self(1 << lane.0)
    }

    #[must_use]
    pub const fn all(count: usize) -> Self {
        assert!(count <= MAX_LANES, "a node declares at most MAX_LANES lanes");
        #[expect(clippy::cast_possible_truncation, reason = "count is at most MAX_LANES, so the mask fits a byte")]
        let mask = ((1_u16 << count) - 1) as u8;
        Self(mask)
    }

    #[must_use]
    pub const fn with(self, lane: LaneId) -> Self {
        Self(self.0 | Self::one(lane).0)
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, lane: LaneId) -> bool {
        (lane.0 as usize) < MAX_LANES && self.0 & (1 << lane.0) != 0
    }

    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = LaneId> {
        (0..u8::try_from(MAX_LANES).unwrap_or(u8::MAX)).map(LaneId).filter(move |lane| self.contains(*lane))
    }
}

impl InvocationSnapshot {
    /// A running or queued invocation.
    #[must_use]
    pub const fn active(id: InvocationId, operation: u8, lanes: LaneSet) -> Self {
        Self {
            id,
            operation,
            lanes,
            state: InvocationState::Active,
            error: None,
            cleanup_error: None,
            response: None,
        }
    }

    /// A completed invocation of a call that held no lanes.
    ///
    /// # Errors
    ///
    /// [`crate::error::Error::Unavailable`] when the response does not fit one payload.
    pub fn completed<T: Serialize + ?Sized>(id: InvocationId, operation: u8, response: &T) -> Result<Self, crate::error::Error> {
        Ok(Self {
            state: InvocationState::Completed,
            response: Some(crate::contract::encode_payload(response)?),
            ..Self::active(id, operation, LaneSet::EMPTY)
        })
    }

    /// Whether the invocation reached a terminal state.
    #[must_use]
    pub const fn is_settled(&self) -> bool {
        !matches!(self.state, InvocationState::Active)
    }
}

impl FirmwareVersion {
    #[must_use]
    pub const fn new(major: u8, minor: u8, patch: u8) -> Self {
        Self { major, minor, patch }
    }

    /// Parses `major.minor.patch`, ignoring any pre-release or build suffix, so a node can declare
    /// `FirmwareVersion::parse(env!("CARGO_PKG_VERSION"))`; a malformed version fails the build where it is a constant.
    #[must_use]
    pub const fn parse(version: &str) -> Self {
        let bytes = version.as_bytes();
        let mut parts = [0u16; 3];
        let mut part = 0;
        let mut digits = 0;
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            if byte == b'-' || byte == b'+' {
                break;
            }
            if byte == b'.' {
                assert!(digits > 0 && part < 2, "a firmware version is major.minor.patch");
                part += 1;
                digits = 0;
            } else {
                assert!(byte.is_ascii_digit(), "a firmware version is major.minor.patch");
                parts[part] = parts[part] * 10 + (byte - b'0') as u16;
                assert!(parts[part] <= 255, "firmware version components fit in one byte");
                digits += 1;
            }
            index += 1;
        }
        assert!(digits > 0 && part == 2, "a firmware version is major.minor.patch");
        #[allow(clippy::cast_possible_truncation)]
        Self::new(parts[0] as u8, parts[1] as u8, parts[2] as u8)
    }
}

impl fmt::Display for FirmwareVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl NodeId {
    pub const BROADCAST: Self = Self(0);
    pub const MIN_DEVICE: u32 = 100_000;
    pub const MAX_DEVICE: u32 = 999_999;

    #[must_use]
    pub const fn is_device(self) -> bool {
        self.0 >= Self::MIN_DEVICE && self.0 <= Self::MAX_DEVICE
    }
}

impl SessionId {
    pub const UNKNOWN: Self = Self(0);
}

impl AuxGpioId {
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.0 >= 1 && self.0 <= AUX_GPIO_MAX_ID
    }
}

impl InvocationState {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Active)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_version_display() {
        use core::fmt::Write;

        let mut text = heapless::String::<8>::new();
        write!(text, "{}", FirmwareVersion { major: 1, minor: 4, patch: 2 }).unwrap();
        assert_eq!(text, "1.4.2");
    }

    #[test]
    fn only_active_terminal() {
        assert!(!InvocationState::Active.is_terminal());
        assert!(InvocationState::Completed.is_terminal());
        assert!(InvocationState::Stopped.is_terminal());
        assert!(InvocationState::Failed.is_terminal());
    }
}
