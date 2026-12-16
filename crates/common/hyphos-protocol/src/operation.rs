/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Stable wire identifiers for runtime operations, responses, events and errors, and the range node operations take.
//
// Every value that crosses the wire starts with a one-byte identifier. Identifiers below `OPERATION_BASE` belong to the
// node runtime and are never reused; a schema change gives the operation a new identifier. Identifiers from
// `OPERATION_BASE` belong to whichever operation or event a node's catalog placed there, and a receiver answers an
// identifier it does not serve with `Error::UnknownOperation`.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt;

// Third Party Imports
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, SeqAccess, Visitor},
    ser::SerializeTuple,
};

// Local Imports
use crate::{
    contract::{NodeEvent, OPERATION_BASE, OPERATION_END, OPERATION_LAST, OperationCall, Payload},
    error::Error,
};
use crate::{
    gateway, node,
    wire::{EventPayload, InvocationEvent, Request, Response},
};

/* === Constants === */

const RESPONSE_OPERATION: u8 = 0x40;
const RESPONSE_ERROR: u8 = 0xFF;
const EVENT_INVOCATION: u8 = 0x01;

/* === Macros === */

macro_rules! operations {
    ($($group:ident($module:ident)::$variant:ident = $id:literal, $name:literal, usb: $usb:literal, mesh: $mesh:literal, write: $write:literal;)*) => {
        /// Every runtime operation, in identifier order.
        pub const OPERATIONS: &[RuntimeOperation] = &[$(RuntimeOperation { id: $id, name: $name, usb: $usb, mesh: $mesh, write: $write }),*];

        $(
            impl OperationRequest for $module::$variant {
                const OPERATION: &'static RuntimeOperation = match RuntimeOperation::find($id) {
                    Some(operation) => operation,
                    None => panic!("every operation body has a table entry"),
                };
            }
        )*

        impl Request {
            /// The runtime operation this request addresses; `None` for a node operation.
            #[must_use]
            pub const fn operation(&self) -> Option<&'static RuntimeOperation> {
                // Exhaustive, so a request variant without an identifier fails to compile.
                let id = match self {
                    $(Self::$group($module::Request::$variant(_)) => $id,)*
                    Self::Operation(_) => return None,
                };
                RuntimeOperation::find(id)
            }

            /// The one-byte identifier this request leads with.
            #[must_use]
            pub const fn id(&self) -> u8 {
                match self {
                    $(Self::$group($module::Request::$variant(_)) => $id,)*
                    Self::Operation(request) => request.operation,
                }
            }
        }

        impl Serialize for Request {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                match self {
                    $(Self::$group($module::Request::$variant(body)) => tagged(serializer, $id, body),)*
                    Self::Operation(request) => tagged(serializer, request.operation, &(request.check, request.admission, &request.payload)),
                }
            }
        }

        tagged_deserialize!(Request, "a request operation", |id, seq| match id {
            $($id => Ok(Request::$group($module::Request::$variant(body(&mut seq)?))),)*
            OPERATION_BASE..=OPERATION_LAST => {
                let (check, admission, payload) = body(&mut seq)?;
                Ok(Request::Operation(OperationCall { operation: id, check, admission, payload }))
            }
            _ => Err(de::Error::custom("unknown operation")),
        });
    };
}

macro_rules! tagged_deserialize {
    ($type:ident $(readable $mirror:ident)?, $expecting:literal, |$id:ident, $seq:ident| $decode:expr) => {
        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct Tagged;

                impl<'de> Visitor<'de> for Tagged {
                    type Value = $type;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str($expecting)
                    }

                    fn visit_seq<A: SeqAccess<'de>>(self, mut $seq: A) -> Result<$type, A::Error> {
                        let $id: u8 = body(&mut $seq)?;
                        $decode
                    }
                }

                $(
                    if deserializer.is_human_readable() {
                        return $mirror::deserialize(deserializer).map(Into::into);
                    }
                )?
                deserializer.deserialize_tuple(2, Tagged)
            }
        }
    };
}

/* === Type Aliases === */

/* === Structs === */

/// A runtime operation: its frozen identifier, name and access rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimeOperation {
    pub id: u8,

    pub name: &'static str,

    pub usb: bool,

    pub mesh: bool,

    pub write: bool,
}

