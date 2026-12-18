/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The radio side of the link manager: it answers requests addressed to this node, and on a routing node it also
// schedules, sends and retries requests for other nodes, discovers peers, and tracks their invocations.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use defmt::warn;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Instant, Timer};

// Local Imports
use super::{
    Ports, ROUTED_BACKLOG,
    retry::{BACKGROUND, INTERACTIVE, Policy},
    routes::{self, DiscoveryOutcome, FailureOutcome, GatewayCore, Priority, ScheduledRequest},
};
use crate::{
    diagnostics::Diagnostics,
    link::{Error as LinkError, Link, Transceiver},
    node::{LinkEvent, Node, Origin, Submission, node_info, node_summary, services::peers},
    ui::RoundTripWindow,
};
use hyphos_protocol::{
    diagnostics::JournalEvent,
    error::Error,
    gateway,
    mesh::{self, Envelope, Frame, Message},
    node::{self as wire_node, EventId, InvocationState, NodeDescription, NodeId, NodeInfo, RequestId, SessionId},
    wire::{Event, EventPayload, PROTOCOL_VERSION, Request, RequestEnvelope, Response},
};

/* === Constants === */

const MAINTENANCE_INTERVAL_MS: u64 = 30_000;
const INVOCATION_EVENT_POLL_INTERVAL_MS: u64 = 250;
/// How long a routing node listens before it checks for host requests again, which bounds how long one waits for
/// the radio. A window is never cut short mid-SPI, and the `SX127x` finishes a packet whose preamble it already heard.
const ROUTING_RECEIVE_SLICE: Duration = Duration::from_millis(10);
const BROADCAST_REPLY_JITTER_MS: u64 = 500;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy)]
struct ExchangeRoute {
    source: NodeId,
    source_session: SessionId,
    destination: NodeId,
    request_id: RequestId,
}

#[derive(Clone, Copy)]
struct PeerCursor {
    session: SessionId,
    event: EventId,
}

/// The routing state of a node that routes requests for other nodes: its peer roster, outbound priority queue,
/// exchanges and retry policies. Large, so it lives in a `StaticCell` on firmware.
pub struct Routes {
    core: GatewayCore,
    round_trip: RoundTripWindow,
    interactive: Policy,
    background: Policy,
    discovery_request_id: RequestId,
}

/// The radio of a routing node.
pub(super) struct Radio<'a, L: Link> {
    link: Transceiver<L>,
    state: &'a mut Routes,
}

struct BroadcastReply {
    source: NodeId,
    source_session: SessionId,
    description: NodeDescription,
    event: Option<Event>,
    request_id: RequestId,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl PeerCursor {
    const fn new() -> Self {
        Self {
            session: SessionId::UNKNOWN,
            event: EventId(0),
        }
    }
}

impl Routes {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            core: GatewayCore::new(MAINTENANCE_INTERVAL_MS),
            round_trip: RoundTripWindow::new(),
            interactive: INTERACTIVE,
            background: BACKGROUND,
            discovery_request_id: RequestId(1),
        }
    }
}

impl Default for Routes {
    fn default() -> Self {
        Self::new()
    }
}

/// Answers requests addressed to this node, for a node that routes nothing.
pub(super) async fn respond<L: Link, R: Node + 'static>(link: L, ports: Ports<'_, R>) -> ! {
    let mut link = Transceiver::new(link);
    loop {
        // Nothing but a frame interrupts this node, so it listens without the gaps between receive windows, in which a
        // request is lost.
        if let Some(frame) = receive(&mut link, Duration::MAX).await {
            serve(&mut link, ports, frame).await;
        }
    }
}

impl<'a, L: Link> Radio<'a, L> {
    pub(super) fn new(link: L, state: &'a mut Routes) -> Self {
        Self { link: Transceiver::new(link), state }
    }

