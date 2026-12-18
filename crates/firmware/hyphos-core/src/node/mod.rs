/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The one dispatcher family every Hyphos node runs.

/* === Modules === */

mod context;
pub mod definition;
pub mod invocations;
pub mod lease;
pub mod services;
pub mod storage;
#[cfg(feature = "std")]
pub mod testing;

/* === Re-Exports === */

pub use context::{Context, InvalidDocument, Origin};
pub use definition::{Handle, MAX_STATUS_ROWS, Node, Operations, StatusRow, StatusRows, StatusValue};
pub use invocations::{MAX_QUEUED, MAX_RECORDS, WORKERS};
pub use lease::{LEASE_DURATION_MS, Lease, LeaseEnd};

/* === Imports === */

// Standard Library Imports
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicBool, Ordering},
};

// Third Party Imports
use embassy_futures::{
    join::{join, join_array},
    select::{Either3, select3},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Instant, Ticker};

// Local Imports
use self::{
    context::ConfigCell,
    invocations::{Call, First, Invocations},
    lease::Admission,
    services::{
        EventManager,
        events::Events,
        peers::{self, Peers},
        replay::{Cache as ReplayCache, Lookup as ReplayLookup},
    },
    storage::Storage,
};
use crate::{
    boot::BootReport,
    diagnostics::Diagnostics,
    identity::Identity,
    platform::Platform,
    ui::{self, LocalPage, NearbyPage, RequestActivity, RoundTripStats, Snapshot},
};
use hyphos_protocol::{
    contract::OperationCall,
    descriptor::{DESCRIPTOR_CHUNK, Descriptor, MESH_DESCRIPTOR_CHUNK},
    diagnostics::JournalEvent,
    error::Error,
    gateway,
    node::{self as wire_node, NodeDescription, NodeId, NodeInfo, NodeStatus, NodeSummary, RUNTIME_VERSION, RequestId, SessionId},
    nodes,
    operation::{OperationRequest, OperationSet},
    peripheral::{MAX_PERIPHERALS, PeripheralStatus},
    wire::{self, Event, EventPayload, InvocationEvent, PROTOCOL_VERSION, Response},
};

/* === Constants === */

// Runtime Operations The Runtime Answers For Every Node; The Node's Own Operations Are Listed By `node.catalog`.
const RUNTIME_OPERATIONS: OperationSet = OperationSet::EMPTY
    .with(wire_node::Describe::OPERATION)
    .with(wire_node::Status::OPERATION)
    .with(wire_node::Identify::OPERATION)
    .with(wire_node::ReadDiagnostics::OPERATION)
    .with(wire_node::ReadJournal::OPERATION)
    .with(wire_node::InvocationStatus::OPERATION)
    .with(wire_node::CancelInvocation::OPERATION)
    .with(wire_node::Restart::OPERATION)
    .with(wire_node::Poll::OPERATION)
    .with(wire_node::Catalog::OPERATION)
    .with(wire_node::ReadLease::OPERATION)
    .with(wire_node::AcquireLease::OPERATION)
    .with(wire_node::ReleaseLease::OPERATION)
    .with(wire_node::ReadPeripheral::OPERATION)
    .with(wire_node::ReadDescriptor::OPERATION);

const TICK: Duration = Duration::from_millis(250);
const INPUT_CAPACITY: usize = 8;
const RESPONSE_CAPACITY: usize = 8;
const REPLAY_CAPACITY: usize = 6;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Debug)]
pub struct Submission {
    pub origin: Origin,

    pub version: u8,

    pub request_id: RequestId,

    pub destination: NodeId,

    pub request: wire::Request,
}

/// A response the runtime hands back to the link manager for the link its request arrived on; a mesh response
/// carries the caller's next pending event.
#[derive(Clone, Debug)]
pub struct Outbound {
    pub origin: Origin,

    pub request_id: RequestId,

    pub response: Response,

    pub event: Option<Event>,
}

/// Admission facts for a request this node serves itself.
#[derive(Clone, Copy, Debug)]
struct Admitted {
    usb: bool,
    mesh: bool,
    write: bool,
    /// The node operation's index in its catalog; `None` for a runtime operation.
    operation: Option<u8>,
}

/// The runtime's operation manager: who may write (the lease) and which mesh requests were already served (replay).
/// Kept together so admission decides atomically. Invocations live beside it in `Runtime`, shared by reference with
/// the workers.
///
/// It talks to the link manager through two one-way channels: admitted requests and link events come in on
/// `inputs`, and responses go out on `outbound`.
struct OperationManager {
    lease: Lease,
    replay: ReplayCache<REPLAY_CAPACITY>,
}

pub(crate) struct Shared<R: Node> {
    role: PhantomData<R>,
    identity: Identity,
    boot: BootReport,
    inputs: Channel<CriticalSectionRawMutex, Input, INPUT_CAPACITY>,
    outbound: Channel<CriticalSectionRawMutex, Outbound, RESPONSE_CAPACITY>,
    // Set by a link manager that routes requests to other nodes; `node.describe` then lists `gateway.nodes`.
    routing: AtomicBool,
    diagnostics: Diagnostics,
    ui: ui::Channel,
    config: ConfigCell<R::Config>,
}

struct Inner<S, P> {
    storage: S,
    platform: P,
    operations: OperationManager,
    events: EventManager,
    activity: Option<RequestActivity>,
    round_trip: Option<RoundTripStats>,
}

pub struct Runtime<R: Node, S: Storage, P: Platform> {
    shared: Shared<R>,
    role: R,
    invocations: Invocations,
    inner: Inner<S, P>,
}

pub struct RuntimeHandle<R: Node + 'static> {
    shared: &'static Shared<R>,
}

pub struct Runner<R, S, P>
where
    R: Node + 'static,
    S: Storage + 'static,
    P: Platform + 'static,
{
    shared: &'static Shared<R>,
    role: &'static R,
    invocations: &'static Invocations,
    inner: &'static mut Inner<S, P>,
}

/* === Enums === */

/// What the link manager reports to the runtime besides requests.
#[derive(Clone, Debug)]
pub enum LinkEvent {
    /// A peer answered, or announced itself.
    Nearby(peers::Record),

    /// The radio's latest round-trip statistics.
    RoundTrip(RoundTripStats),

    /// A USB request was routed to another node.
    Routed { request_id: RequestId, destination: NodeId },

    /// A routed request was answered.
    RouteCompleted { request_id: RequestId, succeeded: bool },

    /// The USB host went away, ending a lease it held.
    UsbDisconnected,
}

enum Input {
    Request(Submission),
    Rejected { origin: Origin, request_id: RequestId, error: Error },
    Link(LinkEvent),
}

/* === Traits === */

/* === Implementations === */

impl<R: Node> Shared<R> {
    fn new(identity: Identity, boot: BootReport, config: Option<R::Config>) -> Self {
        let diagnostics = Diagnostics::new();
        for (index, entry) in (0_u8..).zip(boot.entries()) {
            diagnostics.record(JournalEvent::PeripheralState { index, state: entry.status.state });
        }
        Self {
            role: PhantomData,
            identity,
            boot,
            inputs: Channel::new(),
            outbound: Channel::new(),
            routing: AtomicBool::new(false),
            diagnostics,
            ui: ui::Channel::new(),
            config: ConfigCell::new(config),
        }
    }
}

impl<R, S, P> Runtime<R, S, P>
where
    R: Node,
    S: Storage,
    P: Platform,
{
    #[must_use]
    pub fn compose(identity: Identity, mut storage: S, platform: P, boot: BootReport, role: R) -> Self {
        let config = match storage.load::<R::Config>() {
            Ok(Some(document)) => {
                role.restore(&document);
                Some(document)
            }
            Ok(None) => None,
            Err(_) => {
                defmt::warn!("configuration load failed");
                None
            }
        };
        Self {
            shared: Shared::new(identity, boot, config),
            role,
            invocations: Invocations::new(),
            inner: Inner {
                storage,
                platform,
                operations: OperationManager {
                    lease: Lease::new(),
                    replay: ReplayCache::new(),
                },
                events: EventManager {
                    queues: Events::new(),
                    peers: Peers::new(),
                },
                activity: None,
                round_trip: None,
            },
        }
    }

    pub fn split(&'static mut self) -> (Runner<R, S, P>, RuntimeHandle<R>) {
        let shared: &'static Shared<R> = &self.shared;
        let role: &'static R = &self.role;
        let invocations: &'static Invocations = &self.invocations;
        let inner: &'static mut Inner<S, P> = &mut self.inner;
        (Runner { shared, role, invocations, inner }, RuntimeHandle { shared })
    }
}