/// The runtime operations a node serves, one bit per identifier below [`OperationSet::LIMIT`].
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct OperationSet([u8; 8]);

/* === Enums === */

/* === Traits === */

/// A runtime request body addressed by exactly one operation.
pub trait OperationRequest {
    const OPERATION: &'static RuntimeOperation;
}

/* === Implementations === */

impl RuntimeOperation {
    #[must_use]
    pub const fn find(id: u8) -> Option<&'static Self> {
        let mut index = 0;
        while index < OPERATIONS.len() {
            if OPERATIONS[index].id == id {
                return Some(&OPERATIONS[index]);
            }
            index += 1;
        }
        None
    }
}

impl OperationSet {
    pub const EMPTY: Self = Self([0; 8]);

    /// Runtime identifiers stay below the node operation range.
    pub const LIMIT: u8 = OPERATION_BASE;

    #[must_use]
    pub const fn with(mut self, operation: &RuntimeOperation) -> Self {
        assert!(operation.id < Self::LIMIT, "runtime operation identifiers stay below OperationSet::LIMIT");
        self.0[(operation.id / 8) as usize] |= 1 << (operation.id % 8);
        self
    }

    #[must_use]
    pub const fn union(mut self, other: Self) -> Self {
        let mut index = 0;
        while index < self.0.len() {
            self.0[index] |= other.0[index];
            index += 1;
        }
        self
    }

    #[must_use]
    pub const fn contains(&self, operation: &RuntimeOperation) -> bool {
        operation.id < Self::LIMIT && self.0[(operation.id / 8) as usize] & (1 << (operation.id % 8)) != 0
    }

    /// The known operations in this set; identifiers this build does not define are skipped.
    pub fn iter(&self) -> impl Iterator<Item = &'static RuntimeOperation> + '_ {
        OPERATIONS.iter().filter(|operation| self.contains(operation))
    }
}

operations! {
    Node(node)::Describe = 0x01, "node.describe", usb: true, mesh: true, write: false;
    Node(node)::Status = 0x02, "node.status", usb: true, mesh: true, write: false;
    Node(node)::Identify = 0x03, "node.identify", usb: true, mesh: true, write: false;
    Node(node)::ReadDiagnostics = 0x04, "node.diagnostics", usb: true, mesh: true, write: false;
    Node(node)::ReadJournal = 0x05, "node.journal", usb: true, mesh: true, write: false;
    Node(node)::InvocationStatus = 0x06, "node.invocation_status", usb: true, mesh: true, write: false;
    Node(node)::CancelInvocation = 0x07, "node.cancel_invocation", usb: true, mesh: true, write: true;
    Node(node)::Restart = 0x0A, "node.restart", usb: true, mesh: true, write: true;
    Node(node)::Poll = 0x0B, "node.poll", usb: true, mesh: true, write: false;
    Node(node)::Catalog = 0x0D, "node.catalog", usb: true, mesh: true, write: false;
    Node(node)::ReadLease = 0x0E, "node.lease", usb: true, mesh: true, write: false;
    Node(node)::AcquireLease = 0x0F, "node.lease.acquire", usb: true, mesh: true, write: true;
    Node(node)::ReleaseLease = 0x10, "node.lease.release", usb: true, mesh: true, write: false;
    Node(node)::ReadPeripheral = 0x11, "node.peripheral", usb: true, mesh: true, write: false;
    Node(node)::ReadDescriptor = 0x12, "node.descriptor", usb: true, mesh: true, write: false;
    Gateway(gateway)::Nodes = 0x20, "gateway.nodes", usb: true, mesh: false, write: false;
}