    pub(super) async fn run<R: Node + 'static>(
        mut self, ports: Ports<'_, R>, routed: &Channel<CriticalSectionRawMutex, RequestEnvelope, ROUTED_BACKLOG>,
    ) -> ! {
        let node = ports.node;
        let gateway = node_info::<R>(node.node_id());
        let gateway_session = node.session_id();
        loop {
            while let Ok(request) = routed.try_receive() {
                self.accept_host_request(&gateway, ports, request).await;
            }
            // The link says when it may next send; until then this node only listens.
            let ready_in = self.link.ready_in();
            let now_ms = Instant::now().as_millis();
            if ready_in == Duration::MIN && self.schedule(&gateway, gateway_session, ports, now_ms).await {
                continue;
            }
            // Short slices keep routed requests from waiting long for the radio; a closing duty-cycle wait shortens one.
            let slice = self.state.core.sweep_receive_ms(now_ms).map_or(ROUTING_RECEIVE_SLICE, Duration::from_millis);
            self.listen(ports, if ready_in == Duration::MIN { slice } else { slice.min(ready_in) }).await;
        }
    }

    /// Runs the next due piece of routing work; `false` when nothing is due.
    async fn schedule<R: Node + 'static>(
        &mut self, gateway: &NodeInfo, gateway_session: SessionId, ports: Ports<'_, R>, now_ms: u64,
    ) -> bool {
        if let Some(scheduled) = self.state.core.take_next(now_ms) {
            self.service_scheduled(gateway, gateway_session, ports, scheduled).await;
            return true;
        }
        if let Some(due) = self.state.core.due_maintenance(now_ms) {
            let priority = if self.state.core.invocations().has_active(due) { Priority::INVOCATION } else { Priority::MAINTENANCE };
            let _ =
                self.state.core.enqueue(ScheduledRequest::new(due, maintenance_request(&self.state.core, due, now_ms), priority, now_ms));
            return true;
        }
        // Reached only with an empty ready queue and no maintenance due, so a broadcast sweep never displaces host or
        // maintenance work; the cadence itself is the core's registry-driven policy.
        if self.state.core.due_discovery(now_ms) {
            let _ = self.state.core.enqueue(ScheduledRequest::new(
                NodeId::BROADCAST,
                Request::Node(wire_node::Request::Describe(wire_node::Describe)),
                Priority::DISCOVERY,
                now_ms,
            ));
            self.state.core.defer_discovery(now_ms);
            return true;
        }
        false
    }

    async fn accept_host_request<R: Node + 'static>(&mut self, gateway: &NodeInfo, ports: Ports<'_, R>, envelope: RequestEnvelope) {
        let reply = envelope.request_id;
        self.state.core.observe_host_request(Instant::now().as_millis());
        // Node paging is gateway semantics beyond forwarding: answer it from
        // the authoritative registry without a radio turn. Roster entries
        // carry capabilities straight from each record's cached
        // `NodeDescription` (protocol v7), so this stays a zero-air read.
        if let Request::Gateway(gateway::Request::Nodes(query)) = &envelope.request {
            let summary = node_summary::<R>(gateway.id);
            let now_ms = Instant::now().as_millis();
            let page = self.state.core.nodes(query.after, &summary, now_ms);
            ports.reply(reply, gateway::Response::Nodes(page).into()).await;
            return;
        }
        // Remote invocation status answered from the local projection when the
        // invocation is known; otherwise ask the node itself.
        if let Request::Node(wire_node::Request::InvocationStatus(query)) = &envelope.request
            && let Some(snapshot) = self.state.core.invocations().status(envelope.destination, query.invocation)
            && snapshot.state.is_terminal()
            // An event reports a completion without its response; the node itself still has it.
            && (snapshot.state != InvocationState::Completed || snapshot.response.is_some())
        {
            ports.reply(reply, wire_node::Response::InvocationStatus(snapshot).into()).await;
            return;
        }

        let destination = envelope.destination;
        let priority = if self.state.core.contains(destination) {
            match &envelope.request {
                Request::Operation(call) => call.admission.priority,
                _ => Priority::INTERACTIVE,
            }
        } else if matches!(envelope.request, Request::Node(wire_node::Request::Describe(_))) {
            Priority::DISCOVERY
        } else {
            ports.reply(reply, Error::NotFound.into()).await;
            return;
        };
        let now_ms = Instant::now().as_millis();
        let scheduled = ScheduledRequest::new(destination, envelope.request, priority, now_ms).with_reply(reply);
        // `enqueue_checked` also refuses a motion admission the invocation
        // cache could not retain in its worst case, *before* the node ever
        // sees the request: forwarding it regardless and only catching a
        // tracking failure after the node has already accepted and started
        // real motion would leave that motion committed but unreachable by
        // id (worst case for `MoveTogether`, which the node accepts as one
        // atomic pair). `observe_invocation_response`'s post-hoc override
        // remains as defense in depth for the gap between this check and
        // the exchange actually completing, when capacity can still move.
        if self.state.core.enqueue_checked(scheduled).is_err() {
            ports.reply(reply, Error::Busy.into()).await;
        }
    }

    async fn service_scheduled<R: Node + 'static>(
        &mut self, gateway: &NodeInfo, gateway_session: SessionId, ports: Ports<'_, R>, scheduled: ScheduledRequest,
    ) {
        let diagnostics = ports.node.diagnostics();
        if !self.state.core.contains(scheduled.node) {
            self.service_discovery(gateway, gateway_session, ports, &scheduled).await;
            return;
        }

        let allocated = self.state.core.allocate_request_id(scheduled.node).ok();
        let acknowledged = self.state.core.acknowledgement(scheduled.node).ok();
        let (Some(request_id), Some((session, event))) = (allocated, acknowledged) else {
            // The registry check above makes this unreachable; still answer,
            // because a dropped reply strands the chassis forward entry.
            if let Some(reply) = scheduled.reply {
                ports.reply(reply, unreachable_error(true).into()).await;
            }
            return;
        };
        let mut cursor = PeerCursor { session, event };
        let route = ExchangeRoute {
            source: gateway.id,
            source_session: gateway_session,
            destination: scheduled.node,
            request_id,
        };
        let started = Instant::now();
        let policy = self.policy(&scheduled, started.as_millis());
        let response = self.exchange(route, scheduled.request.clone(), &mut cursor, policy, diagnostics).await;
        let now_ms = Instant::now().as_millis();
        let _ = self.state.core.mark_served(scheduled.node);
        let Some(response) = response else {
            if self.state.core.observe_failure(scheduled.node, now_ms) == Ok(FailureOutcome::Evicted) {
                diagnostics.record(JournalEvent::NodeEvicted { node: scheduled.node });
            }
            self.schedule_invocation_collection(scheduled.node, now_ms);
            if let Some(reply) = scheduled.reply {
                ports.reply(reply, unreachable_error(true).into()).await;
            }
            return;
        };
        let _ = self.state.core.observe_cursor(scheduled.node, cursor.session, cursor.event, now_ms);
        let _ = self.state.core.observe_answer(scheduled.node, started.elapsed() > INTERACTIVE.response_timeout, now_ms);
        let override_response =
            observe_invocation_response(&mut self.state.core, scheduled.node, &scheduled.request, &response, now_ms, diagnostics);
        self.schedule_invocation_collection(scheduled.node, now_ms);
        self.push_nearby(ports, scheduled.node).await;
        if let Some(stats) = self.state.round_trip.stats() {
            ports.node.observe(LinkEvent::RoundTrip(stats)).await;
        }
        if let Some(reply) = scheduled.reply {
            ports.reply(reply, override_response.unwrap_or(response)).await;
        }
    }

    /// How long to wait for an answer, and how often to ask.
    ///
    /// A node that has spent its airtime holds each answer until it may transmit again, and hears nothing meanwhile, so
    /// asking again sooner only wastes airtime; a lost frame is best asked for again soon. The last answer tells which to
    /// expect. A node that missed its whole last exchange is probably gone: short windows alone keep it from occupying
    /// the radio. Background work goes to idle nodes, which have airtime.
    fn policy(&self, scheduled: &ScheduledRequest, now_ms: u64) -> Policy {
        if scheduled.priority >= Priority::MAINTENANCE {
            return self.state.background;
        }
        let mut policy = self.state.interactive;
        if let Some(record) = self.state.core.node(scheduled.node)
            && record.consecutive_failures == 0
        {
            policy.hold = self.link.longest_answer();
            // Quiet for that long, a node has earned the airtime for any answer.
            let quiet = now_ms.saturating_sub(record.answered_ms) >= policy.hold.as_millis();
            policy.short_attempts = if quiet { 2 } else { u8::from(!record.answered_late) };
        }
        policy
    }

    async fn service_discovery<R: Node + 'static>(
        &mut self, gateway: &NodeInfo, gateway_session: SessionId, ports: Ports<'_, R>, scheduled: &ScheduledRequest,
    ) {
        if scheduled.node == NodeId::BROADCAST {
            self.service_broadcast_discovery(gateway, gateway_session, ports).await;
            return;
        }
        let diagnostics = ports.node.diagnostics();
        let reply = scheduled.reply;
        let request_id = self.state.discovery_request_id;
        let policy = if reply.is_some() { self.state.interactive } else { self.state.background };
        let discovered = self.discover(gateway.id, gateway_session, scheduled.node, request_id, policy, diagnostics).await;
        advance(&mut self.state.discovery_request_id);
        let response = if let Some((description, cursor)) = discovered {
            let discovered_node = description.info.id;
            let now_ms = Instant::now().as_millis();
            if self.state.core.absorb_discovery(description.clone(), cursor.session, cursor.event, request_id, now_ms).is_ok() {
                self.push_nearby(ports, discovered_node).await;
                wire_node::Response::Description(description).into()
            } else {
                Error::Busy.into()
            }
        } else {
            unreachable_error(false).into()
        };
        if let Some(reply) = reply {
            ports.reply(reply, response).await;
        }
    }

    async fn discover(
        &mut self, gateway_id: NodeId, gateway_session: SessionId, destination: NodeId, request_id: RequestId, policy: Policy,
        diagnostics: &Diagnostics,
    ) -> Option<(NodeDescription, PeerCursor)> {
        let mut cursor = PeerCursor::new();
        let request = Request::Node(wire_node::Request::Describe(wire_node::Describe));
        let route = ExchangeRoute {
            source: gateway_id,
            source_session: gateway_session,
            destination,
            request_id,
        };
        let response = self.exchange(route, request, &mut cursor, policy, diagnostics).await?;
        discovered_description(destination, response).map(|description| (description, cursor))
    }

    async fn service_broadcast_discovery<R: Node + 'static>(
        &mut self, gateway: &NodeInfo, gateway_session: SessionId, ports: Ports<'_, R>,
    ) {
        let diagnostics = ports.node.diagnostics();
        let request_id = self.state.discovery_request_id;
        advance(&mut self.state.discovery_request_id);
        let packet = Envelope {
            version: PROTOCOL_VERSION,
            source: gateway.id,
            session: gateway_session,
            destination: NodeId::BROADCAST,
            request_id,
            message: Message::Request {
                request: Request::Node(wire_node::Request::Describe(wire_node::Describe)),
                acknowledged_session: SessionId::UNKNOWN,
                acknowledged_event: EventId(0),
            },
        };
        if self.transmit(&packet, diagnostics).await.is_err() {
            return;
        }
        self.state.core.begin_sweep(request_id, Instant::now().as_millis());
    }

    /// Listens for one slice: answers to the open sweep enroll their nodes, requests are served.
    async fn listen<R: Node + 'static>(&mut self, ports: Ports<'_, R>, slice: Duration) {
        let Some(frame) = receive(&mut self.link, slice).await else {
            return;
        };
        let incoming = match frame {
            Frame::Envelope(incoming) if matches!(incoming.message, Message::Response { .. }) => incoming,
            request => return serve(&mut self.link, ports, request).await,
        };
        let now_ms = Instant::now().as_millis();
        if incoming.destination != ports.node.node_id()
            || !incoming.is_supported()
            || !self.state.core.collects(incoming.request_id, now_ms)
        {
            return;
        }
        let source = incoming.source;
        let Message::Response { response, event } = incoming.message else {
            return;
        };
        let Some(description) = discovered_description(source, response) else {
            return;
        };
        let reply = BroadcastReply {
            source,
            source_session: incoming.session,
            description,
            event,
            request_id: incoming.request_id,
        };
        if absorb_broadcast_response(&mut self.state.core, reply, ports.node.diagnostics(), now_ms).is_ok() {
            self.push_nearby(ports, source).await;
        }
    }

    /// Sends one request frame and journals its timing.
    async fn transmit(&mut self, packet: &Envelope, diagnostics: &Diagnostics) -> Result<(), LinkError> {
        self.link.send(packet).await?;
        let timing = self.link.last_send_timing();
        diagnostics.record(JournalEvent::MeshTransmit {
            peer: packet.destination,
            request_id: packet.request_id,
            turnaround_ms: timing.turnaround_ms,
            preparation_ms: timing.preparation_ms,
            transmit_ms: timing.transmit_ms,
        });
        Ok(())
    }

    /// Sends one request to one node and waits for its answer, retrying as `policy` allows.
    async fn exchange(
        &mut self, route: ExchangeRoute, request: Request, cursor: &mut PeerCursor, policy: Policy, diagnostics: &Diagnostics,
    ) -> Option<Response> {
        let started = Instant::now();
        let packet = Envelope {
            version: PROTOCOL_VERSION,
            source: route.source,
            session: route.source_session,
            destination: route.destination,
            request_id: route.request_id,
            message: Message::Request {
                request,
                acknowledged_session: cursor.session,
                acknowledged_event: cursor.event,
            },
        };

        for attempt in 0..policy.attempts {
            if attempt > 0 {
                diagnostics.record(JournalEvent::RequestRetried {
                    peer: route.destination,
                    request_id: route.request_id,
                    retry: attempt,
                });
                Timer::after(policy.retry_interval).await;
            }
            if self.transmit(&packet, diagnostics).await.is_err() {
                continue;
            }
            let deadline = Instant::now() + policy.window(attempt);
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining == Duration::MIN {
                    break;
                }
                // A failed receive ends this attempt, not the retries after it.
                let Ok(incoming) = self.link.receive_timeout(remaining).await else {
                    break;
                };
                if incoming.destination != route.source
                    || !incoming.is_supported()
                    || incoming.source != route.destination
                    || incoming.request_id != route.request_id
                {
                    continue;
                }
                if let Message::Response { response, event } = incoming.message {
                    let duration_ms = started.elapsed().as_millis();
                    diagnostics.record(JournalEvent::MeshRoundTrip {
                        peer: incoming.source,
                        request_id: route.request_id,
                        duration_ms: u32::try_from(duration_ms).unwrap_or(u32::MAX),
                    });
                    self.state.round_trip.record(u32::try_from(duration_ms).unwrap_or(u32::MAX));
                    observe_event(&mut self.state.core, cursor, incoming.source, incoming.session, incoming.request_id, event, diagnostics);
                    return Some(response);
                }
            }
        }
        None
    }

    fn schedule_invocation_collection(&mut self, node: NodeId, now_ms: u64) {
        if self.state.core.invocations().has_active(node) {
            let _ = self.state.core.bring_maintenance_forward(node, now_ms.saturating_add(INVOCATION_EVENT_POLL_INTERVAL_MS));
        }
    }

    async fn push_nearby<R: Node + 'static>(&self, ports: Ports<'_, R>, id: NodeId) {
        let Some(record) = self.state.core.node(id) else {
            return;
        };
        ports
            .node
            .observe(LinkEvent::Nearby(peers::Record {
                id,
                identifier: record.description.info.identifier.clone(),
                label: record.description.label.clone(),
                last_seen_ms: record.last_seen_ms,
            }))
            .await;
    }
}

