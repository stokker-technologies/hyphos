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

/* === Imports === */

// Standard Library Imports
use std::time::Duration;

// Third Party Imports

// Local Imports
use hyphos::prelude::*;
use hyphos::testing;
use hyphos_protocol::{
    error::Error as WireError,
    gateway,
    node::{self, InvocationId, InvocationState, LaneId, LeaseHolder, LeaseStatus, NodeDescription, NodeId, SessionId},
    wire::Request,
};

/* === Constants === */

const NODE: NodeId = NodeId(566_114);
const INVOCATION: InvocationId = InvocationId(7);
const CHANNEL: LaneId = LaneId(1);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

fn completed_snapshot() -> node::Response {
    node::Response::InvocationStatus(testing::snapshot(INVOCATION, InvocationState::Completed))
}

fn roster_page(silent_for_s: u16) -> gateway::NodePage {
    gateway::NodePage {
        nodes: heapless::Vec::from_slice(&[NodeSummary { info: testing::info(NODE), silent_for_s }]).unwrap(),
        next_after: None,
    }
}

fn device(id: u32, name: &str) -> UsbDevice {
    UsbDevice {
        id: NodeId(id),
        label: name.to_owned(),
        port: format!("/dev/tty.fake-{id}"),
    }
}

fn description(coordinator: bool) -> NodeDescription {
    let mut info = testing::info(NodeId(0));
    info.identifier = hyphos::kinds::node_identifier(if coordinator { hyphos::kinds::GATEWAY } else { "hyphos.sidecar" }).unwrap();
    NodeDescription {
        info,
        label: "Sidecar".try_into().unwrap(),
        peripherals: heapless::Vec::new(),
        operations: hyphos_protocol::operation::OperationSet::EMPTY,
    }
}

#[tokio::test(start_paused = true)]
async fn gpio_pulse_admission() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::Catalog(_)) => testing::catalog(gpio::OPERATIONS),
        request => match testing::operation_call::<gpio::Pulse>(request, gpio::OPERATIONS) {
            Some(request) if request.gpio == AuxGpioId(1) => testing::running(InvocationId(1)),
            Some(request) => WireError::AuxGpio {
                gpio: request.gpio,
                reason: AuxGpioError::Busy,
            }
            .into(),
            None => panic!("unexpected request: {request:?}"),
        },
    });
    {
        let gateway = testing::gateway(testing::node(connection, NodeId(273_282), true));
        let remote = gateway
            .connect_node(NodeSummary {
                info: testing::info(NODE),
                silent_for_s: 0,
            })
            .await
            .unwrap();
        let sidecar = remote.node();
        // A long pulse must acknowledge promptly, without a host sleep,
        // completion poll, or follow-up low command.
        sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_mins(1)).await.unwrap();
        sidecar.pulse_aux_gpio(AuxGpioId(1), Duration::from_millis(1)).await.unwrap();
        assert!(matches!(
            sidecar.pulse_aux_gpio(AuxGpioId(2), Duration::from_secs(1)).await,
            Err(Error::AuxGpio {
                gpio: AuxGpioId(2),
                reason: AuxGpioError::Busy
            })
        ));
    }
    let seen = responder.await.unwrap();
    // One catalog read, the three pulses, then the release as the handle drops.
    assert_eq!(seen.len(), 5);
    assert!(seen.iter().all(|request| request.destination == NODE));
    assert!(matches!(seen[4].request, Request::Node(node::Request::ReleaseLease(_))));
    for (request, expected_ms) in seen[1..4].iter().zip([60_000, 1, 1_000]) {
        let pulse = testing::operation_call::<gpio::Pulse>(&request.request, gpio::OPERATIONS).unwrap();
        assert_eq!(pulse.duration_ms, expected_ms);
    }
}

