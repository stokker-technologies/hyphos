/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Fixed-capacity coordinator state and scheduling.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use hyphos_protocol::{
    contract::{DEFAULT_PRIORITY, URGENT_PRIORITY},
    gateway::{NODE_PAGE_SIZE, NodePage},
    node::{
        self as wire_node, EventId, InvocationId, InvocationSnapshot, InvocationState, LaneSet, NodeDescription, NodeId, NodeSummary,
        RequestId, SessionId,
    },
    wire::Request,
};

/* === Constants === */

pub const MAX_MANAGED_NODES: usize = 16;
pub const MAX_QUEUED_REQUESTS: usize = 32;
pub const MAX_TRACKED_INVOCATIONS: usize = MAX_MANAGED_NODES * 2;
/// A queued request's priority improves by one step per this long waited.
pub const AGING_STEP_MS: u64 = 250;
pub const DISCOVERY_SEARCH_INTERVAL_MS: u64 = 2_000;
pub const DISCOVERY_SETTLED_INTERVAL_MS: u64 = 60_000;
pub const DISCOVERY_SETTLE_WINDOW_MS: u64 = 30_000;
pub const DISCOVERY_COLLECTION_WINDOW_MS: u64 = 650;
/// How long one receive lasts once every known node answered the sweep: short enough for a host that calls now, long
/// enough that few answers of new nodes fall between two receives.
pub const DISCOVERY_SLICE_MS: u64 = 130;
/// A due sweep waits this long after the host's last request, so its collection window does not stall a host that is
/// still calling.
pub const DISCOVERY_HOST_QUIET_MS: u64 = 2_000;
/// The longest a due sweep waits for the host to go quiet, so a host that never pauses still lets new nodes in.
pub const DISCOVERY_MAX_POSTPONE_MS: u64 = 30_000;
pub const CONSECUTIVE_FAILURE_EVICTION_THRESHOLD: u8 = 8;
pub const EVICTION_SILENCE_MS: u64 = 240_000;
pub const RECONCILE_AFTER_MS: u64 = 2_000;
/// How soon a node is polled again after its first missed poll. The wait doubles with each further miss, up to the
/// maintenance interval, so one lost frame is caught within seconds and a node that is gone costs little airtime.
pub const MAINTENANCE_RECHECK_MS: u64 = 2_000;
const RESERVED_EMERGENCY_SLOTS: usize = 2;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Debug, Eq, PartialEq)]
struct TrackedInvocation {
    node: NodeId,
    status: InvocationSnapshot,
    updated_ms: u64,
}

pub struct InvocationCache<const INVOCATIONS: usize = MAX_TRACKED_INVOCATIONS> {
    invocations: [Option<TrackedInvocation>; INVOCATIONS],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScheduledRequest {
    pub node: NodeId,

    pub request: Request,

    pub priority: u8,

    pub queued_at_ms: u64,

    pub reply: Option<RequestId>,

    order: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeRecord {
    pub description: NodeDescription,

    pub session: SessionId,

    pub acknowledged_event: EventId,

    pub last_seen_ms: u64,

    pub maintenance_due_ms: u64,

    pub consecutive_failures: u8,

    /// When the node last answered a request of its own; a discovery sweep does not count.
    pub answered_ms: u64,

    /// Whether that answer outlasted the short window: a retry was needed, or the node held it for airtime.
    pub answered_late: bool,

    next_request_id: RequestId,
    last_served_order: u32,
}

/// A broadcast Describe still collecting answers, its times in milliseconds of uptime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sweep {
    request_id: RequestId,
    started: u64,
    ends: u64,

    /// Sent although the host never went quiet: it keeps the radio to itself, so that new nodes still get in.
    exclusive: bool,
}

/// Discovery deadlines, all in milliseconds of uptime.
struct DiscoverySchedule {
    due: u64,
    settled: u64,
    sweep: Option<Sweep>,

    /// Until when the host counts as active; a due sweep waits for it, at most [`DISCOVERY_MAX_POSTPONE_MS`].
    host_quiet_until: u64,
}

pub struct GatewayCore<const NODES: usize = MAX_MANAGED_NODES, const QUEUED: usize = MAX_QUEUED_REQUESTS> {
    nodes: [Option<NodeRecord>; NODES],
    requests: [Option<ScheduledRequest>; QUEUED],
    invocations: InvocationCache,
    discovery: DiscoverySchedule,
    maintenance_interval_ms: u64,
    enqueue_order: u32,
    service_order: u32,
}

/// Gateway forwarding priorities: lower is more important, and a queued request gains one step every
/// [`AGING_STEP_MS`] so background work is never starved. Host operation calls carry their operation's priority.
pub struct Priority;

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("node registry is full")]
    RegistryFull,

    #[error("node is not registered")]
    UnknownNode,

    #[error("request queue is full")]
    QueueFull,

    #[error("invocation registry is full")]
    InvocationRegistryFull,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureOutcome {
    Retained,

    Evicted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscoveryOutcome {
    Enrolled,

    LivenessRefreshed,
}

/* === Traits === */

/* === Implementations === */

impl<const INVOCATIONS: usize> InvocationCache<INVOCATIONS> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            invocations: [const { None }; INVOCATIONS],
        }
    }

    /// Tracks an invocation a forwarded call started, from the snapshot its node answered with.
    pub fn accepted(&mut self, node: NodeId, status: InvocationSnapshot, now_ms: u64) -> Result<(), Error> {
        if let Some(existing) = self.find_mut(node, status.id) {
            existing.status = status;
            existing.updated_ms = now_ms;
            return Ok(());
        }
        let slot = self
            .invocations
            .iter()
            .position(Option::is_none)
            .or_else(|| {
                self.invocations
                    .iter()
                    .enumerate()
                    .filter_map(|(index, tracked)| {
                        tracked
                            .as_ref()
                            .filter(|tracked| tracked.status.state != InvocationState::Active)
                            .map(|tracked| (index, tracked.updated_ms))
                    })
                    .min_by_key(|(_, updated_ms)| *updated_ms)
                    .map(|(index, _)| index)
            })
            .ok_or(Error::InvocationRegistryFull)?;
        self.invocations[slot] = Some(TrackedInvocation { node, status, updated_ms: now_ms });
        Ok(())
    }

    pub fn observe(&mut self, node: NodeId, status: InvocationSnapshot, now_ms: u64) {
        if self.find_mut(node, status.id).is_none() {
            let _ = self.accepted(node, status, now_ms);
            return;
        }
        if let Some(entry) = self.find_mut(node, status.id)
            && (!entry.status.state.is_terminal() || entry.status.response.is_none())
        {
            entry.status = status;
            entry.updated_ms = now_ms;
        }
    }

    #[must_use]
    pub fn has_capacity_for(&self, needed: usize) -> bool {
        self.invocations
            .iter()
            .filter(|tracked| tracked.as_ref().is_none_or(|tracked| tracked.status.state != InvocationState::Active))
            .count()
            >= needed
    }

    /// Records a terminal state an invocation event or a lost invocation reported; the response, if any, is read
    /// from the node when a host asks for it.
    pub fn terminal(&mut self, node: NodeId, invocation: InvocationId, state: InvocationState, now_ms: u64) {
        if let Some(tracked) = self.find_mut(node, invocation) {
            if tracked.status.state == InvocationState::Active {
                tracked.status.state = state;
                tracked.updated_ms = now_ms;
            }
        } else {
            let mut status = InvocationSnapshot::active(invocation, 0, LaneSet::EMPTY);
            status.state = state;
            let _ = self.accepted(node, status, now_ms);
        }
    }

    #[must_use]
    pub fn status(&self, node: NodeId, invocation: InvocationId) -> Option<InvocationSnapshot> {
        self.invocations
            .iter()
            .flatten()
            .find(|tracked| tracked.node == node && tracked.status.id == invocation)
            .map(|tracked| tracked.status.clone())
    }

    #[must_use]
    pub fn has_active(&self, node: NodeId) -> bool {
        self.invocations.iter().flatten().any(|tracked| tracked.node == node && tracked.status.state == InvocationState::Active)
    }

    #[must_use]
    pub fn stale_active(&self, node: NodeId, now_ms: u64) -> Option<InvocationId> {
        self.invocations
            .iter()
            .flatten()
            .filter(|tracked| {
                tracked.node == node
                    && tracked.status.state == InvocationState::Active
                    && now_ms.saturating_sub(tracked.updated_ms) >= RECONCILE_AFTER_MS
            })
            .min_by_key(|tracked| tracked.updated_ms)
            .map(|tracked| tracked.status.id)
    }

    pub fn clear_node(&mut self, node: NodeId) {
        for slot in &mut self.invocations {
            if slot.as_ref().is_some_and(|tracked| tracked.node == node) {
                *slot = None;
            }
        }
    }

    fn find_mut(&mut self, node: NodeId, invocation: InvocationId) -> Option<&mut TrackedInvocation> {
        self.invocations.iter_mut().flatten().find(|tracked| tracked.node == node && tracked.status.id == invocation)
    }
}