/* === Public Functions === */

/* === Private Functions === */

/// The frame heard within `slice`, if any; a failing radio pauses instead of spinning. The link itself logs why it
/// failed.
async fn receive<L: Link>(link: &mut Transceiver<L>, slice: Duration) -> Option<Frame> {
    match link.receive_frame_timeout(slice).await {
        Ok(frame) => return Some(frame),
        Err(LinkError::Timeout) => {}
        Err(_) => Timer::after_millis(100).await,
    }
    None
}

/// Answers one frame heard on the radio: a request for this node, or one it cannot serve.
async fn serve<L: Link, R: Node + 'static>(link: &mut Transceiver<L>, ports: Ports<'_, R>, frame: Frame) {
    let node = ports.node;
    let node_id = node.node_id();
    let session_id = node.session_id();
    match frame {
        Frame::Rejected { header, error } => {
            // The Frozen Header Names The Sender And Request, So A Request This Firmware Cannot Serve
            // (Another Wire Version Or An Unknown Command) Still Gets A Clean Answer.
            if !header.source.is_device() || header.destination != node_id {
                return;
            }
            let outgoing = Envelope {
                version: PROTOCOL_VERSION,
                source: node_id,
                session: session_id,
                destination: header.source,
                request_id: header.request_id,
                message: Message::Response { response: error.into(), event: None },
            };
            if link.send(&outgoing).await.is_err() {
                warn!("radio rejection failed");
            }
        }
        Frame::Envelope(incoming) => {
            let Message::Request {
                request,
                acknowledged_session,
                acknowledged_event,
            } = incoming.message
            else {
                return;
            };
            // A node answers a broadcast Describe unconditionally; the asking gateway's collection window absorbs
            // a reply from a node it already knows.
            let broadcast = incoming.destination == NodeId::BROADCAST && matches!(request, Request::Node(wire_node::Request::Describe(_)));
            if !incoming.source.is_device() || (incoming.destination != node_id && !broadcast) {
                return;
            }
            if broadcast {
                // Every node hears the same broadcast at the same instant; wait a decorrelated slot before
                // answering so a batch powered together doesn't transmit its replies on top of each other.
                Timer::after(broadcast_reply_delay(node_id, session_id, incoming.request_id)).await;
            }
            // A journal read that wrote entries of its own would never catch up with them.
            let journaled = !matches!(request, Request::Node(wire_node::Request::ReadJournal(_)));
            if journaled {
                node.diagnostics().record(JournalEvent::MeshRequestReceived {
                    peer: incoming.source,
                    request_id: incoming.request_id,
                });
            }
            node.submit(Submission {
                origin: Origin::Lora {
                    peer: incoming.source,
                    session: incoming.session,
                    acknowledged_session,
                    acknowledged_event,
                    broadcast,
                },
                version: incoming.version,
                request_id: incoming.request_id,
                destination: incoming.destination,
                request,
            })
            .await;
            // The runtime answers radio requests one at a time, in order.
            let reply = ports.replies.receive().await;
            let mut outgoing = Envelope {
                version: PROTOCOL_VERSION,
                source: node_id,
                session: session_id,
                destination: incoming.source,
                request_id: reply.request_id,
                message: Message::Response {
                    response: reply.response,
                    event: reply.event,
                },
            };
            shed_oversized_event(&mut outgoing);
            if link.send(&outgoing).await.is_err() {
                warn!("radio response failed");
                return;
            }
            if journaled {
                node.diagnostics().record(JournalEvent::MeshResponseSent {
                    peer: outgoing.destination,
                    request_id: outgoing.request_id,
                });
            }
        }
    }
}

