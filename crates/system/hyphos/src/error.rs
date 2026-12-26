/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Stable facade errors shaped by the caller's corrective action.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt;

// Third Party Imports

// Local Imports
use hyphos_protocol::{
    call::CallError,
    contract::Fingerprint,
    error::Error as WireError,
    node::{AuxGpioError, AuxGpioId, InvocationId, LeaseHolder, NodeId},
    wire::PROTOCOL_VERSION,
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

pub type Result<T> = core::result::Result<T, Error>;

/* === Structs === */

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Candidate {
    pub id: NodeId,

    pub label: String,
}

/* === Enums === */

#[derive(Debug, thiserror::Error)]
pub enum Error {
    // Device discovery and connection.
    #[error("no Hyphos USB device found")]
    DeviceNotFound,

    #[error("Hyphos USB device {0:06} was not found")]
    DeviceIdNotFound(NodeId),

    #[error(
        "multiple candidates matched and no single one was unambiguous; \
         select one explicitly: [{}]",
        candidates_list(.0)
    )]
    AmbiguousDevices(Vec<Candidate>),

    #[error("device is unavailable: {0}")]
    Device(String),

    #[error("connection failed: {0}")]
    Connection(String),

    #[error("request timed out")]
    Timeout,

    #[error(
        "protocol version mismatch: host speaks {host}, device answered {device:?}; \
         reflash the board to matching firmware"
    )]
    ProtocolMismatch { host: u8, device: Option<u8> },

    #[error("response payload does not match the request")]
    UnexpectedResponse,

    // Local validation.
    #[error("invalid argument: {0}")]
    InvalidArgument(&'static str),

    // Invocation outcomes.
    #[error("invocation {0:?} stopped before completion")]
    InvocationStopped(InvocationId),

    #[error("invocation {0:?} failed in its hardware driver")]
    InvocationFailed(InvocationId),

    #[error(
        "node {node:06} has been silent for {silent_for_s}s according to the gateway's own \
         registry; it is unreachable"
    )]
    NodeUnreachable { node: NodeId, silent_for_s: u16 },

    // Wire rejections, mapped 1:1 from the contract's error kinds.
    #[error("request values are malformed, out of range, or violate device limits")]
    InvalidInput,

    #[error("auxiliary GPIO {} rejected: {reason:?}", gpio.0)]
    AuxGpio { gpio: AuxGpioId, reason: AuxGpioError },

    #[error("the addressed node or lane cannot perform this request")]
    Unsupported,

    #[error("the caller is not allowed to perform this request")]
    Unauthorized,

    #[error("the addressed node, lane, or invocation does not exist")]
    NotFound,

    #[error("the resource is executing conflicting work; retry after it completes")]
    Busy,

    #[error("node state does not allow the request yet; change that state first")]
    Conflict,

    #[error("the node is leased to {holder}; retry once that lease is released or expires")]
    Leased { holder: LeaseHolder },

    #[error("the node cannot serve the request right now; retry later")]
    Unavailable,

    #[error("a request identifier was reused with different request contents")]
    DuplicateRequest,

    // Operations.
    #[error("node {node:06} does not serve operation {operation}")]
    OperationMissing { node: NodeId, operation: String },

    #[error(
        "node {node:06} serves operation {operation} with fingerprint {device}, but this host was built with {host}; \
         rebuild the host or reflash the node so both use the same operation version"
    )]
    OperationMismatch { node: NodeId, operation: String, host: Fingerprint, device: Fingerprint },

    #[error("no operation descriptor is registered for {0}; register the operation's descriptor first")]
    UnknownOperation(String),

    #[error("operation payload does not match its schema: {0}")]
    Payload(String),
}

/* === Traits === */

/* === Implementations === */

impl From<&crate::UsbDevice> for Candidate {
    fn from(device: &crate::UsbDevice) -> Self {
        Self {
            id: device.id,
            label: device.label.clone(),
        }
    }
}

impl From<&crate::node::NodeSummary> for Candidate {
    fn from(summary: &crate::node::NodeSummary) -> Self {
        Self {
            id: summary.info.id,
            label: summary.info.identifier.to_string(),
        }
    }
}

impl From<WireError> for Error {
    fn from(error: WireError) -> Self {
        match error {
            WireError::InvalidInput => Self::InvalidInput,
            WireError::AuxGpio { gpio, reason } => Self::AuxGpio { gpio, reason },
            // An Unknown Operation Means The Node's Firmware Does Not Define It (Older, Or Newer With It Retired).
            WireError::Unsupported | WireError::UnknownOperation => Self::Unsupported,
            WireError::Unauthorized => Self::Unauthorized,
            WireError::NotFound => Self::NotFound,
            WireError::Busy => Self::Busy,
            WireError::Conflict => Self::Conflict,
            WireError::Leased { holder } => Self::Leased { holder },
            WireError::Unavailable => Self::Unavailable,
            WireError::Timeout => Self::Timeout,
            WireError::UnsupportedVersion => Self::ProtocolMismatch { host: PROTOCOL_VERSION, device: None },
            WireError::DuplicateRequestConflict => Self::DuplicateRequest,
            // A Rejection Code From Newer Firmware Than This Host.
            WireError::Unknown { .. } => Self::UnexpectedResponse,
        }
    }
}

impl From<CallError> for Error {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Rejected(error) => error.into(),
            CallError::UnexpectedResponse => Self::UnexpectedResponse,
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn candidates_list(candidates: &[Candidate]) -> String {
    use fmt::Write;

    let mut list = String::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if index > 0 {
            list.push_str(", ");
        }
        let _ = write!(list, "{:06}", candidate.id.0);
        if !candidate.label.is_empty() {
            let _ = write!(list, " \"{}\"", candidate.label);
        }
    }
    list
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_rejections_map() {
        assert!(matches!(Error::from(WireError::Busy), Error::Busy));
        assert!(matches!(Error::from(WireError::NotFound), Error::NotFound));
        assert!(matches!(Error::from(WireError::Leased { holder: LeaseHolder::Usb }), Error::Leased { holder: LeaseHolder::Usb }));
        assert!(matches!(Error::from(WireError::Unavailable), Error::Unavailable));
        assert!(matches!(Error::from(WireError::UnsupportedVersion), Error::ProtocolMismatch { host: PROTOCOL_VERSION, device: None }));
    }

    #[test]
    fn candidates_without_labels() {
        let candidate = |id, label: &str| Candidate { id: NodeId(id), label: label.into() };
        assert_eq!(candidates_list(&[candidate(273_282, "Gateway"), candidate(471_810, "")]), "273282 \"Gateway\", 471810");
    }

    #[test]
    fn call_failures_mismatch() {
        assert!(matches!(
            Error::from(CallError::Rejected(WireError::Leased { holder: LeaseHolder::Usb })),
            Error::Leased { holder: LeaseHolder::Usb }
        ));
        assert!(matches!(Error::from(CallError::UnexpectedResponse), Error::UnexpectedResponse));
    }
}