impl<R: Node + 'static> Clone for RuntimeHandle<R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Node + 'static> Copy for RuntimeHandle<R> {}

impl<R: Node + 'static> RuntimeHandle<R> {
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.shared.identity.node
    }

    #[must_use]
    pub const fn session_id(&self) -> SessionId {
        self.shared.identity.session
    }

    #[must_use]
    pub const fn diagnostics(&self) -> &'static Diagnostics {
        &self.shared.diagnostics
    }

    #[must_use]
    pub fn ui(&self) -> Option<ui::Receiver> {
        let shared: &'static Shared<R> = self.shared;
        shared.ui.receiver()
    }

    /// Hands the runtime a request addressed to this node.
    pub async fn submit(&self, submission: Submission) {
        self.shared.inputs.send(Input::Request(submission)).await;
    }

    /// Answers a request whose header decoded but whose body this firmware cannot serve.
    pub async fn reject(&self, origin: Origin, request_id: RequestId, error: Error) {
        self.shared.inputs.send(Input::Rejected { origin, request_id, error }).await;
    }

    pub async fn observe(&self, event: LinkEvent) {
        self.shared.inputs.send(Input::Link(event)).await;
    }

    /// The next response for the link manager to deliver.
    pub async fn next_outbound(&self) -> Outbound {
        self.shared.outbound.receive().await
    }

    /// Marks this node as one that routes requests to others, so it lists `gateway.nodes`.
    pub fn set_routing(&self) {
        self.shared.routing.store(true, Ordering::Relaxed);
    }
}