const fn unreachable_error(registered: bool) -> Error {
    if registered { Error::Unavailable } else { Error::NotFound }
}

fn discovered_description(source: NodeId, response: Response) -> Option<NodeDescription> {
    match response {
        Response::Node(wire_node::Response::Description(description)) if description.info.id == source && source.is_device() => {
            Some(description)
        }
        _ => None,
    }
}

fn observe_event(
    core: &mut GatewayCore, cursor: &mut PeerCursor, source: NodeId, source_session: SessionId, request_id: RequestId,
    event: Option<Event>, diagnostics: &Diagnostics,
) {
    if source_session != cursor.session {
        core.invocations_mut().clear_node(source);
        cursor.session = source_session;
        cursor.event = EventId(0);
    }
    let Some(event) = event else {
        return;
    };
    if event.id.0 <= cursor.event.0 {
        return;
    }
    cursor.event = event.id;
    diagnostics.record(JournalEvent::EventReturned {
        peer: source,
        request_id,
        event: event.id,
        kind: event.payload.kind(),
    });
    observe_invocation_event(core, source, &event, Instant::now().as_millis());
}

fn absorb_broadcast_response(
    core: &mut GatewayCore, reply: BroadcastReply, diagnostics: &Diagnostics, now_ms: u64,
) -> Result<DiscoveryOutcome, routes::Error> {
    let BroadcastReply {
        source,
        source_session,
        description,
        event,
        request_id,
    } = reply;
    if core.contains(source) {
        return core.absorb_discovery(description, source_session, EventId(0), request_id, now_ms);
    }
    let mut cursor = PeerCursor::new();
    observe_event(core, &mut cursor, source, source_session, request_id, event, diagnostics);
    core.absorb_discovery(description, cursor.session, cursor.event, request_id, now_ms)
}