impl<const INVOCATIONS: usize> Default for InvocationCache<INVOCATIONS> {
    fn default() -> Self {
        Self::new()
    }
}

impl ScheduledRequest {
    #[must_use]
    pub const fn new(node: NodeId, request: Request, priority: u8, queued_at_ms: u64) -> Self {
        Self {
            node,
            request,
            priority,
            queued_at_ms,
            reply: None,
            order: 0,
        }
    }

    #[must_use]
    pub fn with_reply(mut self, reply: RequestId) -> Self {
        self.reply = Some(reply);
        self
    }

    /// The priority aged by the time this request has waited; it never reaches `0`, which
    /// stays reserved for the runtime.
    #[must_use]
    pub fn effective_priority(&self, now_ms: u64) -> u8 {
        let steps = u8::try_from(now_ms.saturating_sub(self.queued_at_ms) / AGING_STEP_MS).unwrap_or(u8::MAX);
        self.priority.saturating_sub(steps).max(1)
    }
}

impl Priority {
    /// Runtime operations a host sends, such as status reads.
    pub const INTERACTIVE: u8 = DEFAULT_PRIORITY;

    /// Status polls for invocations this gateway tracks as active.
    pub const INVOCATION: u8 = 160;

    /// Liveness checks of registered nodes.
    pub const MAINTENANCE: u8 = 192;

    /// Broadcast discovery sweeps and describes of unregistered nodes.
    pub const DISCOVERY: u8 = 224;
}

impl Sweep {
    const fn answered_by(&self, record: &NodeRecord) -> bool {
        record.last_seen_ms > self.started
    }
}

impl DiscoverySchedule {
    const fn new() -> Self {
        Self {
            due: 0,
            settled: 0,
            sweep: None,
            host_quiet_until: 0,
        }
    }

    const fn interval_ms(&self, registered: usize, now_ms: u64) -> u64 {
        if registered == 0 || now_ms < self.settled { DISCOVERY_SEARCH_INTERVAL_MS } else { DISCOVERY_SETTLED_INTERVAL_MS }
    }

    /// When the next sweep may start: once due and the host is quiet, or once it has waited the longest it may.
    const fn start_ms(&self) -> u64 {
        let postponed = if self.host_quiet_until > self.due { self.host_quiet_until } else { self.due };
        let latest = self.due.saturating_add(DISCOVERY_MAX_POSTPONE_MS);
        if postponed < latest { postponed } else { latest }
    }

    const fn is_due(&self, now_ms: u64) -> bool {
        now_ms >= self.start_ms()
    }

    const fn host_active(&mut self, now_ms: u64) {
        self.host_quiet_until = now_ms.saturating_add(DISCOVERY_HOST_QUIET_MS);
    }

    const fn settle_from(&mut self, now_ms: u64) {
        self.settled = now_ms.saturating_add(DISCOVERY_SETTLE_WINDOW_MS);
    }

    fn sweep(&self, now_ms: u64) -> Option<Sweep> {
        self.sweep.filter(|sweep| now_ms < sweep.ends)
    }

    const fn defer(&mut self, registered: usize, now_ms: u64) {
        self.due = now_ms.saturating_add(self.interval_ms(registered, now_ms));
    }
}

impl<const NODES: usize, const QUEUED: usize> GatewayCore<NODES, QUEUED> {
    #[must_use]
    pub const fn new(maintenance_interval_ms: u64) -> Self {
        Self {
            nodes: [const { None }; NODES],
            requests: [const { None }; QUEUED],
            invocations: InvocationCache::new(),
            discovery: DiscoverySchedule::new(),
            maintenance_interval_ms,
            enqueue_order: 1,
            service_order: 1,
        }
    }

    #[must_use]
    pub const fn invocations(&self) -> &InvocationCache {
        &self.invocations
    }

    pub const fn invocations_mut(&mut self) -> &mut InvocationCache {
        &mut self.invocations
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        self.nodes.iter().flatten().count()
    }

    #[must_use]
    pub fn contains(&self, node: NodeId) -> bool {
        self.node_index(node).is_some()
    }