#[tokio::test(start_paused = true)]
async fn invalid_pulse_transport() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| panic!("invalid pulse reached transport: {request:?}"));
    {
        let node = testing::node(connection, NODE, true);
        for duration in
            [Duration::ZERO, Duration::from_nanos(1), Duration::from_micros(1_500), Duration::from_millis(60_001), Duration::MAX]
        {
            assert!(matches!(
                node.pulse_aux_gpio(AuxGpioId(1), duration).await,
                Err(Error::AuxGpio {
                    reason: AuxGpioError::InvalidDuration,
                    ..
                })
            ));
        }
        for gpio in [AuxGpioId(0), AuxGpioId(5)] {
            assert!(matches!(
                node.pulse_aux_gpio(gpio, Duration::from_secs(1)).await,
                Err(Error::AuxGpio { reason: AuxGpioError::InvalidId, .. })
            ));
        }
    }
    assert_eq!(responder.await.unwrap(), [] as [hyphos_protocol::wire::RequestEnvelope; 0]);
}

#[tokio::test(start_paused = true)]
async fn mesh_gpio_permissions() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::Catalog(_)) => testing::catalog(gpio::OPERATIONS),
        request if let Some(configure) = testing::operation_call::<gpio::Configure>(request, gpio::OPERATIONS) => {
            if configure.gpio == AuxGpioId(1) {
                testing::completed(InvocationId(1), &configure)
            } else {
                WireError::AuxGpio {
                    gpio: configure.gpio,
                    reason: AuxGpioError::Reserved,
                }
                .into()
            }
        }
        Request::Node(node::Request::Status(_)) => {
            let mut status = testing::status(NODE);
            status.auxiliary_gpio_access =
                [AuxGpioAccess::PushPull, AuxGpioAccess::Reserved, AuxGpioAccess::NotAllocated, AuxGpioAccess::InputOnly];
            node::Response::Status(status).into()
        }
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let gateway = testing::gateway(testing::node(connection, NodeId(273_282), true));
        let remote = gateway
            .connect_node(NodeSummary {
                info: testing::info(NODE),
                silent_for_s: 0,
            })
            .await
            .unwrap();
        assert_eq!(remote.node().status().await.unwrap().auxiliary_gpio_access[1], AuxGpioAccess::Reserved);
        remote.node().configure_aux_gpio(AuxGpioId(1), AuxGpioMode::DriveHigh).await.unwrap();
        assert!(matches!(
            remote.node().configure_aux_gpio(AuxGpioId(2), AuxGpioMode::DriveLow).await,
            Err(Error::AuxGpio {
                gpio: AuxGpioId(2),
                reason: AuxGpioError::Reserved
            })
        ));
        assert!(matches!(
            remote.node().configure_aux_gpio(AuxGpioId(0), AuxGpioMode::DriveLow).await,
            Err(Error::AuxGpio {
                gpio: AuxGpioId(0),
                reason: AuxGpioError::InvalidId
            })
        ));
    }
    let seen = responder.await.unwrap();
    // Status, one catalog read, the two GPIO calls that reach the node, and the release as the handle drops.
    assert_eq!(seen.len(), 5);
    assert!(seen.iter().all(|request| request.destination == NODE));
}

#[tokio::test(start_paused = true)]
async fn leased_identity() {
    const HOLDER: LeaseHolder = LeaseHolder::Gateway {
        node: NodeId(273_282),
        session: SessionId(4),
    };
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::Catalog(_)) => testing::catalog(gpio::OPERATIONS),
        Request::Operation(_) => WireError::Leased { holder: HOLDER }.into(),
        Request::Node(node::Request::ReleaseLease(_)) => node::Response::LeaseReleased.into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, true);
        assert!(matches!(node.configure_aux_gpio(AuxGpioId(1), AuxGpioMode::DriveLow).await, Err(Error::Leased { holder: HOLDER })));
    }
    let seen = responder.await.unwrap();
    // Dropping the last clone of a handle that called an operation releases its lease.
    assert!(matches!(seen.last().unwrap().request, Request::Node(node::Request::ReleaseLease(_))));
}