impl Serialize for Response {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use node::Response as N;
        match self {
            Self::Node(N::Description(body)) => tagged(serializer, 0x01, body),
            Self::Node(N::Status(body)) => tagged(serializer, 0x02, body),
            Self::Node(N::Identified) => tagged(serializer, 0x03, &()),
            Self::Node(N::Diagnostics(body)) => tagged(serializer, 0x04, body),
            Self::Node(N::Journal(body)) => tagged(serializer, 0x05, body),
            Self::Node(N::InvocationStatus(body)) => tagged(serializer, 0x06, body),
            Self::Node(N::InvocationCancelled(body)) => tagged(serializer, 0x07, body),
            Self::Node(N::RestartScheduled { bootloader }) => tagged(serializer, 0x0A, bootloader),
            Self::Node(N::Polled) => tagged(serializer, 0x0B, &()),
            Self::Node(N::Catalog(body)) => tagged(serializer, 0x0D, body),
            Self::Node(N::Lease(body)) => tagged(serializer, 0x0E, body),
            Self::Node(N::LeaseReleased) => tagged(serializer, 0x10, &()),
            Self::Node(N::Peripheral(body)) => tagged(serializer, 0x11, body),
            Self::Node(N::Descriptor(body)) => tagged(serializer, 0x12, body),
            Self::Gateway(gateway::Response::Nodes(body)) => tagged(serializer, 0x20, body),
            Self::Operation(payload) => tagged(serializer, RESPONSE_OPERATION, payload),
            Self::Error(error) => tagged(serializer, RESPONSE_ERROR, error),
        }
    }
}

tagged_deserialize!(Response, "a response", |id, seq| {
    use node::Response as N;
    Ok(match id {
        0x01 => N::Description(body(&mut seq)?).into(),
        0x02 => N::Status(body(&mut seq)?).into(),
        0x03 => N::Identified.into(),
        0x04 => N::Diagnostics(body(&mut seq)?).into(),
        0x05 => N::Journal(body(&mut seq)?).into(),
        0x06 => N::InvocationStatus(body(&mut seq)?).into(),
        0x07 => N::InvocationCancelled(body(&mut seq)?).into(),
        0x0A => N::RestartScheduled { bootloader: body(&mut seq)? }.into(),
        0x0B => N::Polled.into(),
        0x0D => N::Catalog(body(&mut seq)?).into(),
        0x0E => N::Lease(body(&mut seq)?).into(),
        0x10 => N::LeaseReleased.into(),
        0x11 => N::Peripheral(body(&mut seq)?).into(),
        0x12 => N::Descriptor(body(&mut seq)?).into(),
        0x20 => gateway::Response::Nodes(body(&mut seq)?).into(),
        RESPONSE_OPERATION => Response::Operation(body(&mut seq)?),
        RESPONSE_ERROR => Response::Error(body(&mut seq)?),
        _ => return Err(de::Error::custom("unknown response")),
    })
});

/// The derived, self-describing shape journals keep in JSON; only compact binary encodings use identifiers.
#[derive(Serialize, Deserialize)]
#[serde(rename = "EventPayload")]
enum ReadableEvent {
    Invocation(InvocationEvent),

    Node { kind: u8, payload: Payload },

    Unknown { kind: u8 },
}

impl From<ReadableEvent> for EventPayload {
    fn from(event: ReadableEvent) -> Self {
        match event {
            ReadableEvent::Invocation(event) => Self::Invocation(event),
            ReadableEvent::Node { kind, payload } => Self::Node(NodeEvent { kind, payload }),
            ReadableEvent::Unknown { kind } => Self::Unknown { kind },
        }
    }
}

impl Serialize for EventPayload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return match self {
                Self::Invocation(event) => ReadableEvent::Invocation(*event),
                Self::Node(event) => ReadableEvent::Node {
                    kind: event.kind,
                    payload: event.payload.clone(),
                },
                Self::Unknown { kind } => ReadableEvent::Unknown { kind: *kind },
            }
            .serialize(serializer);
        }
        match self {
            Self::Invocation(event) => tagged(serializer, EVENT_INVOCATION, &(event.invocation, event.state)),
            Self::Node(event) => tagged(serializer, event.kind, &event.payload),
            Self::Unknown { kind } => tagged(serializer, *kind, &()),
        }
    }
}