    #[must_use]
    pub fn nodes(&self, after: Option<NodeId>, gateway: &NodeSummary, now_ms: u64) -> NodePage {
        let mut nodes = heapless::Vec::<NodeSummary, NODE_PAGE_SIZE>::new();
        let mut cursor = after.map_or(0, |node| node.0);
        while !nodes.is_full() {
            let mut candidate_id = (gateway.info.id.0 > cursor).then_some(gateway.info.id.0);
            for info in self.nodes.iter().flatten().map(|record| &record.description.info) {
                if info.id.0 > cursor && candidate_id.is_none_or(|current| info.id.0 < current) {
                    candidate_id = Some(info.id.0);
                }
            }
            let Some(id) = candidate_id else {
                break;
            };
            cursor = id;
            let summary = if id == gateway.info.id.0 {
                gateway.clone()
            } else {
                self.nodes
                    .iter()
                    .flatten()
                    .find(|record| record.description.info.id.0 == id)
                    .map(|record| NodeSummary {
                        info: record.description.info.clone(),

                        silent_for_s: silence_seconds(now_ms, record.last_seen_ms),
                    })
                    .expect("candidate id was just selected from this same registry")
            };
            // The loop guard guarantees capacity for this push.
            let _ = nodes.push(summary);
        }
        let has_more = gateway.info.id.0 > cursor || self.nodes.iter().flatten().any(|record| record.description.info.id.0 > cursor);
        NodePage {
            nodes,
            next_after: has_more.then_some(NodeId(cursor)),
        }
    }

    #[must_use]
    pub fn node(&self, node: NodeId) -> Option<&NodeRecord> {
        self.node_index(node).and_then(|index| self.nodes[index].as_ref())
    }

    pub fn register(&mut self, description: NodeDescription, now_ms: u64) -> Result<(), Error> {
        if let Some(index) = self.node_index(description.info.id) {
            if let Some(record) = &mut self.nodes[index] {
                record.description = description;
                record.last_seen_ms = now_ms;
            }
            return Ok(());
        }

        let Some(index) = self.nodes.iter().position(Option::is_none) else {
            return Err(Error::RegistryFull);
        };
        let phase = maintenance_phase(description.info.id, self.maintenance_interval_ms);
        self.discovery.settle_from(now_ms);
        self.nodes[index] = Some(NodeRecord {
            description,
            session: SessionId::UNKNOWN,
            acknowledged_event: EventId(0),
            last_seen_ms: now_ms,
            maintenance_due_ms: now_ms.saturating_add(phase),
            consecutive_failures: 0,
            answered_ms: 0,
            answered_late: false,
            next_request_id: RequestId(1),
            last_served_order: 0,
        });
        Ok(())
    }

    pub fn absorb_discovery(
        &mut self, description: NodeDescription, session: SessionId, event: EventId, request_id: RequestId, now_ms: u64,
    ) -> Result<DiscoveryOutcome, Error> {
        let node = description.info.id;
        if self.contains(node) {
            self.register(description, now_ms)?;
            self.node_mut(node)?.consecutive_failures = 0;
            return Ok(DiscoveryOutcome::LivenessRefreshed);
        }
        self.register(description, now_ms)?;
        let _ = self.observe_cursor(node, session, event, now_ms);
        let _ = self.continue_after_request(node, request_id);
        let _ = self.enqueue(ScheduledRequest::new(
            node,
            Request::Node(wire_node::Request::Status(wire_node::Status)),
            Priority::MAINTENANCE,
            now_ms,
        ));
        Ok(DiscoveryOutcome::Enrolled)
    }

    pub fn allocate_request_id(&mut self, node: NodeId) -> Result<RequestId, Error> {
        let record = self.node_mut(node)?;
        let request_id = record.next_request_id;
        record.next_request_id.0 = record.next_request_id.0.wrapping_add(1).max(1);
        Ok(request_id)
    }

    pub fn continue_after_request(&mut self, node: NodeId, request_id: RequestId) -> Result<(), Error> {
        self.node_mut(node)?.next_request_id = RequestId(request_id.0.wrapping_add(1).max(1));
        Ok(())
    }

    pub fn acknowledgement(&self, node: NodeId) -> Result<(SessionId, EventId), Error> {
        let record = self.node(node).ok_or(Error::UnknownNode)?;
        Ok((record.session, record.acknowledged_event))
    }

    pub fn observe_cursor(&mut self, node: NodeId, session: SessionId, event: EventId, now_ms: u64) -> Result<bool, Error> {
        let interval = self.maintenance_interval_ms;
        let record = self.node_mut(node)?;
        let session_changed = record.session != session;
        if session_changed {
            record.session = session;
            record.acknowledged_event = EventId(0);
        }
        if event.0 > record.acknowledged_event.0 {
            record.acknowledged_event = event;
        }
        record.last_seen_ms = now_ms;
        record.maintenance_due_ms = now_ms.saturating_add(interval);
        record.consecutive_failures = 0;
        Ok(session_changed)
    }

    pub fn observe_answer(&mut self, node: NodeId, late: bool, now_ms: u64) -> Result<(), Error> {
        let record = self.node_mut(node)?;
        record.answered_ms = now_ms;
        record.answered_late = late;
        Ok(())
    }

    pub fn observe_failure(&mut self, node: NodeId, now_ms: u64) -> Result<FailureOutcome, Error> {
        let interval = self.maintenance_interval_ms;
        let index = self.node_index(node).ok_or(Error::UnknownNode)?;
        let record = self.nodes[index].as_mut().unwrap();
        record.consecutive_failures = record.consecutive_failures.saturating_add(1);
        record.maintenance_due_ms = now_ms.saturating_add(recheck_delay_ms(record.consecutive_failures, interval));
        let silent_ms = now_ms.saturating_sub(record.last_seen_ms);
        if record.consecutive_failures < CONSECUTIVE_FAILURE_EVICTION_THRESHOLD || silent_ms < EVICTION_SILENCE_MS {
            return Ok(FailureOutcome::Retained);
        }
        self.nodes[index] = None;
        self.invocations.clear_node(node);
        Ok(FailureOutcome::Evicted)
    }

    #[must_use]
    pub fn due_maintenance(&self, now_ms: u64) -> Option<NodeId> {
        self.nodes
            .iter()
            .flatten()
            .filter(|record| record.maintenance_due_ms <= now_ms && self.discovery.sweep(now_ms).is_none())
            .min_by_key(|record| (record.maintenance_due_ms, record.last_served_order))
            .map(|record| record.description.info.id)
    }

    #[must_use]
    pub const fn due_discovery(&self, now_ms: u64) -> bool {
        self.discovery.is_due(now_ms)
    }

    /// Notes a host request, which holds a due discovery sweep back until the host goes quiet.
    pub const fn observe_host_request(&mut self, now_ms: u64) {
        self.discovery.host_active(now_ms);
    }

    /// Opens the collection window of the sweep just sent.
    pub const fn begin_sweep(&mut self, request_id: RequestId, now_ms: u64) {
        self.discovery.sweep = Some(Sweep {
            request_id,
            started: now_ms,
            ends: now_ms.saturating_add(DISCOVERY_COLLECTION_WINDOW_MS),
            exclusive: now_ms < self.discovery.host_quiet_until,
        });
    }