#[tokio::test(start_paused = true)]
async fn peripherals_named_in_order() {
    use hyphos::{PeripheralReport, PeripheralState, PeripheralStatus};
    let statuses = [
        PeripheralStatus {
            required: false,
            state: PeripheralState::Ready,
        },
        PeripheralStatus {
            required: true,
            state: PeripheralState::Absent,
        },
    ];
    let report = move |index: u8| PeripheralReport {
        index,
        identifier: ["adafruit.rfm95", "adafruit.motor_featherwing"][usize::from(index)].try_into().unwrap(),
        required: statuses[usize::from(index)].required,
        state: statuses[usize::from(index)].state,
    };
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::Describe(_)) => {
            let mut description = description(false);
            description.peripherals = heapless::Vec::from_slice(&statuses).unwrap();
            node::Response::Description(description).into()
        }
        Request::Node(node::Request::ReadPeripheral(read)) => node::Response::Peripheral(report(read.index)).into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        assert_eq!(node.peripherals().await.unwrap(), [report(0), report(1)]);
    }
    assert_eq!(responder.await.unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn lease_round_trip() {
    let status = LeaseStatus {
        holder: Some(LeaseHolder::Usb),
        duration_ms: 5_000,
        remaining_ms: 5_000,
    };
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::AcquireLease(_) | node::Request::ReadLease(_)) => node::Response::Lease(status).into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        assert_eq!(node.acquire_lease(Some(Duration::from_secs(5))).await.unwrap(), status);
        assert_eq!(node.lease().await.unwrap(), status);
        node.release_lease().await.unwrap();
    }
    let seen = responder.await.unwrap();
    // An explicit release leaves nothing for the drop to release.
    assert_eq!(seen.len(), 3);
    assert!(matches!(seen[0].request, Request::Node(node::Request::AcquireLease(node::AcquireLease { duration_ms: Some(5_000) }))));
    assert!(matches!(seen[2].request, Request::Node(node::Request::ReleaseLease(_))));
}

#[tokio::test(start_paused = true)]
async fn settled_reconciles_polling() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::InvocationStatus(_)) => completed_snapshot().into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, true);
        let snapshot = node.invocation(INVOCATION).settled().await.unwrap();
        assert_eq!(snapshot.state, InvocationState::Completed);
    }
    let seen = responder.await.unwrap();
    assert!(
        !seen.iter().any(|envelope| matches!(envelope.request, Request::Node(node::Request::Poll(_)))),
        "a remote invocation must reconcile from the gateway's cache, not a mesh poll",
    );
}

#[tokio::test(start_paused = true)]
async fn settled_still_invocation() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::Poll(_)) => node::Response::Polled.into(),
        Request::Node(node::Request::InvocationStatus(_)) => completed_snapshot().into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        let snapshot = node.invocation(INVOCATION).settled().await.unwrap();
        assert_eq!(snapshot.state, InvocationState::Completed);
    }
    let seen = responder.await.unwrap();
    assert!(
        seen.iter().any(|envelope| matches!(envelope.request, Request::Node(node::Request::Poll(_)))),
        "a directly attached invocation still polls to drain its local event queue",
    );
}

#[tokio::test(start_paused = true)]
async fn settled_fails_dark() {
    let (connection, device) = testing::connected();
    let start = tokio::time::Instant::now();
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::InvocationStatus(_)) => {
            node::Response::InvocationStatus(testing::snapshot(INVOCATION, InvocationState::Active)).into()
        }
        Request::Gateway(gateway::Request::Nodes(_)) => {
            let elapsed = tokio::time::Instant::now().saturating_duration_since(start);
            gateway::Response::Nodes(roster_page(u16::try_from(elapsed.as_secs()).unwrap_or(u16::MAX))).into()
        }
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, true);
        let result = node.invocation(INVOCATION).settled().await;
        match result {
            Err(Error::NodeUnreachable { node: reported, silent_for_s }) => {
                assert_eq!(reported, NODE);
                assert!(silent_for_s > 12);
            }
            other => panic!("expected Error::NodeUnreachable, got {other:?}"),
        }
    }
    let seen = responder.await.unwrap();
    assert!(
        seen.iter()
            .any(|envelope| matches!(&envelope.request, Request::Gateway(gateway::Request::Nodes(_))) && envelope.destination == NODE),
        "the roster lookup rides the mesh-attached node's own handle and connection -- \
         confirmed answered locally by the coordinator regardless of destination (see \
         `crates/firmware/hyphos-core/src/node/mod.rs`'s envelope-level routing: any `Gateway` \
         request is `brokered` on every destination), not routed through a separate \
         gateway-addressed handle",
    );
}