impl<R, S, P> Runner<R, S, P>
where
    R: Node + 'static,
    S: Storage + 'static,
    P: Platform + 'static,
{
    /// Serves requests and runs the node's invocations; the runtime task's whole life.
    pub async fn run(self) -> ! {
        let (role, shared, invocations) = (self.role, self.shared, self.invocations);
        let workers: [_; invocations::WORKERS] = core::array::from_fn(|worker| {
            invocations::work(role, shared.identity.node, &shared.diagnostics, &shared.config, invocations, worker)
        });
        join(self.serve(), join_array(workers)).await.0
    }

    async fn serve(mut self) -> ! {
        let mut ticker = Ticker::every(TICK);
        self.publish_ui();
        loop {
            match select3(self.shared.inputs.receive(), ticker.next(), self.invocations.changed()).await {
                Either3::First(Input::Request(submission)) => {
                    self.handle_submission(submission).await;
                }
                Either3::First(Input::Rejected { origin, request_id, error }) => {
                    self.shared.diagnostics.request_received();
                    self.finish_request(origin, request_id, error.into(), false).await;
                }
                Either3::First(Input::Link(event)) => self.observe_link(event).await,
                Either3::Second(()) => {
                    self.handle_tick();
                    self.tick_lease().await;
                }
                Either3::Third(()) => self.report_settled(),
            }
        }
    }

    async fn handle_submission(&mut self, mut submission: Submission) {
        self.shared.diagnostics.request_received();
        self.inner.activity = Some(RequestActivity::observed(submission.origin, submission.request_id, submission.destination));
        self.publish_ui();

        let origin = submission.origin;
        let request_id = submission.request_id;
        let now_ms = Instant::now().as_millis();

        // Version and origin gates come first. A rejected envelope's
        // acknowledgment facts are untrusted, so no pending event is
        // attached to (or compacted by) a gate rejection.
        if submission.version != PROTOCOL_VERSION {
            self.finish_request(origin, request_id, Error::UnsupportedVersion.into(), false).await;
            return;
        }
        if let Err(error) = self.role.before_request(&mut submission.request) {
            self.finish_request(origin, request_id, error.into(), false).await;
            return;
        }
        // A request for another node is forwarded unread: only its destination
        // knows which operation its identifier names.
        let admitted = if self.is_local(submission.destination) {
            match resolve::<R>(&submission.request) {
                Ok(admitted) => Some(admitted),
                Err(error) => {
                    self.finish_request(origin, request_id, error.into(), false).await;
                    return;
                }
            }
        } else {
            None
        };
        if admitted.is_some_and(|admitted| !origin_allows(origin, admitted)) {
            self.finish_request(origin, request_id, Error::Unauthorized.into(), false).await;
            return;
        }

        // `None` means the request was forwarded and completes later through
        // its keyed remote response.
        if let Some(response) = self.admit(submission, admitted, now_ms).await {
            self.finish_request(origin, request_id, response, true).await;
        }
    }

    #[cfg(test)]
    async fn admit_test(&mut self, submission: Submission, now_ms: u64) -> Option<Response> {
        let admitted = if self.is_local(submission.destination) {
            match resolve::<R>(&submission.request) {
                Ok(admitted) => Some(admitted),
                Err(error) => return Some(error.into()),
            }
        } else {
            None
        };
        self.admit(submission, admitted, now_ms).await
    }

    fn is_local(&self, destination: NodeId) -> bool {
        destination == self.shared.identity.node || destination == NodeId::BROADCAST
    }

    async fn admit(&mut self, submission: Submission, admitted: Option<Admitted>, now_ms: u64) -> Option<Response> {
        self.inner.platform.led().communicating();
        if let Origin::Lora { peer, .. } = submission.origin {
            self.shared.diagnostics.record(JournalEvent::MeshRequestReceived { peer, request_id: submission.request_id });
            self.inner.events.peers.observe(peer, now_ms);
        }

        // A required peripheral that did not initialize leaves the node serving runtime operations only; refusing
        // before the lease keeps a faulted node from taking one.
        if admitted.is_some_and(|admitted| admitted.operation.is_some()) && self.shared.boot.faulted() {
            return Some(Error::Unavailable.into());
        }

        // The lease precedes replay: retrying any request from the holder is
        // still fresh traffic and must renew it, while the replay cache below
        // still prevents a repeated physical effect. Forwarded requests are
        // the remote node's business.
        if let Some(admitted) = admitted
            && let Err(error) = self.admit_lease(submission.origin, admitted.write, now_ms).await
        {
            return Some(error.into());
        }

        // Replay or reject duplicate non-broadcast mesh requests before any
        // repeated physical effect.
        let replay_key = match submission.origin {
            Origin::Lora { peer, session, broadcast: false, .. } => Some((peer, session)),
            Origin::Lora { .. } | Origin::Usb => None,
        };
        if let Some((peer, session)) = replay_key {
            match self.inner.operations.replay.lookup(peer, session, submission.request_id, &submission.request) {
                ReplayLookup::Replay(response) => return Some(response.clone()),
                ReplayLookup::Conflict => {
                    return Some(Error::DuplicateRequestConflict.into());
                }
                ReplayLookup::Miss => {}
            }
        }

        // The link manager routes requests for other nodes before they get here; one that still names another node
        // has nowhere to go.
        let Some(admitted) = admitted else {
            return Some(Error::NotFound.into());
        };

        let request_id = submission.request_id;
        let replayable = replay_key.map(|_| submission.request.clone());
        let response = self.execute(submission, admitted.operation).await;
        if let (Some((peer, session)), Some(request)) = (replay_key, replayable) {
            self.inner.operations.replay.insert(peer, session, request_id, request, response.clone());
        }
        Some(response)
    }

    async fn execute(&mut self, submission: Submission, operation: Option<u8>) -> Response {
        match (submission.request, operation) {
            (wire::Request::Operation(call), Some(index)) => {
                let response = self.start_invocation(index, call, submission.origin, submission.request_id).await;
                // A staged config store completes before the response is sent.
                if self.persist_staged_config() { response } else { Error::Unavailable.into() }
            }
            (
                wire::Request::Node(
                    request @ (wire_node::Request::Restart(_)
                    | wire_node::Request::ReadLease(_)
                    | wire_node::Request::AcquireLease(_)
                    | wire_node::Request::ReleaseLease(_)),
                ),
                None,
            ) => self.answer_lease(request, submission.origin).await,
            (wire::Request::Node(request), None) => self.answer_node(request, submission.origin),
            _ => Error::UnknownOperation.into(),
        }
    }

    /// Admits an operation call as an invocation: its reply carries the response when the handler finished on its
    /// first poll, and the running invocation otherwise.
    async fn start_invocation(&mut self, index: u8, call: OperationCall, origin: Origin, request_id: RequestId) -> Response {
        let lanes = match <R::Operations as Operations<R>>::lanes(self.role, index, &call.payload) {
            Ok(lanes) => lanes,
            Err(error) => return error.into(),
        };
        let definition = &R::CATALOG.operations[usize::from(index)];
        let admitted = self.invocations.admit(Call {
            index,
            operation: call.operation,
            lanes,
            priority: definition.priority,
            timeout: definition.timeout.map(|timeout| Duration::from_millis(u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX))),
            origin: Some(origin),
            request_id: Some(request_id),
            payload: call.payload,
        });
        let (id, worker) = match admitted {
            Ok(admitted) => admitted,
            Err(error) => return error.into(),
        };
        if let Some(worker) = worker
            && let First::Failed(error) = self.invocations.first(worker).await
        {
            return error.into();
        }
        self.invocations.status(id).map_or_else(|| Error::Unavailable.into(), Response::from)
    }

    /// Reports settled invocations: each mesh caller gets an invocation event through its event queue.
    fn report_settled(&mut self) {
        while let Some(settled) = self.invocations.next_settled() {
            if let Some(Origin::Lora { peer, broadcast: false, .. }) = settled.origin {
                let event = EventPayload::Invocation(InvocationEvent {
                    invocation: settled.invocation,
                    state: settled.state,
                });
                if self.inner.events.queues.queue(peer, event).is_none() {
                    defmt::warn!("invocation event dropped");
                }
            }
        }
        if !self.persist_staged_config() {
            defmt::warn!("configuration store failed");
        }
        self.publish_ui();
    }

    fn answer_node(&mut self, request: wire_node::Request, origin: Origin) -> Response {
        match request {
            wire_node::Request::Describe(_) => wire_node::Response::Description(node_description::<R>(
                self.shared.identity.node,
                self.shared.boot.statuses(),
                self.shared.routing.load(Ordering::Relaxed),
            ))
            .into(),
            wire_node::Request::Catalog(request) => wire_node::Response::Catalog(R::CATALOG.page(request.start)).into(),
            wire_node::Request::ReadPeripheral(request) => match self.shared.boot.report(request.index) {
                Some(report) => wire_node::Response::Peripheral(report).into(),
                None => Error::NotFound.into(),
            },
            wire_node::Request::ReadDescriptor(request) => {
                // A mesh answer carries a smaller window, so its worst case still fits one packet.
                let limit = match origin {
                    Origin::Usb => DESCRIPTOR_CHUNK,
                    Origin::Lora { .. } => MESH_DESCRIPTOR_CHUNK,
                };
                let length = if request.length == 0 { limit } else { usize::from(request.length).min(limit) };
                let peripherals = self.shared.boot.definitions();
                let descriptor = Descriptor {
                    node: R::METADATA,
                    version: R::VERSION,
                    runtime: RUNTIME_VERSION,
                    lanes: R::LANES,
                    peripherals: &peripherals,
                    catalog: R::CATALOG,
                };
                match descriptor.chunk(request.offset, length) {
                    Ok(chunk) => wire_node::Response::Descriptor(chunk).into(),
                    Err(error) => error.into(),
                }
            }
            wire_node::Request::Status(_) => wire_node::Response::Status(NodeStatus {
                info: node_info::<R>(self.shared.identity.node),
                auxiliary_gpio: self.inner.platform.auxiliary_gpio_modes(),
                auxiliary_gpio_access: self.inner.platform.auxiliary_gpio_access(),
            })
            .into(),
            wire_node::Request::Identify(_) => {
                if self.inner.platform.identify() {
                    wire_node::Response::Identified.into()
                } else {
                    Error::Busy.into()
                }
            }
            wire_node::Request::ReadDiagnostics(_) => {
                wire_node::Response::Diagnostics(self.shared.diagnostics.snapshot(self.shared.identity.node)).into()
            }
            wire_node::Request::ReadJournal(request) => {
                wire_node::Response::Journal(self.shared.diagnostics.page(request.after_sequence)).into()
            }
            // Cleanup Can Outlast A Radio Reply, So This Answers With The State Cancellation Left; A Still Active
            // Invocation Reports Its Terminal State Through Its Event And `node.invocation_status`.
            wire_node::Request::CancelInvocation(request) => match self.invocations.cancel(request.invocation) {
                Ok(snapshot) => wire_node::Response::InvocationCancelled(snapshot).into(),
                Err(error) => error.into(),
            },
            wire_node::Request::InvocationStatus(request) => self
                .invocations
                .status(request.invocation)
                .map_or_else(|| Error::NotFound.into(), |snapshot| wire_node::Response::InvocationStatus(snapshot).into()),
            wire_node::Request::Poll(_) => wire_node::Response::Polled.into(),
            wire_node::Request::Restart(_)
            | wire_node::Request::ReadLease(_)
            | wire_node::Request::AcquireLease(_)
            | wire_node::Request::ReleaseLease(_) => unreachable!("lease requests are answered by answer_lease"),
        }
    }

    async fn finish_request(&mut self, origin: Origin, request_id: RequestId, mut response: Response, attach_event: bool) {
        self.role.after_response(&mut response);
        let succeeded = response.is_success();
        self.shared.diagnostics.request_completed(succeeded);
        if let Some(activity) = &mut self.inner.activity {
            activity.complete(origin, request_id, succeeded);
        }
        let event = match origin {
            Origin::Usb => None,
            Origin::Lora {
                peer,
                acknowledged_session,
                acknowledged_event,
                ..
            } => {
                let event = attach_event
                    .then(|| {
                        self.inner.events.queues.next_after(peer, self.shared.identity.session, acknowledged_session, acknowledged_event)
                    })
                    .flatten();
                if let Some(event) = &event {
                    self.shared.diagnostics.record(JournalEvent::EventReturned {
                        peer,
                        request_id,
                        event: event.id,
                        kind: event.payload.kind(),
                    });
                }
                event
            }
        };
        self.shared.outbound.send(Outbound { origin, request_id, response, event }).await;
        self.publish_ui();
    }

    async fn observe_link(&mut self, event: LinkEvent) {
        match event {
            LinkEvent::Nearby(record) => {
                self.inner.platform.led().communicating();
                self.inner.events.peers.update(record);
            }
            LinkEvent::RoundTrip(stats) => self.inner.round_trip = Some(stats),
            LinkEvent::Routed { request_id, destination } => {
                self.shared.diagnostics.request_received();
                self.inner.platform.led().communicating();
                self.inner.activity = Some(RequestActivity::observed(Origin::Usb, request_id, destination));
            }
            LinkEvent::RouteCompleted { request_id, succeeded } => {
                self.shared.diagnostics.request_completed(succeeded);
                if let Some(activity) = &mut self.inner.activity {
                    activity.complete(Origin::Usb, request_id, succeeded);
                }
            }
            LinkEvent::UsbDisconnected => self.usb_disconnected().await,
        }
        self.publish_ui();
    }

    /// Applies the lease to a local request: a write on a free node acquires it, and a takeover ends the old one first.
    async fn admit_lease(&mut self, origin: Origin, write: bool, now_ms: u64) -> Result<(), Error> {
        let caller = Lease::caller(origin);
        match self.inner.operations.lease.admit(caller, write)? {
            Admission::Open => Ok(()),
            Admission::Held => {
                self.inner.operations.lease.renew(now_ms);
                Ok(())
            }
            Admission::Acquire => self.begin_lease(caller, now_ms).await,
            Admission::Takeover => {
                self.end_lease(LeaseEnd::TakenOver).await;
                self.begin_lease(caller, now_ms).await
            }
        }
    }

    async fn begin_lease(&mut self, holder: wire_node::LeaseHolder, now_ms: u64) -> Result<(), Error> {
        self.inner.operations.lease.start(holder, now_ms);
        if let Err(error) = self.role.initialize(holder).await {
            self.end_lease(LeaseEnd::InitializeFailed).await;
            return Err(error);
        }
        Ok(())
    }

    /// Ends the lease, if one is held: running work is cancelled and its cleanup awaited before `finalize`.
    async fn end_lease(&mut self, end: LeaseEnd) {
        if self.inner.operations.lease.end().is_none() {
            return;
        }
        self.invocations.cancel_matching(None, None);
        self.invocations.idle(None, None).await;
        self.role.finalize(end).await;
    }

    /// A USB host that goes away gives up its lease; a gateway's lease is unaffected.
    async fn usb_disconnected(&mut self) {
        if self.inner.operations.lease.holder() == Some(wire_node::LeaseHolder::Usb) {
            self.end_lease(LeaseEnd::Disconnected).await;
            self.publish_ui();
        }
    }

    async fn answer_lease(&mut self, request: wire_node::Request, origin: Origin) -> Response {
        let now_ms = Instant::now().as_millis();
        match request {
            wire_node::Request::AcquireLease(request) => {
                // Admission already took or renewed the lease for this caller.
                if let Some(duration_ms) = request.duration_ms
                    && let Err(error) = self.inner.operations.lease.set_duration(duration_ms, now_ms)
                {
                    return error.into();
                }
                wire_node::Response::Lease(self.inner.operations.lease.status(now_ms)).into()
            }
            wire_node::Request::ReleaseLease(_) => match self.inner.operations.lease.holder() {
                // USB outranks every holder, so it may release any lease.
                Some(holder) if holder == Lease::caller(origin) || origin == Origin::Usb => {
                    self.end_lease(LeaseEnd::Released).await;
                    wire_node::Response::LeaseReleased.into()
                }
                Some(holder) => Error::Leased { holder }.into(),
                None => wire_node::Response::LeaseReleased.into(),
            },
            wire_node::Request::Restart(request) => {
                self.end_lease(LeaseEnd::Restart).await;
                self.inner.platform.restart(request.bootloader);
                wire_node::Response::RestartScheduled { bootloader: request.bootloader }.into()
            }
            _ => wire_node::Response::Lease(self.inner.operations.lease.status(now_ms)).into(),
        }
    }

    async fn tick_lease(&mut self) {
        let now_ms = Instant::now().as_millis();
        if self.inner.operations.lease.tick(now_ms, self.invocations.busy()) {
            self.end_lease(LeaseEnd::Expired).await;
        }
    }

    fn handle_tick(&mut self) {
        let now_ms = Instant::now().as_millis();
        self.role.tick();
        if !self.persist_staged_config() {
            defmt::warn!("configuration store failed");
        }
        let expired = self.inner.events.peers.expire(now_ms);
        if expired {
            self.publish_ui();
        }
    }

    fn persist_staged_config(&mut self) -> bool {
        let Some(document) = self.shared.config.take_pending() else {
            return true;
        };
        self.inner.storage.store(document).is_ok()
    }

    fn publish_ui(&mut self) {
        let inner = &mut *self.inner;
        let mut local = LocalPage::new(self.shared.identity.node, R::METADATA);

        let nearby_count = inner.events.peers.iter().count();
        let mut rows = StatusRows::new();
        if let Some(stats) = inner.round_trip {
            rows.push("RTT Last / Mean", StatusValue::RoundTrip(stats));
        }
        rows.push("Nearby Devices", StatusValue::Count(u32::try_from(nearby_count).unwrap_or(u32::MAX)));
        self.role.status(&mut rows);
        local.rows = rows;

        let mut snapshot = Snapshot::new(local);
        snapshot.activity = inner.activity;
        for record in inner.events.peers.iter() {
            snapshot.upsert_nearby(NearbyPage {
                id: record.id,
                identifier: record.identifier.clone(),
                label: record.label.clone(),
                last_seen_ms: record.last_seen_ms,
            });
        }
        self.shared.ui.sender().send(snapshot);
    }
}