fn maintenance_request(core: &GatewayCore, node: NodeId, now_ms: u64) -> Request {
    core.invocations().stale_active(node, now_ms).map_or(Request::Node(wire_node::Request::Status(wire_node::Status)), |invocation| {
        Request::Node(wire_node::Request::InvocationStatus(wire_node::InvocationStatus { invocation }))
    })
}

fn observe_invocation_response(
    core: &mut GatewayCore, node: NodeId, request: &Request, response: &Response, now_ms: u64, diagnostics: &Diagnostics,
) -> Option<Response> {
    let invocations = core.invocations_mut();
    match (request, response) {
        // Every operation call is one invocation; one still running is tracked so its status reads stay off the air,
        // and a settled one already answered its host.
        (Request::Operation(_), Response::Operation(status)) if !status.is_settled() => {
            if invocations.accepted(node, status.clone(), now_ms).is_ok() {
                None
            } else {
                diagnostics.record(JournalEvent::InvocationCacheSaturated { node, invocation: status.id });
                Some(Error::Busy.into())
            }
        }
        (Request::Node(wire_node::Request::CancelInvocation(_)), Response::Node(wire_node::Response::InvocationCancelled(status)))
        | (Request::Node(wire_node::Request::InvocationStatus(_)), Response::Node(wire_node::Response::InvocationStatus(status))) => {
            // Already-real information from the node itself (its true
            // current state), forwarded unchanged either way: whether the
            // cache can retain it only affects whether the *next* poll is a
            // free cache hit or another live exchange, never the honesty of
            // this answer.
            invocations.observe(node, status.clone(), now_ms);
            None
        }
        // A reconciliation query (see `maintenance_request`) found the node
        // no longer remembers the invocation at all: its own bounded history
        // has rotated past it, almost always because it finished long
        // enough ago that this gateway's projection fell behind truth. This
        // is not "never existed" — the gateway itself accepted it — so it
        // must never surface as `NotFound` to a host still waiting on it
        // (reserved for invocations that were never accepted, or a node that
        // left the registry). `Failed` is the honest mapping: the true
        // outcome is now unknowable, so the host gets an actionable
        // `InvocationFailed` rather than either hanging on a stale `Active`
        // forever or receiving a misleading raw `NotFound`. A genuine
        // session change (the node actually rebooted) already cleared this
        // node's whole projection earlier in the same exchange
        // (`observe_event`'s `clear_node`), so `invocations.status` finding
        // nothing here means exactly "not tracked" and this is a no-op —
        // including the case this same fix closes off going forward: an
        // admission the cache never retained in the first place no longer
        // reaches a host as a real-looking `Accepted`, so it can no longer
        // leave a host still waiting on an id only this arm could recover.
        (Request::Node(wire_node::Request::InvocationStatus(query)), Response::Error(Error::NotFound)) => {
            if invocations.status(node, query.invocation).is_some() {
                invocations.terminal(node, query.invocation, InvocationState::Failed, now_ms);
            }
            None
        }
        _ => None,
    }
}

fn observe_invocation_event(core: &mut GatewayCore, node: NodeId, event: &Event, now_ms: u64) {
    // Node Events Are Opaque Here, And A Kind From Newer Firmware Names No Invocation This Gateway Tracks; Either
    // Way The Cursor Still Advances.
    let EventPayload::Invocation(update) = &event.payload else {
        return;
    };
    if update.state.is_terminal() {
        core.invocations_mut().terminal(node, update.invocation, update.state, now_ms);
    }
}

fn broadcast_reply_delay(node_id: NodeId, session_id: SessionId, request_id: RequestId) -> Duration {
    let mut mixed = u64::from(node_id.0).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ u64::from(session_id.0).wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ u64::from(request_id.0).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 33;
    mixed = mixed.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    mixed ^= mixed >> 33;
    Duration::from_millis(mixed % (BROADCAST_REPLY_JITTER_MS + 1))
}

fn shed_oversized_event(outgoing: &mut Envelope) {
    let mut probe = [0; mesh::MAX_PACKET_SIZE];
    if mesh::encode(outgoing, &mut probe).is_ok() {
        return;
    }
    if let Message::Response { event, .. } = &mut outgoing.message {
        *event = None;
    }
}