#[tokio::test(start_paused = true)]
async fn settled_trip_fresh() {
    let (connection, device) = testing::connected();
    let start = tokio::time::Instant::now();
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::InvocationStatus(_)) => {
            let elapsed = tokio::time::Instant::now().saturating_duration_since(start);
            let state = if elapsed >= Duration::from_secs(20) { InvocationState::Completed } else { InvocationState::Active };
            node::Response::InvocationStatus(testing::snapshot(INVOCATION, state)).into()
        }
        Request::Gateway(gateway::Request::Nodes(_)) => gateway::Response::Nodes(roster_page(1)).into(),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, true);
        let snapshot = node.invocation(INVOCATION).settled().await.unwrap();
        assert_eq!(snapshot.state, InvocationState::Completed);
    }
    let seen = responder.await.unwrap();
    let roster_checks = seen.iter().filter(|envelope| matches!(envelope.request, Request::Gateway(gateway::Request::Nodes(_)))).count();
    // A 20s wait against a 5s `ROSTER_SILENCE_CHECK_INTERVAL` checks at
    // ~5s, ~10s, and ~15s -- the invocation completes on the very poll
    // that first observes 20s elapsed, before a fourth check at ~20s
    // would fire. Exact, not a loose lower bound: pins the cadence
    // itself, not just "it happened more than once".
    assert_eq!(
        roster_checks, 3,
        "a 20s wait at a 5s cadence must check the roster exactly 3 times \
         (~5s, ~10s, ~15s), got {roster_checks}"
    );
}

#[tokio::test(start_paused = true)]
async fn settled_never_node() {
    let (connection, device) = testing::connected();
    let start = tokio::time::Instant::now();
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::Poll(_)) => node::Response::Polled.into(),
        Request::Node(node::Request::InvocationStatus(_)) => {
            let elapsed = tokio::time::Instant::now().saturating_duration_since(start);
            let state = if elapsed >= Duration::from_secs(20) { InvocationState::Completed } else { InvocationState::Active };
            node::Response::InvocationStatus(testing::snapshot(INVOCATION, state)).into()
        }
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        let snapshot = node.invocation(INVOCATION).settled().await.unwrap();
        assert_eq!(snapshot.state, InvocationState::Completed);
    }
    responder.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn select_probed_reopening() {
    let winner_id = NodeId(273_282);
    let loser_id = NodeId(566_114);
    let devices = [device(winner_id.0, "Gateway"), device(loser_id.0, "Rotator")];

    let (winner_connection, winner_device) = testing::connected();
    let (loser_connection, _loser_device) = testing::connected();
    let responder = testing::respond(winner_device, |request| match request {
        Request::Node(node::Request::Identify(_)) => node::Response::Identified.into(),
        other => panic!("unexpected request: {other:?}"),
    });
    let probes = vec![
        Some((testing::node(winner_connection, winner_id, false), Some(description(true)))),
        Some((testing::node(loser_connection, loser_id, false), Some(description(false)))),
    ];

    {
        let resolved = testing::select_probed(&devices, probes).await.unwrap();
        assert_eq!(resolved.id(), winner_id);
        // `select_probed` has no way to construct a fresh `Connection`;
        // this round trip only succeeds if the returned handle still
        // carries the exact connection its winning probe opened.
        resolved.identify().await.unwrap();
    }
    let seen = responder.await.unwrap();
    assert_eq!(seen.len(), 1, "the reused connection serves the post-selection request directly");
}