/* === Public Functions === */

pub(crate) fn node_info<R: Node>(node: NodeId) -> NodeInfo {
    NodeInfo {
        identifier: nodes::node_identifier(R::METADATA.identifier).unwrap_or_default(),
        id: node,
        firmware: R::VERSION,
    }
}

pub(crate) fn node_summary<R: Node>(node: NodeId) -> NodeSummary {
    NodeSummary {
        info: node_info::<R>(node),
        // The node answering for itself is by definition not silent.
        silent_for_s: 0,
    }
}

/* === Private Functions === */

/// Resolves a request this node serves: a runtime operation by its table entry, a node operation through the catalog,
/// refusing an identifier encoded for another build of the operation.
fn resolve<R: Node>(request: &wire::Request) -> Result<Admitted, Error> {
    let wire::Request::Operation(call) = request else {
        let operation = request.operation().ok_or(Error::UnknownOperation)?;
        return Ok(Admitted {
            usb: operation.usb,
            mesh: operation.mesh,
            write: operation.write,
            operation: None,
        });
    };
    let (index, operation) = R::CATALOG.resolve(call.operation).ok_or(Error::UnknownOperation)?;
    if call.check != operation.fingerprint.check() {
        return Err(Error::UnknownOperation);
    }
    if call.admission != operation.admission() {
        return Err(Error::InvalidInput);
    }
    Ok(Admitted {
        usb: operation.usb,
        mesh: operation.mesh,
        write: operation.write,
        operation: Some(index),
    })
}

const fn origin_allows(origin: Origin, admitted: Admitted) -> bool {
    match origin {
        Origin::Usb => admitted.usb,
        Origin::Lora { .. } => admitted.mesh,
    }
}

fn node_description<R: Node>(
    node: NodeId, peripherals: heapless::Vec<PeripheralStatus, MAX_PERIPHERALS>, gateway: bool,
) -> NodeDescription {
    NodeDescription {
        info: node_info::<R>(node),
        label: R::METADATA.label.try_into().unwrap_or_default(),
        peripherals,
        operations: node_operations(gateway),
    }
}