fn advance(request_id: &mut RequestId) {
    request_id.0 = request_id.0.wrapping_add(1).max(1);
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::node::{InvocationId, InvocationSnapshot, LaneId, RUNTIME_VERSION};

    use super::*;
    use crate::link::manager::routes::MAX_TRACKED_INVOCATIONS;
    use crate::testing::motion_request;
    use hyphos_protocol::{node::LaneSet, testing::motion};

    fn active(invocation: InvocationId) -> InvocationSnapshot {
        InvocationSnapshot::active(invocation, 0x40, LaneSet::one(LaneId(0)))
    }

    #[test]
    fn failed_exchange_retryable() {
        assert_eq!(unreachable_error(true), Error::Unavailable);
        assert_eq!(unreachable_error(false), Error::NotFound);
    }

    fn describe(id: u32) -> NodeDescription {
        NodeDescription {
            info: NodeInfo {
                identifier: hyphos_protocol::nodes::node_identifier("hyphos.sidecar").unwrap(),
                id: NodeId(id),
                firmware: RUNTIME_VERSION,
            },

            label: "Sidecar".try_into().unwrap(),

            peripherals: heapless::Vec::new(),

            operations: hyphos_protocol::operation::OperationSet::EMPTY,
        }
    }

    #[test]
    fn broadcast_reply_invocations() {
        let node = NodeId(566_114);
        let diagnostics = Diagnostics::new();
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        core.observe_cursor(node, SessionId(42), EventId(7), 0).unwrap();
        core.invocations_mut().accepted(node, active(InvocationId(1)), 0).unwrap();

        // Exactly what one broadcast sweep's collection window does for
        // every response it hears: `service_broadcast_discovery` calling
        // `absorb_broadcast_response` with this node's real, unchanged
        // session and no piggybacked capability event.
        let outcome = absorb_broadcast_response(
            &mut core,
            BroadcastReply {
                source: node,
                source_session: SessionId(42),
                description: describe(node.0),
                event: None,
                request_id: RequestId(9),
            },
            &diagnostics,
            2_000,
        )
        .unwrap();

        assert_eq!(outcome, DiscoveryOutcome::LivenessRefreshed);
        assert_eq!(
            core.acknowledgement(node).unwrap(),
            (SessionId(42), EventId(7)),
            "the event cursor must be untouched by a broadcast echo"
        );
        assert!(
            core.invocations().status(node, InvocationId(1)).is_some(),
            "a broadcast echo from an already-registered node must not clear its tracked invocations"
        );
        assert!(core.invocations().has_active(node));
    }

    #[test]
    fn discovery_accepts_devices() {
        let source = NodeId(123_456);
        let description = NodeDescription {
            info: NodeInfo {
                identifier: hyphos_protocol::nodes::node_identifier("hyphos.sidecar").unwrap(),
                id: source,
                firmware: RUNTIME_VERSION,
            },

            label: "Sidecar".try_into().unwrap(),

            peripherals: heapless::Vec::new(),

            operations: hyphos_protocol::operation::OperationSet::EMPTY,
        };

        assert_eq!(
            discovered_description(source, Response::Node(wire_node::Response::Description(description.clone())),),
            Some(description.clone())
        );
        assert_eq!(discovered_description(NodeId(654_321), Response::Node(wire_node::Response::Description(description)),), None);
    }

    #[test]
    fn stalled_invocation_cadence() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        core.invocations_mut().accepted(node, active(invocation), 0).unwrap();

        let mut now_ms = 0;
        let mut reconciled = false;
        for _ in 0..40 {
            // The real drain cadence: one invocation-collection exchange
            // every INVOCATION_EVENT_POLL_INTERVAL_MS. The completion event
            // itself never arrives at any of these ticks -- it was lost at
            // the node, permanently, before this simulation even starts.
            now_ms += INVOCATION_EVENT_POLL_INTERVAL_MS;
            match maintenance_request(&core, node, now_ms) {
                Request::Node(wire_node::Request::InvocationStatus(query)) => {
                    // The on-air exchange succeeds and the node reports its
                    // true, already-completed state -- exactly what
                    // `observe_invocation_response`'s `InvocationStatus`
                    // branch applies for a real reconciliation response.
                    core.invocations_mut().accepted(node, active(query.invocation), now_ms).unwrap();
                    core.invocations_mut().terminal(node, query.invocation, InvocationState::Completed, now_ms);
                    reconciled = true;
                    break;
                }
                Request::Node(wire_node::Request::Status(_)) => {
                    // A plain dynamic-status poll carries no invocation
                    // information at all: it cannot, by itself, ever
                    // resolve this invocation without the lost event.
                }
                other => panic!("unexpected maintenance request: {other:?}"),
            }
        }

        assert!(reconciled, "the invocation must reconcile within a bounded number of collection ticks");
        assert_eq!(core.invocations().status(node, invocation).unwrap().state, InvocationState::Completed);
        assert!(!core.invocations().has_active(node));
    }

    #[test]
    fn reconciliation_notfound_notfound() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        core.invocations_mut().accepted(node, active(invocation), 0).unwrap();
        let diagnostics = Diagnostics::new();

        let override_response = observe_invocation_response(
            &mut core,
            node,
            &Request::Node(wire_node::Request::InvocationStatus(wire_node::InvocationStatus { invocation })),
            &Response::Error(Error::NotFound),
            2_000,
            &diagnostics,
        );
        assert_eq!(override_response, None, "the reconciliation remap only updates the cache; nothing new is sent to a host here");

        // The host-visible outcome must never be a raw NotFound for an
        // invocation the gateway itself accepted: the cache still holds it,
        // so the host's next cache read is answered from here, not
        // forwarded to the node (where it would hit the same NotFound).
        let snapshot =
            core.invocations().status(node, invocation).expect("a gateway-accepted invocation must stay resolvable from the cache");
        assert_eq!(snapshot.state, InvocationState::Failed, "an unknowable outcome must resolve to an actionable terminal state");
        assert!(!core.invocations().has_active(node));
    }

    #[test]
    fn accepting_stop_channel() {
        let node = NodeId(566_114);
        let channel = LaneId(2);
        let unrelated_invocation = InvocationId(294);
        let stop_invocation = InvocationId(300);
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        let diagnostics = Diagnostics::new();

        // The retried admission's acceptance, tracked normally: this
        // invocation has nothing to do with the stop that follows.
        core.invocations_mut().accepted(node, active(unrelated_invocation), 207_000).unwrap();

        // A `Stop` on the same channel is accepted -- for its own,
        // different invocation. Nothing about this exchange names
        // `unrelated_invocation`.
        let response = observe_invocation_response(
            &mut core,
            node,
            &motion_request::<motion::Stop>(&motion::Stop { lane: channel }),
            &Response::from(InvocationSnapshot::active(stop_invocation, 0x43, LaneSet::one(channel))),
            207_200,
            &diagnostics,
        );
        assert_eq!(response, None, "the stop's own admission has room; nothing overrides it");

        // A client-style read of the unrelated invocation, taken right
        // after the stop was accepted, must still see it running -- not a
        // same-instant guess that it stopped too.
        assert_eq!(
            core.invocations().status(node, unrelated_invocation).unwrap().state,
            InvocationState::Active,
            "accepting a stop for a different invocation must not disturb this one"
        );

        // The node's own authoritative completion arrives, exactly as the
        // soak's journal recorded it (normal PositionReached, no Stop ever
        // reaching this channel's motor).
        observe_invocation_event(
            &mut core,
            node,
            &Event {
                id: EventId(1),
                payload: EventPayload::Invocation(hyphos_protocol::wire::InvocationEvent {
                    invocation: unrelated_invocation,
                    state: InvocationState::Completed,
                }),
            },
            207_475,
        );
        assert_eq!(
            core.invocations().status(node, unrelated_invocation).unwrap().state,
            InvocationState::Completed,
            "the node's own completion is authoritative and must be observable"
        );
    }

    #[test]
    fn move_relative_admission() {
        let node = NodeId(566_114);
        let channel = LaneId(1);
        let invocation = InvocationId(1);
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        let diagnostics = Diagnostics::new();

        let response = observe_invocation_response(
            &mut core,
            node,
            &motion_request::<motion::MoveRelative>(&motion::MoveRelative {
                lane: channel,
                delta: motion::Delta::Rotational { microdegrees: 0 },
                settings: motion::Settings::default(),
            }),
            &Response::from(InvocationSnapshot::active(invocation, 0x43, LaneSet::one(channel))),
            1_000,
            &diagnostics,
        );
        assert_eq!(response, None, "the cache has room; nothing overrides it");

        assert_eq!(
            core.invocations().status(node, invocation),
            Some(InvocationSnapshot::active(invocation, 0x43, LaneSet::one(channel))),
            "a MoveRelative acceptance must populate the cache exactly like MoveTo/SetHome/Stop, \
             so the next status read is a cache hit instead of a live exchange"
        );
    }

    #[test]
    fn saturated_invocation_untracked() {
        let node = NodeId(566_114);
        let channel = LaneId(1);
        let mut core = GatewayCore::new(30_000);
        core.register(describe(node.0), 0).unwrap();
        let diagnostics = Diagnostics::new();

        // Saturate every tracked-invocation slot with a still-active entry,
        // so the cache has no free slot and no terminal entry to evict.
        for id in 1..=u32::try_from(MAX_TRACKED_INVOCATIONS).unwrap() {
            core.invocations_mut().accepted(node, active(InvocationId(id)), 0).unwrap();
        }

        let new_invocation = InvocationId(u32::try_from(MAX_TRACKED_INVOCATIONS).unwrap() + 1);
        let response = observe_invocation_response(
            &mut core,
            node,
            &motion_request::<motion::MoveTo>(&motion::MoveTo {
                lane: channel,
                target: motion::Target::Rotational { microdegrees: 0 },
                settings: motion::Settings::default(),
            }),
            &Response::from(InvocationSnapshot::active(new_invocation, 0x43, LaneSet::one(channel))),
            1_000,
            &diagnostics,
        );

        assert_eq!(response, Some(Error::Busy.into()), "a host must never be handed an invocation id the saturated cache could not track");
        assert!(core.invocations().status(node, new_invocation).is_none(), "the untracked invocation must not appear in the cache at all");
    }
}