#[tokio::test(start_paused = true)]
async fn select_probed_returning() {
    use tokio::io::AsyncWriteExt;

    let winner_id = NodeId(273_282);
    let loser_id = NodeId(566_114);
    let devices = [device(winner_id.0, "Gateway"), device(loser_id.0, "Rotator")];

    let (winner_connection, _winner_device) = testing::connected();
    let (loser_connection, mut loser_device) = testing::connected();
    let probes = vec![
        Some((testing::node(winner_connection, winner_id, false), Some(description(true)))),
        Some((testing::node(loser_connection, loser_id, false), Some(description(false)))),
    ];

    let resolved = testing::select_probed(&devices, probes).await.unwrap();
    assert_eq!(resolved.id(), winner_id);

    assert!(
        loser_device.write(&[0]).await.is_err(),
        "a write from the fake device's side must fail once the losing candidate's \
         reader task has actually dropped its stream half"
    );
}

#[tokio::test(start_paused = true)]
async fn select_probed_fails() {
    use tokio::io::AsyncWriteExt;

    let first_id = NodeId(273_282);
    let second_id = NodeId(566_114);
    let devices = [device(first_id.0, "Rotator"), device(second_id.0, "Sidecar")];

    let (first_connection, mut first_device) = testing::connected();
    let (second_connection, mut second_device) = testing::connected();
    let probes = vec![
        Some((testing::node(first_connection, first_id, false), Some(description(false)))),
        Some((testing::node(second_connection, second_id, false), Some(description(false)))),
    ];

    assert!(matches!(testing::select_probed(&devices, probes).await, Err(Error::DeviceNotFound)));

    for device in [&mut first_device, &mut second_device] {
        assert!(device.write(&[0]).await.is_err());
    }
}

#[tokio::test(start_paused = true)]
async fn select_probed_opened() {
    use tokio::io::AsyncWriteExt;

    let winner_id = NodeId(273_282);
    let unprobed_id = NodeId(566_114);
    let devices = [device(winner_id.0, "Gateway"), device(unprobed_id.0, "Unresponsive")];

    let (winner_connection, _winner_device) = testing::connected();
    let (unprobed_connection, mut unprobed_device) = testing::connected();
    let probes = vec![
        Some((testing::node(winner_connection, winner_id, false), Some(description(true)))),
        // `None` here is exactly what `NodeHandle::probe` returns for a
        // candidate whose `describe()` failed after a successful open.
        Some((testing::node(unprobed_connection, unprobed_id, false), None)),
    ];

    let resolved = testing::select_probed(&devices, probes).await.unwrap();
    assert_eq!(resolved.id(), winner_id);

    assert!(unprobed_device.write(&[0]).await.is_err(), "the unprobed candidate's connection was left open instead of closed");
}

/* === Tests === */

#[tokio::test(start_paused = true)]
async fn json_operation_reads_descriptor() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::ReadDescriptor(read)) => {
            testing::descriptor("test.json_rotator", hyphos_protocol::testing::motion::OPERATIONS, *read)
        }
        request
            if testing::operation_call::<hyphos_protocol::testing::motion::Stop>(request, hyphos_protocol::testing::motion::OPERATIONS)
                == Some(hyphos_protocol::testing::motion::Stop { lane: CHANNEL }) =>
        {
            testing::completed(INVOCATION, &())
        }
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        let descriptor = node.descriptor().await.unwrap();
        assert_eq!(descriptor.identifier, "test.json_rotator");
        assert_eq!(descriptor.operations.len(), hyphos_protocol::testing::motion::OPERATIONS.len());
        let reply = node.operation("fixture.motion.stop", &serde_json::json!({ "lane": 1 })).await.unwrap();
        assert_eq!(reply, serde_json::Value::Null);
        assert!(matches!(node.operation("fixture.motion.fly", &serde_json::json!({})).await, Err(Error::OperationMissing { .. })));
    }
    let seen = responder.await.unwrap();
    let reads: Vec<_> = seen
        .iter()
        .filter_map(|envelope| match envelope.request {
            Request::Node(node::Request::ReadDescriptor(read)) => Some(read.offset),
            _ => None,
        })
        .collect();
    // One full read, then a single first-window read that the fingerprint cache answers for the unknown operation.
    assert!(reads.len() > 2, "the descriptor spans several windows: {reads:?}");
    assert_eq!(reads.iter().filter(|offset| **offset == 0).count(), 2, "{reads:?}");
}