const fn node_operations(gateway: bool) -> OperationSet {
    // An Attached Coordinator Answers Node Listings.
    if gateway { RUNTIME_OPERATIONS.with(gateway::Nodes::OPERATION) } else { RUNTIME_OPERATIONS }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::{
        contract::{Admission, Metadata, OPERATION_BASE, Operation, OperationCall},
        gpio,
        testing::motion,
    };
    extern crate std;

    use core::cell::Cell;

    use hyphos_protocol::node::{AuxGpioId, AuxGpioMode, EventId, InvocationState, LaneId};

    use super::*;
    use crate::node::storage::FlashStorage;

    /// Drives `future` with the runtime's workers alongside, as `Runner::run` does.
    async fn with_workers<R: Node, T>(
        role: &'static R, shared: &'static Shared<R>, invocations: &'static Invocations, future: impl core::future::Future<Output = T>,
    ) -> T {
        let workers: [_; invocations::WORKERS] = core::array::from_fn(|worker| {
            invocations::work(role, shared.identity.node, &shared.diagnostics, &shared.config, invocations, worker)
        });
        match embassy_futures::select::select(future, join_array(workers)).await {
            embassy_futures::select::Either::First(output) => output,
            embassy_futures::select::Either::Second(never) => match never[0] {},
        }
    }

    const NODE: NodeId = NodeId(566_114);
    const GATEWAY: NodeId = NodeId(273_282);
    const OTHER_GATEWAY: NodeId = NodeId(654_321);

    const fn lora() -> Origin {
        lora_from(GATEWAY, SessionId(1))
    }

    const fn lora_from(peer: NodeId, session: SessionId) -> Origin {
        Origin::Lora {
            peer,
            session,
            acknowledged_session: SessionId::UNKNOWN,
            acknowledged_event: EventId(0),
            broadcast: false,
        }
    }

    // The GPIO Operations In Sidecar Order.
    fn gpio_write() -> wire::Request {
        let request = gpio::Configure {
            gpio: AuxGpioId(1),
            mode: AuxGpioMode::DriveHigh,
        };
        OperationCall::new::<gpio::Configure>(OPERATION_BASE, &request).unwrap().into()
    }

    fn gpio_pulse() -> wire::Request {
        OperationCall::new::<gpio::Pulse>(OPERATION_BASE + 1, &gpio::Pulse { gpio: AuxGpioId(1), duration_ms: 1 }).unwrap().into()
    }

    fn describe_read() -> wire::Request {
        wire::Request::Node(wire_node::Request::Describe(wire_node::Describe))
    }

    #[test]
    fn dispatcher_rejects_requests() {
        let poll = wire::Request::Node(wire_node::Request::Poll(wire_node::Poll));
        let diagnostics = wire::Request::Node(wire_node::Request::ReadDiagnostics(wire_node::ReadDiagnostics));
        let restart = wire::Request::Node(wire_node::Request::Restart(wire_node::Restart { bootloader: None }));
        let nodes = wire::Request::Gateway(hyphos_protocol::gateway::Request::Nodes(hyphos_protocol::gateway::Nodes { after: None }));
        let describe = wire::Request::Node(wire_node::Request::Describe(wire_node::Describe));

        let admitted = |request: &wire::Request| resolve::<WedgeRole>(request).unwrap();
        assert!(origin_allows(Origin::Usb, admitted(&poll)));
        assert!(origin_allows(lora(), admitted(&poll)));
        assert!(origin_allows(lora(), admitted(&diagnostics)));
        assert!(origin_allows(lora(), admitted(&restart)));
        assert!(!origin_allows(lora(), admitted(&nodes)));
        assert!(origin_allows(Origin::Usb, admitted(&describe)));
        assert!(origin_allows(lora(), admitted(&describe)));
    }

    #[test]
    fn describe_lists_operations() {
        let sidecar = node_operations(false);
        assert!(sidecar.contains(wire_node::Describe::OPERATION) && sidecar.contains(wire_node::CancelInvocation::OPERATION));
        assert!(sidecar.contains(wire_node::Catalog::OPERATION));
        assert!(!sidecar.contains(gateway::Nodes::OPERATION));
        assert!(node_operations(true).contains(gateway::Nodes::OPERATION));
    }

    struct MotionRole;

    impl Node for MotionRole {
        type Config = ();

        type Operations = (motion::MoveTo, motion::MoveRelative, motion::MoveTogether, motion::Stop, motion::SetHome, motion::Configure);

        type Events = ();

        const METADATA: Metadata = Metadata::new("hyphos.rotator", "Rotator");

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);
    }

    impl<O: Operation> Handle<O> for MotionRole {
        fn call(&self, _cx: &Context<'_, Self>, _request: O::Request) -> impl core::future::Future<Output = Result<O::Response, Error>> {
            core::future::ready(Err(Error::Unsupported))
        }
    }

    fn motion_request<O: Operation>(request: &O::Request) -> wire::Request {
        let index = motion::OPERATIONS.iter().position(|definition| definition.key == O::DEFINITION.key).unwrap();
        OperationCall::new::<O>(OPERATION_BASE + u8::try_from(index).unwrap(), request).unwrap().into()
    }

    #[test]
    fn dispatcher_classifies_write() {
        let restart = wire::Request::Node(wire_node::Request::Restart(wire_node::Restart { bootloader: None }));
        let configure = motion_request::<motion::Configure>(&motion::Configure {
            configuration: motion::Configuration { steppers: heapless::Vec::new() },
        });
        let is_write = |request: &wire::Request| resolve::<MotionRole>(request).unwrap().write;

        assert!(resolve::<ReplayNode>(&gpio_write()).unwrap().write);
        assert!(is_write(&restart));
        assert!(is_write(&configure));
        assert!(!is_write(&describe_read()));
        assert!(!is_write(&wire::Request::Node(wire_node::Request::Identify(wire_node::Identify,))));
        assert!(!is_write(&wire::Request::Node(wire_node::Request::Status(wire_node::Status,))));
    }

    #[test]
    fn operations_resolve_through_catalog() {
        let stop = motion_request::<motion::Stop>(&motion::Stop { lane: LaneId(1) });
        let admitted = resolve::<MotionRole>(&stop).unwrap();
        assert!(admitted.write && admitted.mesh && admitted.usb);
        assert_eq!(admitted.operation, Some(3));

        // A Node Without The Operation, A Stale Check Byte And A Forged Admission Are All Refused.
        assert_eq!(resolve::<WedgeRole>(&stop).unwrap_err(), Error::UnknownOperation);
        let wire::Request::Operation(mut stale) = stop.clone() else { unreachable!() };
        stale.check ^= 0xFF;
        assert_eq!(resolve::<MotionRole>(&wire::Request::Operation(stale)).unwrap_err(), Error::UnknownOperation);
        let wire::Request::Operation(mut forged) = stop else { unreachable!() };
        forged.admission = Admission::default();
        assert_eq!(resolve::<MotionRole>(&wire::Request::Operation(forged)).unwrap_err(), Error::InvalidInput);
    }

    /// An operation that runs until cancelled.
    struct Hold;

    impl Operation for Hold {
        type Request = ();

        type Response = ();

        const METADATA: Metadata = Metadata::new("test.hold", "Hold");

        const WRITE: bool = true;
    }

    #[derive(Default)]
    struct LeaseNode {
        initialized: Cell<u32>,
        refuse: Cell<bool>,
        finalized: core::cell::RefCell<std::vec::Vec<LeaseEnd>>,
        cleanups: Cell<u32>,
    }

    impl Node for LeaseNode {
        type Config = ();

        type Operations = (Hold,);

        type Events = ();

        const METADATA: Metadata = Metadata::new("test.lease", "Lease");

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);

        fn initialize(&self, _holder: wire_node::LeaseHolder) -> impl core::future::Future<Output = Result<(), Error>> {
            self.initialized.set(self.initialized.get() + 1);
            core::future::ready(if self.refuse.get() { Err(Error::Unavailable) } else { Ok(()) })
        }

        fn finalize(&self, end: LeaseEnd) -> impl core::future::Future<Output = ()> {
            self.finalized.borrow_mut().push(end);
            core::future::ready(())
        }
    }

    impl Handle<Hold> for LeaseNode {
        async fn call(&self, _cx: &Context<'_, Self>, (): ()) -> Result<(), Error> {
            core::future::pending().await
        }

        fn cleanup(&self, _cx: &Context<'_, Self>) -> impl core::future::Future<Output = Result<(), Error>> {
            self.cleanups.set(self.cleanups.get() + 1);
            core::future::ready(Ok(()))
        }
    }

    fn hold(origin: Origin, request_id: u32) -> Submission {
        Submission {
            origin,
            version: PROTOCOL_VERSION,
            request_id: RequestId(request_id),
            destination: NODE,
            request: OperationCall::new::<Hold>(OPERATION_BASE, &()).unwrap().into(),
        }
    }

    fn lease_request(origin: Origin, request_id: u32, request: wire_node::Request) -> Submission {
        Submission {
            request: request.into(),
            ..hold(origin, request_id)
        }
    }

    #[test]
    fn lease_follows_holder() {
        const STEPS: usize = 10_000;
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            BootReport::default(),
            LeaseNode::default(),
        )));
        let (mut runner, _handle) = node.split();
        let (role, shared, invocations) = (runner.role, runner.shared, runner.invocations);
        // One set of workers serves the whole story, as in the runner; work outlives each request.
        let story = async {
            let state = |response: Option<Response>| response.and_then(|response| response.invocation().map(|snapshot| snapshot.state));

            // A write on a free node takes the lease; reads from anyone stay open, writes from another gateway do not.
            let first =
                runner.admit_test(hold(lora(), 1), 0).await.and_then(|response| response.invocation().map(|snapshot| snapshot.id)).unwrap();
            assert_eq!(role.initialized.get(), 1);
            let holder = wire_node::LeaseHolder::Gateway { node: GATEWAY, session: SessionId(1) };
            assert_eq!(runner.admit_test(hold(lora_from(OTHER_GATEWAY, SessionId(8)), 2), 0).await, Some(Error::Leased { holder }.into()));
            let status = runner
                .admit_test(
                    lease_request(lora_from(OTHER_GATEWAY, SessionId(8)), 3, wire_node::Request::ReadLease(wire_node::ReadLease)),
                    0,
                )
                .await;
            assert!(matches!(status, Some(Response::Node(wire_node::Response::Lease(status))) if status.holder == Some(holder)));

            // USB takes the lease over: the holder's work is cancelled and cleaned up before finalize.
            assert_eq!(state(runner.admit_test(hold(Origin::Usb, 4), 0).await), Some(InvocationState::Active));
            assert_eq!(invocations.status(first).unwrap().state, InvocationState::Stopped);
            assert_eq!(role.cleanups.get(), 1);
            assert_eq!(*role.finalized.borrow(), [LeaseEnd::TakenOver]);
            assert_eq!(role.initialized.get(), 2);
            assert_eq!(runner.admit_test(hold(lora(), 5), 0).await, Some(Error::Leased { holder: wire_node::LeaseHolder::Usb }.into()));

            // Releasing ends the lease and its work; the next write starts a new one.
            let released =
                runner.admit_test(lease_request(Origin::Usb, 6, wire_node::Request::ReleaseLease(wire_node::ReleaseLease)), 0).await;
            assert_eq!(released, Some(wire_node::Response::LeaseReleased.into()));
            assert_eq!(role.cleanups.get(), 2);
            assert_eq!(*role.finalized.borrow(), [LeaseEnd::TakenOver, LeaseEnd::Released]);
            assert!(!invocations.busy());

            // A failed initialize refuses the write and still finalizes.
            role.refuse.set(true);
            assert_eq!(runner.admit_test(hold(lora(), 7), 0).await, Some(Error::Unavailable.into()));
            assert_eq!(*role.finalized.borrow(), [LeaseEnd::TakenOver, LeaseEnd::Released, LeaseEnd::InitializeFailed]);
            assert!(!invocations.busy());
        };
        poll_bounded(with_workers(role, shared, invocations, story), STEPS).expect("the story should finish");
    }

    #[test]
    fn required_fault_serves_runtime_only() {
        use crate::{
            boot::{Boot, Outcome},
            peripheral::{Claim, Optional, Peripheral, Required},
        };
        use hyphos_protocol::peripheral::PeripheralState;

        struct Wing;

        impl Peripheral for Wing {
            const METADATA: Metadata = Metadata::new("test.wing", "Wing");
            const CLAIMS: &'static [Claim] = &[Claim::I2c { address: 0x60 }];
            type Resources = ();
            type Ready = ();
            type Fault = ();

            fn initialize((): ()) -> impl core::future::Future<Output = Outcome<(), ()>> {
                core::future::ready(Outcome::Faulted(()))
            }
        }

        struct Display;

        impl Peripheral for Display {
            const METADATA: Metadata = Metadata::new("test.display", "Display");
            const CLAIMS: &'static [Claim] = &[];
            type Resources = ();
            type Ready = ();
            type Fault = ();

            fn initialize((): ()) -> impl core::future::Future<Output = Outcome<(), ()>> {
                core::future::ready(Outcome::Ready(()))
            }
        }

        const STEPS: usize = 10_000;
        let mut boot = Boot::new();
        poll_bounded(boot.initialize::<Optional<Display>>(Some(())), STEPS).unwrap().unwrap();
        poll_bounded(boot.initialize::<Required<Wing>>(Some(())), STEPS).unwrap().unwrap();
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            boot.seal(),
            LeaseNode::default(),
        )));
        let (mut runner, _handle) = node.split();
        let (role, shared, invocations) = (runner.role, runner.shared, runner.invocations);
        let story = async {
            // The node's own operations are refused before the lease, which stays free.
            assert_eq!(runner.admit_test(hold(Origin::Usb, 1), 0).await, Some(Error::Unavailable.into()));
            assert_eq!(runner.inner.operations.lease.holder(), None);
            assert_eq!(role.initialized.get(), 0);

            // Runtime operations still answer, and name each peripheral.
            let describe = runner.admit_test(lease_request(Origin::Usb, 2, wire_node::Request::Describe(wire_node::Describe)), 0).await;
            let Some(Response::Node(wire_node::Response::Description(description))) = describe else {
                panic!("describe answers: {describe:?}")
            };
            assert_eq!(description.peripherals.len(), 2);
            assert!(description.peripherals[1].faults_node());
            let read = |index| {
                lease_request(Origin::Usb, 3 + u32::from(index), wire_node::Request::ReadPeripheral(wire_node::ReadPeripheral { index }))
            };
            let Some(Response::Node(wire_node::Response::Peripheral(report))) = runner.admit_test(read(1), 0).await else {
                panic!("the wing is reported")
            };
            assert_eq!((report.identifier.as_str(), report.required, report.state), ("test.wing", true, PeripheralState::Faulted));
            assert_eq!(runner.admit_test(read(2), 0).await, Some(Error::NotFound.into()));

            // The descriptor pages in windows sized to the caller's link and lists every declared peripheral.
            let window = |origin, request_id, offset| {
                lease_request(origin, request_id, wire_node::Request::ReadDescriptor(wire_node::ReadDescriptor { offset, length: 0 }))
            };
            let Some(Response::Node(wire_node::Response::Descriptor(usb))) = runner.admit_test(window(Origin::Usb, 10, 0), 0).await else {
                panic!("the descriptor is served over USB")
            };
            let Some(Response::Node(wire_node::Response::Descriptor(mesh))) = runner.admit_test(window(lora(), 11, 0), 0).await else {
                panic!("the descriptor is served over the mesh")
            };
            assert_eq!(mesh.fingerprint, usb.fingerprint);
            assert_eq!(usb.bytes.len(), usize::try_from(usb.total).unwrap().min(DESCRIPTOR_CHUNK));
            assert_eq!(mesh.bytes.len(), usize::try_from(mesh.total).unwrap().min(MESH_DESCRIPTOR_CHUNK));
            let peripherals = shared.boot.definitions();
            let expected = Descriptor {
                node: LeaseNode::METADATA,
                version: LeaseNode::VERSION,
                runtime: RUNTIME_VERSION,
                lanes: LeaseNode::LANES,
                peripherals: &peripherals,
                catalog: LeaseNode::CATALOG,
            };
            assert_eq!(expected.chunk(0, DESCRIPTOR_CHUNK), Ok(usb.clone()));
            assert_eq!(peripherals.len(), 2);
            assert_eq!(runner.admit_test(window(Origin::Usb, 12, usb.total + 1), 0).await, Some(Error::InvalidInput.into()));
        };
        poll_bounded(with_workers(role, shared, invocations, story), STEPS).expect("the story should finish");
    }

    #[test]
    fn usb_disconnect_ends_lease() {
        const STEPS: usize = 10_000;
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            BootReport::default(),
            LeaseNode::default(),
        )));
        let (mut runner, _handle) = node.split();
        let (role, shared, invocations) = (runner.role, runner.shared, runner.invocations);
        let story = async {
            // A gateway's lease survives a USB disconnect.
            let held = runner.admit_test(hold(lora(), 1), 0).await.and_then(|response| response.invocation().map(|snapshot| snapshot.id));
            runner.usb_disconnected().await;
            assert!(role.finalized.borrow().is_empty());
            assert_eq!(invocations.status(held.unwrap()).unwrap().state, InvocationState::Active);

            // USB takes it over; disconnecting then cancels the work and finalizes, leaving the node free.
            let usb =
                runner.admit_test(hold(Origin::Usb, 2), 0).await.and_then(|response| response.invocation().map(|snapshot| snapshot.id));
            runner.usb_disconnected().await;
            assert_eq!(*role.finalized.borrow(), [LeaseEnd::TakenOver, LeaseEnd::Disconnected]);
            assert_eq!(invocations.status(usb.unwrap()).unwrap().state, InvocationState::Stopped);
            assert!(!invocations.busy());
            assert_eq!(runner.inner.operations.lease.holder(), None);
        };
        poll_bounded(with_workers(role, shared, invocations, story), STEPS).expect("the story should finish");
    }

    #[test]
    fn lease_acquire_sets_duration() {
        const STEPS: usize = 10_000;
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            BootReport::default(),
            LeaseNode::default(),
        )));
        let (mut runner, _handle) = node.split();
        let (role, shared, invocations) = (runner.role, runner.shared, runner.invocations);
        // One set of workers serves the whole story, as in the runner; work outlives each request.
        let story = async {
            let acquire = |duration_ms| wire_node::Request::AcquireLease(wire_node::AcquireLease { duration_ms });
            let Some(Response::Node(wire_node::Response::Lease(status))) =
                runner.admit_test(lease_request(lora(), 1, acquire(Some(5_000))), 0).await
            else {
                panic!("acquire answers with the lease")
            };
            assert_eq!(status.holder, Some(wire_node::LeaseHolder::Gateway { node: GATEWAY, session: SessionId(1) }));
            assert_eq!(status.duration_ms, 5_000);
            assert_eq!(role.initialized.get(), 1);
            assert_eq!(runner.admit_test(lease_request(lora(), 2, acquire(Some(10))), 0).await, Some(Error::InvalidInput.into()));
            // Another gateway may neither acquire nor release it.
            let other = lora_from(OTHER_GATEWAY, SessionId(8));
            assert!(matches!(
                runner.admit_test(lease_request(other, 3, acquire(None)), 0).await,
                Some(Response::Error(Error::Leased { .. }))
            ));
            let release = wire_node::Request::ReleaseLease(wire_node::ReleaseLease);
            assert!(matches!(runner.admit_test(lease_request(other, 4, release), 0).await, Some(Response::Error(Error::Leased { .. }))));
            assert!(role.finalized.borrow().is_empty());
        };
        poll_bounded(with_workers(role, shared, invocations, story), STEPS).expect("the story should finish");
    }

    #[test]
    fn describe_carries_report() {
        use hyphos_protocol::peripheral::PeripheralState;

        struct TestRole;

        impl Node for TestRole {
            type Config = ();

            type Operations = ();

            type Events = ();

            const METADATA: Metadata = Metadata::new("hyphos.sidecar", "Sidecar");

            const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);
        }

        let mut peripherals = heapless::Vec::new();
        peripherals
            .push(PeripheralStatus {
                required: true,
                state: PeripheralState::Ready,
            })
            .unwrap();
        let description = node_description::<TestRole>(NODE, peripherals.clone(), false);
        assert_eq!(description.peripherals, peripherals);
    }

    fn poll_bounded<F: core::future::Future>(future: F, steps: usize) -> Option<F::Output> {
        use core::{
            pin::pin,
            task::{Context, Poll, Waker},
        };

        let mut future = pin!(future);
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..steps {
            if let Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return Some(output);
            }
        }
        None
    }

    struct WedgeRole;

    impl Node for WedgeRole {
        type Config = ();

        type Operations = ();

        type Events = ();

        const METADATA: Metadata = Metadata::new("hyphos.sidecar", "Sidecar");

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);
    }

    struct WedgeFlash;

    impl embedded_storage::nor_flash::ErrorType for WedgeFlash {
        type Error = embedded_storage::nor_flash::NorFlashErrorKind;
    }

    impl embedded_storage::nor_flash::ReadNorFlash for WedgeFlash {
        const READ_SIZE: usize = 1;

        fn read(&mut self, _offset: u32, _bytes: &mut [u8]) -> Result<(), Self::Error> {
            unreachable!("a Config = () role never touches flash")
        }

        fn capacity(&self) -> usize {
            0
        }
    }

    impl embedded_storage::nor_flash::NorFlash for WedgeFlash {
        const WRITE_SIZE: usize = 1;
        const ERASE_SIZE: usize = 1;

        fn write(&mut self, _offset: u32, _bytes: &[u8]) -> Result<(), Self::Error> {
            unreachable!("a Config = () role never touches flash")
        }

        fn erase(&mut self, _from: u32, _to: u32) -> Result<(), Self::Error> {
            unreachable!("a Config = () role never touches flash")
        }
    }

    struct ReplayNode {
        writes: Cell<usize>,
        refusal: Option<wire_node::AuxGpioError>,
    }

    struct ReplayPlatform;

    impl Node for ReplayNode {
        type Config = ();

        type Operations = (gpio::Configure, gpio::Pulse);

        type Events = ();

        const METADATA: Metadata = WedgeRole::METADATA;

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);
    }

    impl Handle<gpio::Configure> for ReplayNode {
        fn call(
            &self, _cx: &Context<'_, Self>, request: gpio::Configure,
        ) -> impl core::future::Future<Output = Result<gpio::Configure, Error>> {
            core::future::ready(self.refuse().map(|()| request))
        }
    }

    impl Handle<gpio::Pulse> for ReplayNode {
        fn call(&self, _cx: &Context<'_, Self>, _request: gpio::Pulse) -> impl core::future::Future<Output = Result<(), Error>> {
            core::future::ready(self.refuse())
        }
    }

    impl ReplayNode {
        fn new(refusal: Option<wire_node::AuxGpioError>) -> Self {
            Self { writes: Cell::new(0), refusal }
        }

        fn refuse(&self) -> Result<(), Error> {
            if let Some(reason) = self.refusal {
                return Err(Error::AuxGpio { gpio: AuxGpioId(1), reason });
            }
            self.writes.set(self.writes.get() + 1);
            Ok(())
        }
    }

    impl Platform for ReplayPlatform {
        fn auxiliary_gpio_access(&self) -> [wire_node::AuxGpioAccess; wire_node::AUX_GPIO_COUNT] {
            [wire_node::AuxGpioAccess::PushPull; wire_node::AUX_GPIO_COUNT]
        }

        fn auxiliary_gpio_modes(&self) -> [wire_node::AuxGpioMode; wire_node::AUX_GPIO_COUNT] {
            [wire_node::AuxGpioMode::HighImpedance; wire_node::AUX_GPIO_COUNT]
        }

        fn restart(&mut self, _bootloader: Option<wire_node::Bootloader>) {}

        fn led(&self) -> crate::platform::led::Handle {
            static SIGNALS: crate::platform::led::Signals = crate::platform::led::Signals::new();
            SIGNALS.split().0
        }
    }

    fn lora_gpio_write(peer: NodeId, session: SessionId, request_id: RequestId) -> Submission {
        Submission {
            origin: lora_from(peer, session),
            version: PROTOCOL_VERSION,
            request_id,
            destination: NODE,
            request: gpio_write(),
        }
    }

    fn lora_gpio_pulse(peer: NodeId, session: SessionId, request_id: RequestId) -> Submission {
        Submission {
            request: gpio_pulse(),
            ..lora_gpio_write(peer, session, request_id)
        }
    }

    #[test]
    fn gpio_refusal_reason() {
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            BootReport::default(),
            ReplayNode::new(Some(wire_node::AuxGpioError::Reserved)),
        )));
        let (mut runner, _handle) = node.split();
        let parts = (runner.role, runner.shared, runner.invocations);
        let response = poll_bounded(
            with_workers(parts.0, parts.1, parts.2, runner.admit_test(lora_gpio_write(GATEWAY, SessionId(1), RequestId(1)), 0)),
            10_000,
        )
        .unwrap();
        assert_eq!(
            response,
            Some(
                Error::AuxGpio {
                    gpio: AuxGpioId(1),
                    reason: wire_node::AuxGpioError::Reserved
                }
                .into()
            )
        );
        assert_eq!(runner.role.writes.get(), 0);
        // The refused call settled as a failed invocation, and its gateway learns so through an event.
        assert_eq!(runner.invocations.status(hyphos_protocol::node::InvocationId(1)).unwrap().state, InvocationState::Failed);
    }

    #[test]
    fn replayed_holder_effect() {
        const STEPS: usize = 10_000;
        const REQUEST: RequestId = RequestId(41);
        let identity = Identity { node: NODE, session: SessionId(1) };
        let node: &'static mut Runtime<ReplayNode, FlashStorage<WedgeFlash>, ReplayPlatform> = std::boxed::Box::leak(std::boxed::Box::new(
            Runtime::compose(identity, FlashStorage::new(WedgeFlash), ReplayPlatform, BootReport::default(), ReplayNode::new(None)),
        ));
        let (mut runner, _handle) = node.split();
        let parts = (runner.role, runner.shared, runner.invocations);

        let first = poll_bounded(
            with_workers(parts.0, parts.1, parts.2, runner.admit_test(lora_gpio_write(GATEWAY, SessionId(1), REQUEST), 0)),
            STEPS,
        )
        .expect("the first write should complete");
        assert!(first.is_some());
        assert_eq!(runner.role.writes.get(), 1);

        let replayed = poll_bounded(
            with_workers(
                parts.0,
                parts.1,
                parts.2,
                runner.admit_test(lora_gpio_write(GATEWAY, SessionId(1), REQUEST), u64::from(LEASE_DURATION_MS) - 1),
            ),
            STEPS,
        )
        .expect("the replay should complete");
        assert_eq!(replayed, first, "the cached response must be replayed");
        assert_eq!(runner.role.writes.get(), 1, "replay must not repeat the platform mutation");

        let rejected = poll_bounded(
            with_workers(
                parts.0,
                parts.1,
                parts.2,
                runner.admit_test(lora_gpio_write(OTHER_GATEWAY, SessionId(8), RequestId(42)), u64::from(LEASE_DURATION_MS)),
            ),
            STEPS,
        )
        .expect("the competing write should complete");
        assert_eq!(
            rejected,
            Some(
                Error::Leased {
                    holder: wire_node::LeaseHolder::Gateway { node: GATEWAY, session: SessionId(1) }
                }
                .into()
            ),
            "the replay refreshed the holder before returning its cached response"
        );
        assert_eq!(runner.role.writes.get(), 1);
    }

    #[test]
    fn replayed_pulse_rescheduling() {
        const STEPS: usize = 10_000;
        const REQUEST: RequestId = RequestId(41);
        let identity = Identity { node: NODE, session: SessionId(1) };
        let node: &'static mut Runtime<ReplayNode, FlashStorage<WedgeFlash>, ReplayPlatform> = std::boxed::Box::leak(std::boxed::Box::new(
            Runtime::compose(identity, FlashStorage::new(WedgeFlash), ReplayPlatform, BootReport::default(), ReplayNode::new(None)),
        ));
        let (mut runner, _handle) = node.split();
        let parts = (runner.role, runner.shared, runner.invocations);

        let first = poll_bounded(
            with_workers(parts.0, parts.1, parts.2, runner.admit_test(lora_gpio_pulse(GATEWAY, SessionId(1), REQUEST), 0)),
            STEPS,
        )
        .expect("the first write should complete");
        assert!(first.is_some());
        assert_eq!(runner.role.writes.get(), 1);

        let replayed = poll_bounded(
            with_workers(
                parts.0,
                parts.1,
                parts.2,
                runner.admit_test(lora_gpio_pulse(GATEWAY, SessionId(1), REQUEST), u64::from(LEASE_DURATION_MS) - 1),
            ),
            STEPS,
        )
        .expect("the replay should complete");
        assert_eq!(replayed, first, "the cached response must be replayed");
        assert_eq!(runner.role.writes.get(), 1, "replay must not repeat the platform mutation");

        let rejected = poll_bounded(
            with_workers(
                parts.0,
                parts.1,
                parts.2,
                runner.admit_test(lora_gpio_pulse(OTHER_GATEWAY, SessionId(8), RequestId(42)), u64::from(LEASE_DURATION_MS)),
            ),
            STEPS,
        )
        .expect("the competing write should complete");
        assert_eq!(
            rejected,
            Some(
                Error::Leased {
                    holder: wire_node::LeaseHolder::Gateway { node: GATEWAY, session: SessionId(1) }
                }
                .into()
            ),
            "the replay refreshed the holder before returning its cached response"
        );
        assert_eq!(runner.role.writes.get(), 1);
    }

    struct MiddlewareNode {
        writes: Cell<usize>,
        responses: Cell<usize>,
        gateway_request: Cell<bool>,
    }

    impl Node for MiddlewareNode {
        type Config = ();

        type Operations = (gpio::Configure,);

        type Events = ();

        const METADATA: Metadata = WedgeRole::METADATA;

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);

        fn before_request(&self, request: &mut wire::Request) -> Result<(), Error> {
            if matches!(request, wire::Request::Node(wire_node::Request::Poll(_))) {
                *request = if self.gateway_request.get() { hyphos_protocol::gateway::Nodes { after: None }.into() } else { gpio_write() };
            }
            Ok(())
        }

        fn after_response(&self, _response: &mut Response) {
            self.responses.set(self.responses.get() + 1);
        }
    }

    impl Handle<gpio::Configure> for MiddlewareNode {
        fn call(
            &self, _cx: &Context<'_, Self>, request: gpio::Configure,
        ) -> impl core::future::Future<Output = Result<gpio::Configure, Error>> {
            self.writes.set(self.writes.get() + 1);
            core::future::ready(Ok(request))
        }
    }

    #[test]
    fn middleware_cannot_gates() {
        let node = std::boxed::Box::leak(std::boxed::Box::new(Runtime::compose(
            Identity { node: NODE, session: SessionId(1) },
            FlashStorage::new(WedgeFlash),
            ReplayPlatform,
            BootReport::default(),
            MiddlewareNode {
                writes: Cell::new(0),
                responses: Cell::new(0),
                gateway_request: Cell::new(false),
            },
        )));
        let (mut runner, _handle) = node.split();
        let parts = (runner.role, runner.shared, runner.invocations);
        let write = runner.handle_submission(lora_gpio_write(GATEWAY, SessionId(1), RequestId(1)));
        assert!(poll_bounded(with_workers(parts.0, parts.1, parts.2, write), 10_000).is_some());
        runner.shared.outbound.try_receive().unwrap();
        assert_eq!(runner.role.writes.get(), 1);

        let read = Submission {
            request: wire_node::Poll.into(),
            ..lora_gpio_write(NodeId(GATEWAY.0 + 1), SessionId(2), RequestId(2))
        };
        assert!(poll_bounded(runner.handle_submission(read), 10_000).is_some());
        assert_eq!(
            runner.shared.outbound.try_receive().unwrap().response,
            Error::Leased {
                holder: wire_node::LeaseHolder::Gateway { node: GATEWAY, session: SessionId(1) }
            }
            .into()
        );
        assert_eq!(runner.role.writes.get(), 1);

        runner.role.gateway_request.set(true);
        let read = Submission {
            request: wire_node::Poll.into(),
            ..lora_gpio_write(GATEWAY, SessionId(1), RequestId(3))
        };
        assert!(poll_bounded(runner.handle_submission(read), 10_000).is_some());
        assert_eq!(runner.shared.outbound.try_receive().unwrap().response, Error::Unauthorized.into());
        assert_eq!(runner.role.writes.get(), 1);
        assert_eq!(runner.role.responses.get(), 3);
    }
}