#[cfg(test)]
mod responder_tests {
    use super::*;

    #[test]
    fn fitting_event_unchanged() {
        let mut outgoing = envelope_with_event(hyphos_protocol::testing::motion::Timing::default());
        shed_oversized_event(&mut outgoing);
        let Message::Response { event, .. } = &outgoing.message else {
            unreachable!();
        };
        assert!(event.is_some());
    }

    #[test]
    fn oversized_pair_response() {
        let wide = hyphos_protocol::testing::motion::Timing {
            duration_ms: u32::MAX,
            steps: u32::MAX,
            delayed_steps: u32::MAX,
            maximum_lateness_us: u32::MAX,
            delayed_100_to_250_us: u32::MAX,
            delayed_250_to_500_us: u32::MAX,
            delayed_500_to_1000_us: u32::MAX,
            delayed_over_1000_us: u32::MAX,
            maximum_consecutive_delayed_steps: u32::MAX,
            schedule_rebases: u32::MAX,
            maximum_output_queue_us: u32::MAX,
            maximum_i2c_update_us: u32::MAX,
        };
        let mut outgoing = envelope_with_event(wide);
        let mut probe = [0; mesh::MAX_PACKET_SIZE];
        assert!(mesh::encode(&outgoing, &mut probe).is_err());
        shed_oversized_event(&mut outgoing);
        let Message::Response { event, .. } = &outgoing.message else {
            unreachable!();
        };
        assert!(event.is_none());
        assert!(mesh::encode(&outgoing, &mut probe).is_ok());
    }

