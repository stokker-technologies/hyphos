/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Exercise The Host Runtime Through In-Process Byte Streams.

/* === Modules === */

/* === Re-Exports === */

pub use crate::transport::framing::FrameReader;
pub use crate::transport::{Connection, DEFAULT_TIMEOUT, MAX_IN_FLIGHT};

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    task::JoinHandle,
};

// Local Imports
use crate::NodeHandle;
use hyphos_protocol::{
    codec::{MAX_FRAME_SIZE, decode_request, encode_response},
    node::{NodeId, NodeInfo, NodeStatus, RUNTIME_VERSION, RequestId},
    wire::{PROTOCOL_VERSION, Request, RequestEnvelope, Response, ResponseEnvelope},
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

#[must_use]
pub fn typed(node: NodeHandle, kind: &str) -> crate::ConnectedNode {
    crate::ConnectedNode::from_verified(node, kind)
}

/// Answers `node.catalog` with a single page listing `operations` in order from the first operation identifier.
#[must_use]
pub fn catalog(operations: &'static [crate::OperationDefinition]) -> Response {
    let catalog = crate::Catalog { operations, events: &[] };
    hyphos_protocol::node::Response::Catalog(catalog.page(0)).into()
}

/// Answers `node.descriptor` for a node named `identifier` serving `operations`, in USB-sized windows.
#[must_use]
pub fn descriptor(
    identifier: &'static str, operations: &'static [crate::OperationDefinition], read: hyphos_protocol::node::ReadDescriptor,
) -> Response {
    let descriptor = hyphos_protocol::descriptor::Descriptor {
        node: crate::Metadata::new(identifier, "Test node"),
        version: RUNTIME_VERSION,
        runtime: RUNTIME_VERSION,
        lanes: &[],
        peripherals: &[],
        catalog: crate::Catalog { operations, events: &[] },
    };
    match descriptor.chunk(read.offset, hyphos_protocol::descriptor::DESCRIPTOR_CHUNK) {
        Ok(chunk) => hyphos_protocol::node::Response::Descriptor(chunk).into(),
        Err(error) => Response::Error(error),
    }
}

/// Decodes `request` as a call to operation `O` when it targets `O` in a catalog listing `operations`.
#[must_use]
pub fn operation_call<O: crate::Operation>(request: &Request, operations: &'static [crate::OperationDefinition]) -> Option<O::Request> {
    let Request::Operation(call) = request else { return None };
    let (_, definition) = crate::Catalog { operations, events: &[] }.resolve(call.operation)?;
    if definition.key != O::DEFINITION.key || call.check != definition.fingerprint.check() {
        return None;
    }
    hyphos_protocol::contract::decode_payload(&call.payload).ok()
}

/// An invocation in `state`; a completed one carries the empty response of an operation that answers `()`.
#[must_use]
pub fn snapshot(invocation: hyphos_protocol::node::InvocationId, state: crate::InvocationState) -> crate::InvocationSnapshot {
    let mut snapshot =
        hyphos_protocol::node::InvocationSnapshot::active(invocation, hyphos_protocol::contract::OPERATION_BASE, crate::LaneSet::EMPTY);
    snapshot.state = state;
    if state == crate::InvocationState::Completed {
        snapshot.response = Some(hyphos_protocol::contract::Payload::new());
    }
    snapshot
}

/// The answer to a call whose invocation is still running.
#[must_use]
pub fn running(invocation: hyphos_protocol::node::InvocationId) -> Response {
    hyphos_protocol::node::InvocationSnapshot::active(invocation, hyphos_protocol::contract::OPERATION_BASE, crate::LaneSet::EMPTY).into()
}

/// The answer to a call that completed on its first poll with `response`.
#[must_use]
pub fn completed<T: serde::Serialize>(invocation: hyphos_protocol::node::InvocationId, response: &T) -> Response {
    hyphos_protocol::node::InvocationSnapshot::completed(invocation, hyphos_protocol::contract::OPERATION_BASE, response).unwrap().into()
}

#[must_use]
pub fn gateway(node: NodeHandle) -> crate::GatewayNode {
    crate::GatewayNode::new(node)
}

#[must_use]
pub fn connected() -> (Connection, DuplexStream) {
    let (host, device) = tokio::io::duplex(4096);
    let (reader, writer) = tokio::io::split(host);
    (Connection::spawn(FrameReader::new(reader), writer), device)
}

pub async fn read_request(device: &mut DuplexStream) -> RequestEnvelope {
    let mut frame = Vec::new();
    loop {
        let mut byte = [0_u8; 1];
        device.read_exact(&mut byte).await.expect("host keeps the stream open");
        frame.push(byte[0]);
        if byte[0] == 0 {
            return decode_request(&mut frame).expect("host sends valid request frames");
        }
    }
}

pub async fn send_response(device: &mut DuplexStream, request_id: RequestId, response: Response) {
    send_versioned_response(device, PROTOCOL_VERSION, request_id, response).await;
}

pub async fn send_versioned_response(device: &mut DuplexStream, version: u8, request_id: RequestId, response: Response) {
    let envelope = ResponseEnvelope { version, request_id, response };
    let mut buffer = [0; MAX_FRAME_SIZE];
    let frame = encode_response(&envelope, &mut buffer).expect("test responses fit one frame");
    device.write_all(frame).await.expect("fake device stream stays open");
}

pub async fn send_raw(device: &mut DuplexStream, bytes: &[u8]) {
    device.write_all(bytes).await.expect("fake device stream stays open");
}

#[must_use]
pub fn status(node: NodeId) -> NodeStatus {
    NodeStatus {
        info: info(node),
        auxiliary_gpio: [hyphos_protocol::node::AuxGpioMode::HighImpedance; 4],
        auxiliary_gpio_access: [hyphos_protocol::node::AuxGpioAccess::NotAllocated; 4],
    }
}

#[must_use]
pub fn info(node: NodeId) -> NodeInfo {
    NodeInfo {
        identifier: crate::kinds::node_identifier("hyphos.sidecar").expect("valid kind"),
        id: node,
        firmware: RUNTIME_VERSION,
    }
}

pub fn respond(
    mut device: DuplexStream, mut script: impl FnMut(&Request) -> Response + Send + 'static,
) -> JoinHandle<Vec<RequestEnvelope>> {
    tokio::spawn(async move {
        let mut seen = Vec::new();
        loop {
            let mut frame = Vec::new();
            loop {
                let mut byte = [0_u8; 1];
                match device.read_exact(&mut byte).await {
                    Ok(_) => {}
                    Err(_) => return seen,
                }
                frame.push(byte[0]);
                if byte[0] == 0 {
                    break;
                }
            }
            let envelope = decode_request(&mut frame).expect("host sends valid request frames");
            // Every handle that called an operation releases its lease when dropped; the device accepts it.
            let response = match &envelope.request {
                Request::Node(hyphos_protocol::node::Request::ReleaseLease(_)) => hyphos_protocol::node::Response::LeaseReleased.into(),
                request => script(request),
            };
            send_response(&mut device, envelope.request_id, response).await;
            seen.push(envelope);
        }
    })
}

#[must_use]
pub fn node(connection: Connection, id: NodeId, via_gateway: bool) -> NodeHandle {
    NodeHandle::new(connection, id, via_gateway)
}

/// Describes `node` as discovery does, closing its connection when it does not answer.
pub async fn probe(node: NodeHandle) -> crate::Result<(NodeHandle, hyphos_protocol::node::NodeDescription)> {
    node.probe().await
}

pub async fn select_gateway(
    probes: Vec<(crate::UsbDevice, crate::Result<(NodeHandle, hyphos_protocol::node::NodeDescription)>)>,
) -> crate::Result<NodeHandle> {
    NodeHandle::select_gateway(probes).await
}

/* === Private Functions === */

/* === Tests === */