    /// Whether `request_id` names the sweep still collecting answers.
    #[must_use]
    pub fn collects(&self, request_id: RequestId, now_ms: u64) -> bool {
        self.discovery.sweep(now_ms).is_some_and(|sweep| sweep.request_id == request_id)
    }

    /// How long the next receive of the open sweep lasts. An answer ends a receive, so a host request only needs a
    /// shorter one when no more answers are expected.
    #[must_use]
    pub fn sweep_receive_ms(&self, now_ms: u64) -> Option<u64> {
        let sweep = self.discovery.sweep(now_ms)?;
        let remaining = sweep.ends - now_ms;
        let answered = self.node_count() > 0 && self.nodes.iter().flatten().all(|record| sweep.answered_by(record));
        Some(if answered && !sweep.exclusive { remaining.min(DISCOVERY_SLICE_MS) } else { remaining })
    }

    /// Whether `request` may go out now. An open sweep holds back all but the host's requests to nodes that answered it:
    /// a node hears nothing between a sweep and its own answer, and background work would talk over the others' answers.
    fn is_ready(&self, request: &ScheduledRequest, now_ms: u64) -> bool {
        self.discovery.sweep(now_ms).is_none_or(|sweep| {
            !sweep.exclusive && request.reply.is_some() && self.node(request.node).is_some_and(|record| sweep.answered_by(record))
        })
    }

    pub fn defer_discovery(&mut self, now_ms: u64) {
        let registered = self.node_count();
        self.discovery.defer(registered, now_ms);
    }

    pub fn bring_maintenance_forward(&mut self, node: NodeId, due_ms: u64) -> Result<(), Error> {
        let record = self.node_mut(node)?;
        record.maintenance_due_ms = record.maintenance_due_ms.min(due_ms);
        Ok(())
    }

    pub fn enqueue(&mut self, mut request: ScheduledRequest) -> Result<(), Error> {
        let occupied = self.requests.iter().flatten().count();
        let reserve = RESERVED_EMERGENCY_SLOTS.min(QUEUED);
        if request.priority >= URGENT_PRIORITY && occupied >= QUEUED.saturating_sub(reserve) {
            return Err(Error::QueueFull);
        }
        let Some(slot) = self.requests.iter_mut().find(|slot| slot.is_none()) else {
            return Err(Error::QueueFull);
        };
        request.order = self.enqueue_order;
        self.enqueue_order = self.enqueue_order.wrapping_add(1).max(1);
        *slot = Some(request);
        Ok(())
    }

    pub fn enqueue_checked(&mut self, request: ScheduledRequest) -> Result<(), Error> {
        let needed = admission_capacity(&request.request);
        if needed > 0 && !self.invocations.has_capacity_for(needed) {
            return Err(Error::InvocationRegistryFull);
        }
        self.enqueue(request)
    }

    /// Takes the request with the best aged priority; equal ones go oldest first, then to the node served longest ago.
    pub fn take_next(&mut self, now_ms: u64) -> Option<ScheduledRequest> {
        let queued = self.requests.iter().enumerate().filter_map(|(index, request)| Some((index, request.as_ref()?)));
        let (selected, _) = queued.filter(|(_, request)| self.is_ready(request, now_ms)).min_by_key(|(_, request)| {
            let served = self.node(request.node).map_or(u32::MAX, |record| record.last_served_order);
            (request.effective_priority(now_ms), request.queued_at_ms, served, request.order)
        })?;
        self.requests[selected].take()
    }

    pub fn mark_served(&mut self, node: NodeId) -> Result<(), Error> {
        let order = self.service_order;
        self.service_order = self.service_order.wrapping_add(1).max(1);
        self.node_mut(node)?.last_served_order = order;
        Ok(())
    }

    fn node_index(&self, node: NodeId) -> Option<usize> {
        self.nodes.iter().position(|record| record.as_ref().is_some_and(|record| record.description.info.id == node))
    }