#[tokio::test(start_paused = true)]
async fn stale_catalog_refreshes_once() {
    let (connection, device) = testing::connected();
    let mut stops = 0;
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::Catalog(_)) => testing::catalog(hyphos_protocol::testing::motion::OPERATIONS),
        request
            if testing::operation_call::<hyphos_protocol::testing::motion::Stop>(request, hyphos_protocol::testing::motion::OPERATIONS)
                .is_some() =>
        {
            stops += 1;
            if stops == 1 { hyphos::Response::Error(WireError::UnknownOperation) } else { testing::completed(INVOCATION, &()) }
        }
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        node.catalog().await.unwrap();
        let invocation =
            node.start::<hyphos_protocol::testing::motion::Stop>(&hyphos_protocol::testing::motion::Stop { lane: CHANNEL }).await.unwrap();
        assert_eq!(invocation.id(), INVOCATION);
        assert_eq!(invocation.settled().await.unwrap().state, InvocationState::Completed);
    }
    let seen = responder.await.unwrap();
    assert_eq!(seen.iter().filter(|envelope| matches!(envelope.request, Request::Node(node::Request::Catalog(_)))).count(), 2);
}

#[tokio::test(start_paused = true)]
async fn reflashed_operation_found() {
    use hyphos_protocol::testing::motion;

    let (connection, device) = testing::connected();
    let mut catalogs = 0;
    let responder = testing::respond(device, move |request| match request {
        Request::Node(node::Request::Catalog(_)) => {
            catalogs += 1;
            testing::catalog(if catalogs == 1 { gpio::OPERATIONS } else { motion::OPERATIONS })
        }
        request if testing::operation_call::<motion::Stop>(request, motion::OPERATIONS).is_some() => testing::completed(INVOCATION, &()),
        other => panic!("unexpected request: {other:?}"),
    });
    {
        let node = testing::node(connection, NODE, false);
        // The first catalog comes straight from the node, so its missing operation is final.
        assert!(matches!(node.call::<motion::Stop>(&motion::Stop { lane: CHANNEL }).await, Err(Error::OperationMissing { .. })));
        // That catalog is now cached; the node was reflashed since, so the host reads it again instead of refusing.
        node.call::<motion::Stop>(&motion::Stop { lane: CHANNEL }).await.unwrap();
    }
    let seen = responder.await.unwrap();
    assert_eq!(seen.iter().filter(|envelope| matches!(envelope.request, Request::Node(node::Request::Catalog(_)))).count(), 2);
}

#[tokio::test(start_paused = true)]
async fn oversized_descriptor_refused() {
    let (connection, device) = testing::connected();
    let responder = testing::respond(device, |request| match request {
        Request::Node(node::Request::ReadDescriptor(_)) => node::Response::Descriptor(hyphos_protocol::descriptor::DescriptorChunk {
            total: u32::MAX,
            bytes: heapless::Vec::from_slice(&[0]).unwrap(),
            ..Default::default()
        })
        .into(),
        other => panic!("unexpected request: {other:?}"),
    });
    assert!(matches!(testing::node(connection, NODE, false).descriptor().await, Err(Error::UnexpectedResponse)));
    assert_eq!(responder.await.unwrap().len(), 1);
}