tagged_deserialize!(EventPayload readable ReadableEvent, "an event", |kind, seq| {
    Ok(match kind {
        EVENT_INVOCATION => {
            let (invocation, state) = body(&mut seq)?;
            EventPayload::Invocation(InvocationEvent { invocation, state })
        }
        OPERATION_BASE..=OPERATION_LAST => EventPayload::Node(NodeEvent {
            kind,
            payload: body(&mut seq)?,
        }),
        kind => EventPayload::Unknown { kind },
    })
});

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::InvalidInput => tagged(serializer, 0x01, &()),
            Self::AuxGpio { gpio, reason } => tagged(serializer, 0x02, &(gpio, reason)),
            Self::Unsupported => tagged(serializer, 0x03, &()),
            Self::Unauthorized => tagged(serializer, 0x04, &()),
            Self::NotFound => tagged(serializer, 0x05, &()),
            Self::Busy => tagged(serializer, 0x06, &()),
            Self::Conflict => tagged(serializer, 0x07, &()),
            Self::Leased { holder } => tagged(serializer, 0x08, holder),
            Self::Unavailable => tagged(serializer, 0x09, &()),
            Self::UnsupportedVersion => tagged(serializer, 0x0A, &()),
            Self::DuplicateRequestConflict => tagged(serializer, 0x0B, &()),
            Self::UnknownOperation => tagged(serializer, 0x0C, &()),
            Self::Timeout => tagged(serializer, 0x0D, &()),
            Self::Unknown { code } => tagged(serializer, *code, &()),
        }
    }
}

tagged_deserialize!(Error, "an error", |code, seq| {
    Ok(match code {
        0x01 => Error::InvalidInput,
        0x02 => {
            let (gpio, reason) = body(&mut seq)?;
            Error::AuxGpio { gpio, reason }
        }
        0x03 => Error::Unsupported,
        0x04 => Error::Unauthorized,
        0x05 => Error::NotFound,
        0x06 => Error::Busy,
        0x07 => Error::Conflict,
        0x08 => Error::Leased { holder: body(&mut seq)? },
        0x09 => Error::Unavailable,
        0x0A => Error::UnsupportedVersion,
        0x0B => Error::DuplicateRequestConflict,
        0x0C => Error::UnknownOperation,
        0x0D => Error::Timeout,
        // An Error Closes Its Frame, So A Newer Code's Payload Is Left Unread.
        code => Error::Unknown { code },
    })
});

/* === Public Functions === */

/// Whether a request frame body starting with this byte names a runtime operation or a node operation.
#[must_use]
pub const fn is_known_operation(id: u8) -> bool {
    RuntimeOperation::find(id).is_some() || (id >= OPERATION_BASE && id < OPERATION_END)
}

/* === Private Functions === */

fn tagged<S: Serializer, T: Serialize + ?Sized>(serializer: S, id: u8, body: &T) -> Result<S::Ok, S::Error> {
    let mut tuple = serializer.serialize_tuple(2)?;
    tuple.serialize_element(&id)?;
    tuple.serialize_element(body)?;
    tuple.end()
}