    fn node_mut(&mut self, node: NodeId) -> Result<&mut NodeRecord, Error> {
        let index = self.node_index(node).ok_or(Error::UnknownNode)?;
        Ok(self.nodes[index].as_mut().unwrap())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/// The invocations a request may start: every operation call is exactly one.
const fn admission_capacity(request: &Request) -> usize {
    match request {
        Request::Operation(_) => 1,
        _ => 0,
    }
}

fn maintenance_phase(node: NodeId, interval_ms: u64) -> u64 {
    if interval_ms == 0 {
        return 0;
    }
    u64::from(node.0).wrapping_mul(2_654_435_761).wrapping_rem(interval_ms)
}

/// The wait before the next poll of a node that has missed `failures` polls in a row.
fn recheck_delay_ms(failures: u8, interval_ms: u64) -> u64 {
    let doublings = u32::from(failures.saturating_sub(1)).min(16);
    MAINTENANCE_RECHECK_MS.saturating_mul(1 << doublings).min(interval_ms)
}

fn silence_seconds(now_ms: u64, last_seen_ms: u64) -> u16 {
    u16::try_from(now_ms.saturating_sub(last_seen_ms) / 1_000).unwrap_or(u16::MAX)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::{
        node::{self, NodeInfo, RUNTIME_VERSION},
        testing::motion,
    };

    use super::*;
    use crate::testing::motion_request;
    use hyphos_protocol::node::LaneId;

    fn active(invocation: InvocationId) -> InvocationSnapshot {
        InvocationSnapshot::active(invocation, 0x40, LaneSet::one(LaneId(0)))
    }

    fn info(id: u32) -> NodeInfo {
        NodeInfo {
            identifier: hyphos_protocol::nodes::node_identifier("hyphos.sidecar").unwrap(),
            id: NodeId(id),
            firmware: RUNTIME_VERSION,
        }
    }

    fn description(id: u32) -> NodeDescription {
        NodeDescription {
            info: info(id),
            label: "Sidecar".try_into().unwrap(),
            peripherals: heapless::Vec::new(),
            operations: hyphos_protocol::operation::OperationSet::EMPTY,
        }
    }

    fn poll(node: NodeId, priority: u8) -> ScheduledRequest {
        ScheduledRequest::new(node, Request::Node(node::Request::Poll(node::Poll)), priority, 0)
    }

    #[test]
    fn invocation_cache_events() {
        let node = NodeId(566_114);
        let invocation = InvocationId(42);
        let mut cache = InvocationCache::<2>::new();
        cache.accepted(node, active(invocation), 10).unwrap();
        assert!(cache.has_active(node));
        assert_eq!(cache.status(node, invocation), Some(active(invocation)));
        cache.terminal(node, invocation, InvocationState::Completed, 20);
        assert!(!cache.has_active(node));
        assert_eq!(cache.status(node, invocation).unwrap().state, InvocationState::Completed);
    }

    #[test]
    fn terminal_invocations_invocations() {
        let node = NodeId(566_114);
        let mut cache = InvocationCache::<2>::new();
        cache.accepted(node, active(InvocationId(1)), 1).unwrap();
        cache.accepted(node, active(InvocationId(2)), 2).unwrap();
        cache.terminal(node, InvocationId(1), InvocationState::Completed, 3);
        cache.accepted(node, active(InvocationId(3)), 4).unwrap();
        assert!(cache.status(node, InvocationId(1)).is_none());
        assert!(cache.status(node, InvocationId(2)).is_some());
        assert!(cache.status(node, InvocationId(3)).is_some());
    }

    #[test]
    fn capacity_pressure_active() {
        let node = NodeId(566_114);
        let mut cache = InvocationCache::<MAX_TRACKED_INVOCATIONS>::new();

        // The two channels a real sweep drives concurrently: accepted first
        // and never completed for the rest of this test.
        let active_a = InvocationId(1);
        let active_b = InvocationId(2);
        cache.accepted(node, active(active_a), 0).unwrap();
        cache.accepted(node, active(active_b), 0).unwrap();

        // Fill every remaining slot with terminal churn from "earlier
        // cycles", each stamped with a distinct `updated_ms` so eviction
        // order is meaningful.
        for id in 3..=u32::try_from(MAX_TRACKED_INVOCATIONS).unwrap() {
            let invocation = InvocationId(id);
            cache.accepted(node, active(invocation), u64::from(id)).unwrap();
            cache.terminal(node, invocation, InvocationState::Completed, u64::from(id));
        }

        // The cache is now completely full. Accepting far more than
        // capacity again must keep succeeding by evicting terminal
        // entries -- never the two still-Active ones, and never failing
        // with the registry full.
        let next = u32::try_from(MAX_TRACKED_INVOCATIONS).unwrap() + 1;
        for id in next..next + 200 {
            let invocation = InvocationId(id);
            cache.accepted(node, active(invocation), u64::from(id)).unwrap();
            cache.terminal(node, invocation, InvocationState::Completed, u64::from(id));

            assert_eq!(cache.status(node, active_a).unwrap().state, InvocationState::Active, "invocation {id} evicted an active entry");
            assert_eq!(cache.status(node, active_b).unwrap().state, InvocationState::Active, "invocation {id} evicted an active entry");
        }
        assert!(cache.has_active(node));
    }

    #[test]
    fn call_needs_tracking_slot() {
        let node = NodeId(566_114);
        let mut coordinator: GatewayCore = GatewayCore::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();

        // Every operation call is one invocation, so a call needs one free tracking slot before it is forwarded.
        for id in 1..=u32::try_from(MAX_TRACKED_INVOCATIONS).unwrap() {
            coordinator.invocations_mut().accepted(node, active(InvocationId(id)), 0).unwrap();
        }
        assert!(!coordinator.invocations().has_capacity_for(1));
        let move_to = |coordinator: &mut GatewayCore| {
            coordinator.enqueue_checked(ScheduledRequest::new(
                node,
                motion_request::<motion::MoveTo>(&motion::MoveTo {
                    lane: LaneId(1),
                    target: motion::Target::Rotational { microdegrees: 0 },
                    settings: motion::Settings::default(),
                }),
                Priority::INTERACTIVE,
                0,
            ))
        };
        assert_eq!(move_to(&mut coordinator), Err(Error::InvocationRegistryFull));
        assert!(coordinator.take_next(0).is_none(), "a refused call must never reach the scheduling queue");

        coordinator.invocations_mut().terminal(node, InvocationId(1), InvocationState::Completed, 1);
        assert!(move_to(&mut coordinator).is_ok());
        assert!(coordinator.take_next(0).is_some());
    }

    #[test]
    fn aging_promotes_waiting() {
        let node = NodeId(566_114);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.enqueue(poll(node, Priority::DISCOVERY)).unwrap();
        // A fresh interactive request outranks waiting discovery, until the discovery has aged past it.
        let mut fresh = poll(node, Priority::INTERACTIVE);
        fresh.queued_at_ms = 25_000;
        coordinator.enqueue(fresh.clone()).unwrap();
        assert_eq!(coordinator.take_next(25_000).unwrap().priority, Priority::DISCOVERY);
        let mut fresh_discovery = poll(node, Priority::DISCOVERY);
        fresh_discovery.queued_at_ms = 25_000;
        coordinator.enqueue(fresh_discovery).unwrap();
        assert_eq!(coordinator.take_next(25_000).unwrap().priority, Priority::INTERACTIVE);
        assert_eq!(fresh.effective_priority(25_000 + 250 * 200), 1);
    }

    #[test]
    fn registry_holds_maximum() {
        let mut coordinator = GatewayCore::<MAX_MANAGED_NODES, 4>::new(10_000);
        for offset in 0..MAX_MANAGED_NODES {
            coordinator.register(description(100_000 + u32::try_from(offset).unwrap()), 0).unwrap();
        }
        assert_eq!(coordinator.node_count(), MAX_MANAGED_NODES);
        assert_eq!(coordinator.register(description(999_999), 0), Err(Error::RegistryFull));
    }

    #[test]
    fn node_pages_registry() {
        let mut core = GatewayCore::<4, 1>::new(10_000);
        core.register(description(400_004), 0).unwrap();
        core.register(description(200_002), 0).unwrap();
        core.register(NodeDescription { ..description(300_003) }, 0).unwrap();
        core.register(description(500_005), 0).unwrap();
        // v7: the gateway's own roster entry carries capabilities resolved
        // by the caller (`mesh::coordinator::node_summary`), not queried
        // here -- `nodes()` never touches the network either way.
        let gateway = NodeSummary { info: info(100_001), silent_for_s: 0 };

        let first = core.nodes(None, &gateway, 0);
        let ids: heapless::Vec<NodeId, NODE_PAGE_SIZE> = first.nodes.iter().map(|node| node.info.id).collect();
        assert_eq!(ids.as_slice(), &[NodeId(100_001), NodeId(200_002), NodeId(300_003), NodeId(400_004),]);

        assert_eq!(first.next_after, Some(NodeId(400_004)));

        let second = core.nodes(first.next_after, &gateway, 0);
        assert_eq!(second.nodes[0].info.id, NodeId(500_005));
        assert_eq!(second.next_after, None);
    }

    #[test]
    fn node_pages_time() {
        let mut core = GatewayCore::<2, 1>::new(10_000);
        core.register(description(200_002), 1_000).unwrap();
        let gateway = NodeSummary {
            info: info(100_001),

            // Never actually silent from itself; asserted unchanged below to
            // prove `nodes()` never recomputes the gateway's own entry.
            silent_for_s: 0,
        };

        let page = core.nodes(None, &gateway, 13_000);
        assert_eq!(page.nodes[0].info.id, NodeId(100_001));
        assert_eq!(page.nodes[0].silent_for_s, 0, "the gateway's own entry passes through whatever the caller supplied");
        assert_eq!(page.nodes[1].info.id, NodeId(200_002));
        assert_eq!(page.nodes[1].silent_for_s, 12, "silence is (now_ms - last_seen_ms) in whole seconds, resolved at response time");
    }

    #[test]
    fn sequential_ids_deadlines() {
        let interval_ms = 10_000;
        let mut coordinator = GatewayCore::<MAX_MANAGED_NODES, 4>::new(interval_ms);
        let mut deadlines = [0_u64; MAX_MANAGED_NODES];
        for (offset, deadline) in deadlines.iter_mut().enumerate() {
            let node = 100_000 + u32::try_from(offset).unwrap();
            coordinator.register(description(node), 0).unwrap();
            *deadline = coordinator.node(NodeId(node)).unwrap().maintenance_due_ms;
        }
        deadlines.sort_unstable();
        assert!(deadlines.windows(2).all(|pair| pair[0] != pair[1]));
        // A flat millisecond bound only made sense against the discarded
        // 100-node ceiling's much denser sequential-id spread; expressed
        // relationally instead, no adjacent pair may sit further apart than
        // four times the uniform average spacing for however many nodes
        // `MAX_MANAGED_NODES` actually allows.
        let average_gap_ms = interval_ms / u64::try_from(MAX_MANAGED_NODES).unwrap();
        assert!(deadlines.windows(2).all(|pair| pair[1].saturating_sub(pair[0]) <= 4 * average_gap_ms));
    }

    #[test]
    fn new_boot_cursor() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 2>::new(10_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.observe_cursor(node, SessionId(10), EventId(9), 5).unwrap();
        assert_eq!(coordinator.acknowledgement(node).unwrap().1, EventId(9));

        assert!(coordinator.observe_cursor(node, SessionId(11), EventId(0), 10).unwrap());
        assert_eq!(coordinator.acknowledgement(node).unwrap(), (SessionId(11), EventId(0)));
    }

    #[test]
    fn absorbing_new_poll() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(10_000);
        assert_eq!(
            coordinator.absorb_discovery(description(node.0), SessionId(7), EventId(0), RequestId(1), 5,).unwrap(),
            DiscoveryOutcome::Enrolled
        );

        assert!(coordinator.contains(node));
        assert_eq!(coordinator.acknowledgement(node).unwrap(), (SessionId(7), EventId(0)));
        let scheduled = coordinator.take_next(5).unwrap();
        assert_eq!(scheduled.node, node);
        assert_eq!(scheduled.priority, Priority::MAINTENANCE);
        assert_eq!(scheduled.request, Request::Node(node::Request::Status(node::Status)));
    }

    #[test]
    fn absorbing_node_poll() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(10_000);
        coordinator.absorb_discovery(description(node.0), SessionId(7), EventId(0), RequestId(1), 5).unwrap();
        // A second response heard for the same node inside the same
        // collection window is a liveness refresh, not a new enrollment.
        assert_eq!(
            coordinator.absorb_discovery(description(node.0), SessionId(7), EventId(0), RequestId(1), 6,).unwrap(),
            DiscoveryOutcome::LivenessRefreshed
        );

        coordinator.take_next(6).unwrap();
        assert!(coordinator.take_next(6).is_none());
    }

