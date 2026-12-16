/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Verify Typed Host Identity Through The In-Process Device Backend.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use hyphos::prelude::*;
use hyphos::testing;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

#[tokio::test(start_paused = true)]
async fn connected_enum_identity() {
    for kind in [hyphos::kinds::GATEWAY, "hyphos.rotator", "hyphos.sidecar", "acme.lamp"] {
        let (connection, device) = testing::connected();
        let server = testing::respond(device, move |_| {
            let mut info = testing::info(NodeId(123_456));
            info.identifier = hyphos::kinds::node_identifier(kind).unwrap();
            hyphos_protocol::node::Response::Description(hyphos_protocol::node::NodeDescription {
                info,
                label: "Sidecar".try_into().unwrap(),
                peripherals: heapless::Vec::new(),
                operations: hyphos_protocol::operation::OperationSet::EMPTY,
            })
            .into()
        });
        let handle = testing::node(connection, NodeId(123_456), false);
        let description = handle.describe().await.unwrap();
        let typed = testing::typed(handle.clone(), description.info.identifier());
        assert_eq!(matches!(typed, ConnectedNode::Generic(_)), kind != hyphos::kinds::GATEWAY);
        assert_eq!(typed.node().id(), NodeId(123_456));
        drop(typed);
        drop(handle);
        server.await.unwrap();
    }
}

/* === Tests === */

#[tokio::test(start_paused = true)]
async fn remote_handle_correlation() {
    for leaf_count in [1, 2, 3, 7, 16] {
        let (connection, mut device) = testing::connected();
        let gateway = testing::gateway(testing::node(connection, NodeId(100_000), false));
        let mut calls = Vec::new();
        for index in 1..=leaf_count {
            let node = gateway.remote(NodeId(100_000 + index));
            calls.push(tokio::spawn(async move { node.describe().await.map(|description| description.info.id) }));
        }

        let mut requests = Vec::new();
        for _ in 0..leaf_count {
            requests.push(testing::read_request(&mut device).await);
        }
        let mut identifiers = requests.iter().map(|request| request.request_id.0).collect::<Vec<_>>();
        identifiers.sort_unstable();
        identifiers.dedup();
        assert_eq!(identifiers.len(), requests.len());

        // Shared USB Replies Can Complete In Any Node Order.
        for request in requests.into_iter().rev() {
            let response = hyphos_protocol::node::Response::Description(hyphos_protocol::node::NodeDescription {
                info: testing::info(request.destination),
                label: "Sidecar".try_into().unwrap(),
                peripherals: heapless::Vec::new(),
                operations: hyphos_protocol::operation::OperationSet::EMPTY,
            });
            testing::send_response(&mut device, request.request_id, response.into()).await;
        }
        for (index, call) in calls.into_iter().enumerate() {
            assert_eq!(call.await.unwrap().unwrap(), NodeId(100_001 + u32::try_from(index).unwrap()));
        }

        // A Describe Propagates A Radio Refusal; An Explicit Read Retry Can Succeed.
        let node = gateway.remote(NodeId(100_001));
        let failed = tokio::spawn(async move { node.describe().await.map(|description| description.info.id) });
        let request = testing::read_request(&mut device).await;
        testing::send_response(&mut device, request.request_id, hyphos_protocol::error::Error::Unavailable.into()).await;
        assert!(matches!(failed.await.unwrap(), Err(Error::Unavailable)));

        let node = gateway.remote(NodeId(100_001));
        let retry = tokio::spawn(async move { node.describe().await.map(|description| description.info.id) });
        let request = testing::read_request(&mut device).await;
        testing::send_response(
            &mut device,
            request.request_id,
            hyphos_protocol::node::Response::Description(hyphos_protocol::node::NodeDescription {
                info: testing::info(NodeId(100_001)),
                label: "Sidecar".try_into().unwrap(),
                peripherals: heapless::Vec::new(),
                operations: hyphos_protocol::operation::OperationSet::EMPTY,
            })
            .into(),
        )
        .await;
        assert_eq!(retry.await.unwrap().unwrap(), NodeId(100_001));
    }
}