fn body<'de, A: SeqAccess<'de>, T: Deserialize<'de>>(seq: &mut A) -> Result<T, A::Error> {
    seq.next_element()?.ok_or_else(|| de::Error::custom("missing tagged body"))
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use std::collections::BTreeSet;

    use super::*;
    use crate::{
        codec::{RequestFrame, RequestHeader, decode_request_frame},
        mesh,
        node::{InvocationId, NodeId, RequestId},
        testing::motion,
        wire::{Event, PROTOCOL_VERSION},
    };

    fn encode<T: Serialize>(value: &T) -> std::vec::Vec<u8> {
        postcard::to_allocvec(value).unwrap()
    }

    #[test]
    fn operation_table_frozen() {
        let ids: std::vec::Vec<_> = OPERATIONS.iter().map(|operation| (operation.id, operation.name)).collect();
        // Identifiers are never reused or renumbered; append new operations with fresh identifiers.
        assert_eq!(
            ids,
            [
                (0x01, "node.describe"),
                (0x02, "node.status"),
                (0x03, "node.identify"),
                (0x04, "node.diagnostics"),
                (0x05, "node.journal"),
                (0x06, "node.invocation_status"),
                (0x07, "node.cancel_invocation"),
                (0x0A, "node.restart"),
                (0x0B, "node.poll"),
                (0x0D, "node.catalog"),
                (0x0E, "node.lease"),
                (0x0F, "node.lease.acquire"),
                (0x10, "node.lease.release"),
                (0x11, "node.peripheral"),
                (0x12, "node.descriptor"),
                (0x20, "gateway.nodes"),
            ]
        );
        assert_eq!(OPERATIONS.iter().map(|operation| operation.id).collect::<BTreeSet<_>>().len(), OPERATIONS.len());
        assert!(OPERATIONS.iter().all(|operation| operation.id < OPERATION_BASE));
        // Names Follow The Harmos Operation Grammar: Dotted `[a-z][a-z0-9_]*` Segments.
        let segment = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_lowercase())
                && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        };
        assert!(OPERATIONS.iter().all(|operation| operation.name.split('.').all(segment)));
    }

    #[test]
    fn requests_lead_with_operation() {
        let describe: Request = node::Describe.into();
        assert_eq!(encode(&describe), [0x01]);
        assert_eq!(describe.operation().unwrap().name, "node.describe");
        let read: Request = node::ReadJournal { after_sequence: 5 }.into();
        assert_eq!(encode(&read)[0], 0x05);
        assert_eq!(postcard::from_bytes::<Request>(&encode(&read)).unwrap(), read);
        assert!(postcard::from_bytes::<Request>(&[0x3E]).is_err());
    }

    #[test]
    fn operation_calls_opaque() {
        let request = Request::Operation(OperationCall {
            operation: 0x53,
            check: 0xA5,
            admission: crate::contract::Admission { priority: 16 },
            payload: Payload::from_slice(&[2]).unwrap(),
        });
        // Identifier, check byte and priority byte, then the length-prefixed body.
        assert_eq!(encode(&request), [0x53, 0xA5, 0x10, 0x01, 0x02]);
        assert_eq!(postcard::from_bytes::<Request>(&encode(&request)).unwrap(), request);
        assert_eq!(request.operation(), None);
        assert_eq!(request.id(), 0x53);
        assert!(postcard::from_bytes::<Request>(&[0xFF, 0x00, 0x00, 0x00]).is_err());
        let response: Response = node::InvocationSnapshot::completed(InvocationId(3), 0x45, &motion::Response::Configured).unwrap().into();
        // Invocation, operation, lanes and state, no errors, then the optional length-prefixed response body.
        assert_eq!(encode(&response), [RESPONSE_OPERATION, 0x03, 0x45, 0x00, 0x01, 0x00, 0x00, 0x01, 0x01, 0x00]);
        assert_eq!(postcard::from_bytes::<Response>(&encode(&response)).unwrap(), response);
    }

    #[test]
    fn events_tag_kind() {
        let invocation = EventPayload::Invocation(InvocationEvent {
            invocation: InvocationId(7),
            state: node::InvocationState::Completed,
        });
        assert_eq!(encode(&invocation), [EVENT_INVOCATION, 0x07, 0x01]);
        let node = EventPayload::Node(NodeEvent {
            kind: 0x46,
            payload: Payload::from_slice(&[9, 9]).unwrap(),
        });
        assert_eq!(encode(&node), [0x46, 0x02, 0x09, 0x09]);
        for event in [invocation, node] {
            assert_eq!(postcard::from_bytes::<EventPayload>(&encode(&event)).unwrap(), event);
            let json = serde_json::to_string(&event).unwrap();
            assert_eq!(serde_json::from_str::<EventPayload>(&json).unwrap(), event);
        }
    }

    #[test]
    fn header_bytes_frozen() {
        // Version, request ID and destination open every request frame, exactly as in wire version 14.
        let envelope = crate::wire::RequestEnvelope {
            version: PROTOCOL_VERSION,
            request_id: RequestId(300),
            destination: NodeId(7),
            request: node::Poll.into(),
        };
        assert_eq!(encode(&envelope), [PROTOCOL_VERSION, 0xAC, 0x02, 0x07, 0x0B]);
    }

    #[test]
    fn unknown_operation_keeps_request_id() {
        let mut frame = cobs_frame(&[PROTOCOL_VERSION, 0x09, 0x00, 0x3E, 0x01, 0x02]);
        let header = RequestHeader {
            version: PROTOCOL_VERSION,
            request_id: RequestId(9),
            destination: NodeId(0),
        };
        assert_eq!(decode_request_frame(&mut frame), Ok(RequestFrame::Rejected { header, error: Error::UnknownOperation }));

        let mut malformed = cobs_frame(&[PROTOCOL_VERSION, 0x09, 0x00, 0x05]);
        assert_eq!(decode_request_frame(&mut malformed), Ok(RequestFrame::Rejected { header, error: Error::InvalidInput }));

        let mut foreign = cobs_frame(&[16, 0x09, 0x00, 0x00, 0x00]);
        let header = RequestHeader { version: 16, ..header };
        assert_eq!(decode_request_frame(&mut foreign), Ok(RequestFrame::Rejected { header, error: Error::UnsupportedVersion }));
    }

    #[test]
    fn mesh_unknown_operation_rejected() {
        // Header, `Message::Request`, acknowledgment fields, then runtime identifier 0x3E, which no operation uses.
        let packet = [PROTOCOL_VERSION, 0x01, 0x02, 0x03, 0x04, 0x00, 0x00, 0x00, 0x3E];
        let header = mesh::Header {
            version: PROTOCOL_VERSION,
            source: NodeId(1),
            session: crate::node::SessionId(2),
            destination: NodeId(3),
            request_id: RequestId(4),
        };
        assert_eq!(mesh::decode_frame(&packet), Ok(mesh::Frame::Rejected { header, error: Error::UnknownOperation }));
    }

    #[test]
    fn newer_codes_decode_as_unknown() {
        assert_eq!(postcard::from_bytes::<Error>(&[0x60]).unwrap(), Error::Unknown { code: 0x60 });
        assert_eq!(postcard::from_bytes::<EventPayload>(&[0x30, 0x01]).unwrap(), EventPayload::Unknown { kind: 0x30 });
        let response = Response::Error(Error::Leased {
            holder: crate::node::LeaseHolder::Gateway {
                node: NodeId(5),
                session: crate::node::SessionId(2),
            },
        });
        // The holder's variant, then its gateway and session.
        assert_eq!(encode(&response), [RESPONSE_ERROR, 0x08, 0x01, 0x05, 0x02]);
        assert_eq!(postcard::from_bytes::<Response>(&encode(&response)).unwrap(), response);
    }

    #[test]
    fn unknown_event_keeps_response() {
        // The event closes the mesh response, so an unknown kind never hides the response before it.
        let event = Event {
            id: crate::node::EventId(3),
            payload: EventPayload::Unknown { kind: 0x30 },
        };
        let message = mesh::Message::Response {
            response: node::Response::Polled.into(),
            event: Some(event),
        };
        assert_eq!(postcard::from_bytes::<mesh::Message>(&encode(&message)).unwrap(), message);
    }

    #[test]
    fn responses_roundtrip() {
        let responses: [Response; 4] = [
            node::Response::InvocationCancelled(node::InvocationSnapshot {
                id: InvocationId(5),
                operation: 0x40,
                lanes: node::LaneSet::one(node::LaneId(1)),
                state: node::InvocationState::Stopped,
                error: None,
                cleanup_error: None,
                response: None,
            })
            .into(),
            node::Response::RestartScheduled { bootloader: Some(node::Bootloader::Usb) }.into(),
            node::InvocationSnapshot::active(InvocationId(4), 0x40, node::LaneSet::one(node::LaneId(0))).into(),
            node::InvocationSnapshot::completed(InvocationId(6), 0x45, &motion::Response::Configured).unwrap().into(),
        ];
        for response in responses {
            assert_eq!(postcard::from_bytes::<Response>(&encode(&response)).unwrap(), response);
        }
    }

    #[test]
    fn operation_set_frozen() {
        let set = OperationSet::EMPTY.with(node::Describe::OPERATION).with(gateway::Nodes::OPERATION);
        // One Bit Per Identifier, Least Significant First, Always Eight Bytes.
        let mut expected = [0; 8];
        expected[0] = 0b10;
        expected[4] = 0b1;
        assert_eq!(encode(&set), expected);
        assert!(set.contains(node::Describe::OPERATION) && !set.contains(node::Status::OPERATION));
        assert_eq!(set.iter().map(|operation| operation.name).collect::<std::vec::Vec<_>>(), ["node.describe", "gateway.nodes"]);
        assert!(OPERATIONS.iter().all(|operation| operation.id < OperationSet::LIMIT));
    }

    fn cobs_frame(raw: &[u8]) -> std::vec::Vec<u8> {
        let mut frame = std::vec![0; raw.len() + 2];
        let length = cobs::encode(raw, &mut frame);
        frame.truncate(length);
        frame.push(0);
        frame
    }
}