    #[test]
    fn broadcast_reply_state() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.observe_cursor(node, SessionId(42), EventId(7), 0).unwrap();
        coordinator.invocations_mut().accepted(node, active(InvocationId(1)), 0).unwrap();
        // A prior failed exchange, still below the eviction threshold: a
        // heard broadcast reply is proof of life and should clear it.
        coordinator.observe_failure(node, 1).unwrap();

        // Absorbing a broadcast reply from this already-known node, exactly
        // as `mesh::coordinator::absorb_broadcast_response` does for every
        // response heard during one collection window.
        let outcome = coordinator.absorb_discovery(description(node.0), SessionId(42), EventId(0), RequestId(9), 2_000).unwrap();

        assert_eq!(outcome, DiscoveryOutcome::LivenessRefreshed);
        assert_eq!(
            coordinator.acknowledgement(node).unwrap(),
            (SessionId(42), EventId(7)),
            "the event cursor must be untouched by a broadcast echo"
        );
        assert!(
            coordinator.invocations().status(node, InvocationId(1)).is_some(),
            "a broadcast echo from an already-registered node must not clear its tracked invocations"
        );
        assert!(coordinator.invocations().has_active(node));
        assert_eq!(coordinator.node(node).unwrap().last_seen_ms, 2_000);
        assert_eq!(coordinator.node(node).unwrap().consecutive_failures, 0);
    }

    #[test]
    fn enrollment_request_command() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<1, 1>::new(10_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.continue_after_request(node, RequestId(41)).unwrap();
        assert_eq!(coordinator.allocate_request_id(node), Ok(RequestId(42)));
    }

    #[test]
    fn request_ids_zero() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<1, 1>::new(10_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.node_mut(node).unwrap().next_request_id = RequestId(u32::MAX);

        assert_eq!(coordinator.allocate_request_id(node), Ok(RequestId(u32::MAX)));
        assert_eq!(coordinator.allocate_request_id(node), Ok(RequestId(1)));
    }

    #[test]
    fn emergency_capacity_reserved() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<1, 4>::new(10_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.enqueue(poll(node, Priority::MAINTENANCE)).unwrap();
        coordinator.enqueue(poll(node, Priority::MAINTENANCE)).unwrap();
        assert_eq!(coordinator.enqueue(poll(node, Priority::MAINTENANCE)), Err(Error::QueueFull));
        coordinator.enqueue(poll(node, 16)).unwrap();
        coordinator.enqueue(poll(node, 16)).unwrap();
    }

    #[test]
    fn priority_precedes_order() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<1, 4>::new(10_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.enqueue(poll(node, Priority::MAINTENANCE)).unwrap();
        coordinator.enqueue(poll(node, Priority::INTERACTIVE)).unwrap();
        assert_eq!(coordinator.take_next(0).unwrap().priority, Priority::INTERACTIVE);
    }

    #[test]
    fn selected_job_token() {
        let node = NodeId(100_001);
        let mut core = GatewayCore::<1, 4>::new(10_000);
        core.register(description(node.0), 0).unwrap();
        core.enqueue(poll(node, Priority::INTERACTIVE).with_reply(RequestId(42))).unwrap();

        assert_eq!(core.take_next(0).unwrap().reply, Some(RequestId(42)));
    }

    #[test]
    fn discovery_searches_empty() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        assert!(coordinator.due_discovery(0));

        coordinator.defer_discovery(0);
        assert!(!coordinator.due_discovery(DISCOVERY_SEARCH_INTERVAL_MS - 1));
        assert!(coordinator.due_discovery(DISCOVERY_SEARCH_INTERVAL_MS));
        assert_eq!(coordinator.discovery.start_ms(), DISCOVERY_SEARCH_INTERVAL_MS);
    }

    #[test]
    fn discovery_waits_host() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.defer_discovery(0);
        let due = DISCOVERY_SEARCH_INTERVAL_MS;
        coordinator.observe_host_request(due - 1);

        // A host still calling holds the due sweep back until it goes quiet.
        assert!(!coordinator.due_discovery(due));
        assert_eq!(coordinator.discovery.start_ms(), due - 1 + DISCOVERY_HOST_QUIET_MS);
        assert!(coordinator.due_discovery(due - 1 + DISCOVERY_HOST_QUIET_MS));
    }

    #[test]
    fn discovery_postpone_bounded() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.defer_discovery(0);
        let due = DISCOVERY_SEARCH_INTERVAL_MS;
        let latest = due + DISCOVERY_MAX_POSTPONE_MS;

        // A host that never pauses still lets the sweep run once it has waited the longest it may.
        coordinator.observe_host_request(latest - 1);
        assert!(!coordinator.due_discovery(latest - 1));
        assert_eq!(coordinator.discovery.start_ms(), latest);
        assert!(coordinator.due_discovery(latest));
    }

    #[test]
    fn forced_sweep_keeps_radio() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.observe_host_request(1_000);
        coordinator.begin_sweep(RequestId(1), 1_001);
        coordinator.register(description(node.0), 1_100).unwrap();
        coordinator.enqueue(poll(node, Priority::INTERACTIVE).with_reply(RequestId(5))).unwrap();

        // The host never went quiet, so even an answered node waits: the sweep is how new ones get in.
        let ends = 1_001 + DISCOVERY_COLLECTION_WINDOW_MS;
        assert!(coordinator.take_next(ends - 1).is_none());
        assert_eq!(coordinator.sweep_receive_ms(1_101), Some(ends - 1_101));
        assert!(coordinator.take_next(ends).is_some());
    }

    #[test]
    fn sweep_listens_unbroken() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(100_001), 0).unwrap();
        coordinator.register(description(100_002), 0).unwrap();
        coordinator.begin_sweep(RequestId(1), 1_000);

        // An answer that starts between two receives is lost, so there is one receive while answers are expected.
        let ends = 1_000 + DISCOVERY_COLLECTION_WINDOW_MS;
        assert_eq!(coordinator.sweep_receive_ms(1_000), Some(DISCOVERY_COLLECTION_WINDOW_MS));
        coordinator.register(description(100_001), 1_100).unwrap();
        assert_eq!(coordinator.sweep_receive_ms(1_100), Some(ends - 1_100));
        coordinator.register(description(100_002), 1_200).unwrap();
        assert_eq!(coordinator.sweep_receive_ms(1_200), Some(DISCOVERY_SLICE_MS));
        assert_eq!(coordinator.sweep_receive_ms(ends - 1), Some(1));
        assert_eq!(coordinator.sweep_receive_ms(ends), None);
    }

    #[test]
    fn discovery_ignores_earlier_host() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.observe_host_request(0);
        coordinator.defer_discovery(DISCOVERY_HOST_QUIET_MS);

        // Host traffic that ended before the sweep fell due does not delay it.
        assert!(coordinator.due_discovery(DISCOVERY_HOST_QUIET_MS + DISCOVERY_SEARCH_INTERVAL_MS));
    }

    #[test]
    fn discovery_backs_settled() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(100_001), 0).unwrap();

        // The settling window keeps searching so a batch powered together
        // enrolls without waiting a settled interval each.
        assert_eq!(
            coordinator.discovery.interval_ms(coordinator.node_count(), DISCOVERY_SETTLE_WINDOW_MS - 1),
            DISCOVERY_SEARCH_INTERVAL_MS
        );

        let settled = DISCOVERY_SETTLE_WINDOW_MS;
        assert_eq!(coordinator.discovery.interval_ms(coordinator.node_count(), settled), DISCOVERY_SETTLED_INTERVAL_MS);
        coordinator.defer_discovery(settled);
        assert!(!coordinator.due_discovery(settled + DISCOVERY_SETTLED_INTERVAL_MS - 1));
        assert!(coordinator.due_discovery(settled + DISCOVERY_SETTLED_INTERVAL_MS));
        const { assert!(DISCOVERY_SETTLED_INTERVAL_MS >= DISCOVERY_SEARCH_INTERVAL_MS * 10) }
    }

    #[test]
    fn newly_enrolled_window() {
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(100_001), 0).unwrap();
        let settled = DISCOVERY_SETTLE_WINDOW_MS;
        assert_eq!(coordinator.discovery.interval_ms(coordinator.node_count(), settled), DISCOVERY_SETTLED_INTERVAL_MS);

        coordinator.register(description(100_002), settled).unwrap();
        assert_eq!(coordinator.discovery.interval_ms(coordinator.node_count(), settled), DISCOVERY_SEARCH_INTERVAL_MS);

        // A refreshed description is not a new enrollment.
        let reopened = settled + DISCOVERY_SETTLE_WINDOW_MS;
        coordinator.register(description(100_002), reopened).unwrap();
        assert_eq!(coordinator.discovery.interval_ms(coordinator.node_count(), reopened), DISCOVERY_SETTLED_INTERVAL_MS);
    }

    #[test]
    fn discovery_recovers_empties() {
        let mut schedule = DiscoverySchedule::new();
        schedule.settle_from(0);
        let settled = DISCOVERY_SETTLE_WINDOW_MS;
        assert_eq!(schedule.interval_ms(1, settled), DISCOVERY_SETTLED_INTERVAL_MS);
        assert_eq!(schedule.interval_ms(0, settled), DISCOVERY_SEARCH_INTERVAL_MS);

        schedule.defer(0, settled);
        assert!(schedule.is_due(settled + DISCOVERY_SEARCH_INTERVAL_MS));
    }

    #[test]
    fn discovery_never_work() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<1, 8>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.enqueue(poll(node, Priority::DISCOVERY)).unwrap();
        coordinator.enqueue(poll(node, Priority::MAINTENANCE)).unwrap();
        coordinator.enqueue(poll(node, Priority::INTERACTIVE)).unwrap();

        assert_eq!(coordinator.take_next(0).unwrap().priority, Priority::INTERACTIVE);
        assert_eq!(coordinator.take_next(0).unwrap().priority, Priority::MAINTENANCE);
        assert_eq!(coordinator.take_next(0).unwrap().priority, Priority::DISCOVERY);
    }

    #[test]
    fn equal_priority_node() {
        let first = NodeId(100_001);
        let second = NodeId(100_002);
        let mut coordinator = GatewayCore::<2, 4>::new(10_000);
        coordinator.register(description(first.0), 0).unwrap();
        coordinator.register(description(second.0), 0).unwrap();
        coordinator.mark_served(first).unwrap();
        coordinator.enqueue(poll(first, Priority::MAINTENANCE)).unwrap();
        coordinator.enqueue(poll(second, Priority::MAINTENANCE)).unwrap();
        assert_eq!(coordinator.take_next(0).unwrap().node, second);
    }

    #[test]
    fn rapid_fire_evict() {
        // Simulates the real fast path this eviction bound must survive: an
        // active tracked invocation is re-polled roughly every 250ms under
        // the INTERACTIVE policy's ~680ms failed-exchange budget, so the
        // failure count alone would cross the threshold within seconds.
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.invocations_mut().accepted(node, active(InvocationId(1)), 0).unwrap();

        let mut now_ms = 0;
        for _ in 0..50 {
            now_ms += 680;
            assert_eq!(coordinator.observe_failure(node, now_ms).unwrap(), FailureOutcome::Retained);
        }

        // 50 * 680ms is ~34s, far past the failure-count threshold but far
        // short of EVICTION_SILENCE_MS: the node stays registered, so a
        // caller still gets Unavailable (retryable) rather than a NotFound
        // it can never recover from mid-invocation.
        assert!(now_ms < EVICTION_SILENCE_MS);
        assert!(coordinator.contains(node));
        assert!(coordinator.invocations().has_active(node));
    }

    #[test]
    fn missed_poll_rechecks() {
        const MAINTENANCE_INTERVAL_MS: u64 = 30_000;
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(MAINTENANCE_INTERVAL_MS);
        coordinator.register(description(node.0), 0).unwrap();

        // A miss is retried after two seconds, doubling per miss up to the maintenance interval.
        let mut now_ms = 0;
        for expected in [2_000, 4_000, 8_000, 16_000, 30_000, 30_000] {
            coordinator.observe_failure(node, now_ms).unwrap();
            assert_eq!(coordinator.node(node).unwrap().maintenance_due_ms, now_ms + expected);
            now_ms += expected;
        }

        // An answer restores the normal cadence and the short first recheck.
        coordinator.observe_cursor(node, SessionId(1), EventId(0), now_ms).unwrap();
        assert_eq!(coordinator.node(node).unwrap().maintenance_due_ms, now_ms + MAINTENANCE_INTERVAL_MS);
        coordinator.observe_failure(node, now_ms).unwrap();
        assert_eq!(coordinator.node(node).unwrap().maintenance_due_ms, now_ms + MAINTENANCE_RECHECK_MS);
    }

    #[test]
    fn eviction_waits_crosses() {
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.register(description(node.0), 0).unwrap();

        // The failure count crosses the threshold almost immediately...
        let mut now_ms = 0;
        for _ in 0..CONSECUTIVE_FAILURE_EVICTION_THRESHOLD {
            now_ms += 100;
            assert_eq!(coordinator.observe_failure(node, now_ms).unwrap(), FailureOutcome::Retained);
        }
        assert!(coordinator.contains(node), "the failure count alone must never evict");

        // ...but eviction still waits for EVICTION_SILENCE_MS of wall-clock
        // silence measured from the node's last real response.
        assert_eq!(coordinator.observe_failure(node, EVICTION_SILENCE_MS - 1).unwrap(), FailureOutcome::Retained);
        assert!(coordinator.contains(node));

        assert_eq!(coordinator.observe_failure(node, EVICTION_SILENCE_MS).unwrap(), FailureOutcome::Evicted);
        assert!(!coordinator.contains(node));
    }

    #[test]
    fn node_that_rediscovered() {
        // Mirrors the gateway's real MAINTENANCE_INTERVAL_MS cadence
        // (coordinator/mod.rs): at that cadence the failure count and the
        // EVICTION_SILENCE_MS wall-clock gate cross together, eight failed
        // maintenance cycles apart.
        const MAINTENANCE_INTERVAL_MS: u64 = 30_000;
        let node = NodeId(100_001);
        let mut coordinator = GatewayCore::<2, 4>::new(MAINTENANCE_INTERVAL_MS);
        coordinator.register(description(node.0), 0).unwrap();
        coordinator.invocations_mut().accepted(node, active(InvocationId(1)), 0).unwrap();

        let mut now_ms = 0;
        for _ in 0..CONSECUTIVE_FAILURE_EVICTION_THRESHOLD - 1 {
            now_ms += MAINTENANCE_INTERVAL_MS;
            assert_eq!(coordinator.observe_failure(node, now_ms).unwrap(), FailureOutcome::Retained);
            assert!(coordinator.contains(node));
        }

        now_ms += MAINTENANCE_INTERVAL_MS;
        assert_eq!(coordinator.observe_failure(node, now_ms).unwrap(), FailureOutcome::Evicted);
        assert!(!coordinator.contains(node));
        assert_eq!(coordinator.node_count(), 0);
        assert!(coordinator.invocations().status(node, InvocationId(1)).is_none());
        assert!(!coordinator.invocations().has_active(node));

        // The freed identity is unregistered, not merely unreachable.
        assert_eq!(coordinator.observe_failure(node, now_ms), Err(Error::UnknownNode));

        // When the node answers a sweep again, it enrolls as genuinely new
        // and the discovery search window reopens for it.
        coordinator.register(description(node.0), now_ms).unwrap();
        assert!(coordinator.contains(node));
        assert_eq!(coordinator.discovery.interval_ms(coordinator.node_count(), now_ms), DISCOVERY_SEARCH_INTERVAL_MS);
    }

    #[test]
    fn freshly_accepted_reconciliation() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.invocations_mut().accepted(node, active(invocation), 0).unwrap();

        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS - 1), None);
    }

    #[test]
    fn invocation_active_due() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.invocations_mut().accepted(node, active(invocation), 0).unwrap();

        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS), Some(invocation));
    }

    #[test]
    fn reconciling_invocation_clock() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.invocations_mut().accepted(node, active(invocation), 0).unwrap();
        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS), Some(invocation));

        // A reconciliation attempt -- successful or not -- that confirms
        // the invocation is still Active touches `updated_ms`, so it does
        // not fire again on every single tick while genuinely still moving.
        coordinator.invocations_mut().accepted(node, active(invocation), RECONCILE_AFTER_MS).unwrap();
        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS + 1), None);
        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS + RECONCILE_AFTER_MS), Some(invocation));
    }

    #[test]
    fn terminal_invocation_never() {
        let node = NodeId(566_114);
        let invocation = InvocationId(1);
        let mut coordinator = GatewayCore::<2, 4>::new(30_000);
        coordinator.invocations_mut().accepted(node, active(invocation), 0).unwrap();
        coordinator.invocations_mut().terminal(node, invocation, InvocationState::Completed, 0);

        assert_eq!(coordinator.invocations().stale_active(node, RECONCILE_AFTER_MS * 10), None);
    }
}