    fn envelope_with_event(timing: hyphos_protocol::testing::motion::Timing) -> Envelope {
        use hyphos_protocol::contract::{NodeEvent, OPERATION_BASE};
        use hyphos_protocol::node::{AuxGpioMode, EventId, InvocationId, LaneId, NodeInfo, NodeStatus, RUNTIME_VERSION, RequestId};
        use hyphos_protocol::testing::motion::{Event as MotionEvent, Target};
        use hyphos_protocol::wire::{Event, EventPayload, Response};
        let status = NodeStatus {
            info: NodeInfo {
                identifier: hyphos_protocol::nodes::node_identifier("hyphos.sidecar").unwrap(),
                id: NodeId(566_114),
                firmware: RUNTIME_VERSION,
            },
            auxiliary_gpio: [AuxGpioMode::HighImpedance; 4],
            auxiliary_gpio_access: [hyphos_protocol::node::AuxGpioAccess::NotAllocated; 4],
        };
        Envelope {
            version: PROTOCOL_VERSION,
            source: NodeId(566_114),
            session: SessionId(273),
            destination: NodeId(273_282),
            request_id: RequestId(63),
            message: Message::Response {
                response: Response::Node(wire_node::Response::Status(status)),
                event: Some(Event {
                    id: EventId(63),
                    payload: EventPayload::Node(
                        NodeEvent::new(
                            OPERATION_BASE,
                            &MotionEvent::PositionReached {
                                lane: LaneId(2),
                                invocation: InvocationId(63),
                                requested: Target::Rotational { microdegrees: -45_000_000 },
                                actual: Target::Rotational { microdegrees: -45_000_000 },
                                timing,
                            },
                        )
                        .unwrap(),
                    ),
                }),
            },
        }
    }

    #[test]
    fn delay_stays_window() {
        for node in [0_u32, 1, 42, 566_114, u32::MAX] {
            for session in [1_u16, 2, 42, u16::MAX] {
                for request in [0_u32, 1, 42, u32::MAX] {
                    let delay = broadcast_reply_delay(NodeId(node), SessionId(session), RequestId(request));
                    assert!(delay <= Duration::from_millis(BROADCAST_REPLY_JITTER_MS));
                }
            }
        }
    }

    #[test]
    fn delay_deterministic_sweep() {
        let node = NodeId(566_114);
        let session = SessionId(273);
        let request = RequestId(9);
        assert_eq!(broadcast_reply_delay(node, session, request), broadcast_reply_delay(node, session, request));
    }

    #[test]
    fn different_nodes_window() {
        let session = SessionId(42);
        let request = RequestId(7);
        let first = broadcast_reply_delay(NodeId(100_001), session, request);
        let differs =
            [100_002_u32, 100_003, 100_004, 100_005].into_iter().any(|id| broadcast_reply_delay(NodeId(id), session, request) != first);
        assert!(differs, "sequential node ids all landed in the same slot");
    }

    #[test]
    fn reboot_changes_node() {
        let node = NodeId(100_001);
        let request = RequestId(3);
        let first = broadcast_reply_delay(node, SessionId(1), request);
        let differs = (2_u16..=9).any(|session| broadcast_reply_delay(node, SessionId(session), request) != first);
        assert!(differs, "every boot session landed in the same slot");
    }

    #[test]
    fn colliding_boot_sweeps() {
        // A small LoRa frame's airtime at SF7/BW250 is roughly 23-31ms (see
        // `mesh::coordinator::core::DISCOVERY_COLLECTION_WINDOW_MS`'s doc
        // comment, coordinator/core.rs:44-45); two replies land on top of
        // each other on the shared half-duplex link when their slots fall
        // within that span.
        const AIRTIME_MS: u64 = 31;
        // Bench-observed pairing from the live collision incident. Session
        // ids start at 1 -- `SessionId::UNKNOWN` (0) is a reserved sidecar
        // no real boot ever draws (see `session_id()` in the board crate,
        // which loops until it draws a nonzero value).
        let node_a = NodeId(566_114);
        let node_b = NodeId(471_810);
        let session_a = SessionId(1);

        // `RequestId(0)` is bit-identical to the pre-fix, two-input scheme:
        // XOR-ing in a zero-valued mix term changes nothing. So searching at
        // a fixed `RequestId(0)` is searching for a collision under the old
        // scheme -- the exact bench failure mode, where node id and session
        // id are both frozen for the boot and nothing else ever changes the
        // slot.
        let old_scheme = |node: NodeId, session: SessionId| broadcast_reply_delay(node, session, RequestId(0)).as_millis();
        let slot_a = old_scheme(node_a, session_a);
        let session_b = (1..=u16::MAX)
            .map(SessionId)
            .find(|&session_b| slot_a.abs_diff(old_scheme(node_b, session_b)) <= AIRTIME_MS)
            .expect("no colliding session id found for node_b across the u16 space");

        // Under the old scheme this pairing would collide on every single
        // sweep, forever, exactly as it did on the bench. With the fix,
        // consecutive sweeps re-roll from the request id, so the pairing
        // must not stay collided across every one of a handful of sweeps.
        let collides_every_sweep = (0_u32..8).all(|request| {
            let slot_a = broadcast_reply_delay(node_a, session_a, RequestId(request)).as_millis();
            let slot_b = broadcast_reply_delay(node_b, session_b, RequestId(request)).as_millis();
            slot_a.abs_diff(slot_b) <= AIRTIME_MS
        });
        assert!(
            !collides_every_sweep,
            "boot pairing (session_a {session_a:?}, session_b {session_b:?}) stayed collided \
             across every sweep"
        );
    }
}
