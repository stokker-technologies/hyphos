/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Transport-independent request and response messages.

/* === Modules === */

#[macro_use]
mod conversion;
pub mod gateway;
pub mod gpio;
pub mod mesh;
pub mod node;
pub mod operation;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use serde::{Deserialize, Serialize};

// Local Imports
use crate::{
    contract::{NodeEvent, OperationCall},
    error::Error,
    node::{EventId, InvocationId, InvocationState, NodeId, RequestId},
};

/* === Constants === */

pub const PROTOCOL_VERSION: u8 = 23;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub version: u8,

    pub request_id: RequestId,

    pub destination: NodeId,

    pub request: Request,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ResponseEnvelope {
    pub version: u8,

    pub request_id: RequestId,

    pub response: Response,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: EventId,

    pub payload: EventPayload,
}

/// A terminal invocation state the node runtime reports, readable by gateways without any node contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InvocationEvent {
    pub invocation: InvocationId,

    pub state: InvocationState,
}

/* === Enums === */

// Requests, Responses And Event Payloads Encode As A Stable One-Byte Identifier And A Body; See `operation`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Node(node::Request),

    Gateway(gateway::Request),

    /// A node operation, opaque to every node but the one whose catalog assigned its identifier.
    Operation(OperationCall),
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Response {
    Node(node::Response),

    Gateway(gateway::Response),

    /// The invocation an operation call started: completed with its response body when the handler finished without
    /// waiting, active otherwise. Only the caller that knows which operation it called decodes the body.
    Operation(node::InvocationSnapshot),

    Error(Error),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EventPayload {
    Invocation(InvocationEvent),

    Node(NodeEvent),

    // An Event Kind From Newer Firmware; It Is Still Acknowledged So The Event Cursor Advances.
    Unknown { kind: u8 },
}

/* === Traits === */

/* === Implementations === */

impl EventPayload {
    /// The kind byte journals keep: `0x01` for invocations, the node's event kind for node events.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self {
            Self::Invocation(_) => 0x01,
            Self::Node(event) => event.kind,
            Self::Unknown { kind } => *kind,
        }
    }
}

impl Response {
    #[must_use]
    pub const fn is_success(&self) -> bool {
        !matches!(self, Self::Error(_))
    }

    /// The invocation snapshot an operation call answered with, if it did.
    #[must_use]
    pub const fn invocation(&self) -> Option<&node::InvocationSnapshot> {
        match self {
            Self::Operation(snapshot) => Some(snapshot),
            _ => None,
        }
    }
}

impl From<node::Request> for Request {
    fn from(request: node::Request) -> Self {
        Self::Node(request)
    }
}

impl From<gateway::Request> for Request {
    fn from(request: gateway::Request) -> Self {
        Self::Gateway(request)
    }
}

impl From<OperationCall> for Request {
    fn from(request: OperationCall) -> Self {
        Self::Operation(request)
    }
}

impl From<node::Response> for Response {
    fn from(response: node::Response) -> Self {
        Self::Node(response)
    }
}

impl From<gateway::Response> for Response {
    fn from(response: gateway::Response) -> Self {
        Self::Gateway(response)
    }
}

impl From<node::InvocationSnapshot> for Response {
    fn from(snapshot: node::InvocationSnapshot) -> Self {
        Self::Operation(snapshot)
    }
}

impl From<Error> for Response {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
