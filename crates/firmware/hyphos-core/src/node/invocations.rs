/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Invocations: admission in priority order, lane exclusion, cancellation, timeouts and settled history.
//
// Every operation call is one invocation. The runtime task runs a fixed pool of workers next to its request loop;
// each worker is one async state machine that the compiler sizes to the largest operation future, so invocations
// need neither an allocator nor a task per operation. Lanes are exclusion sets over those workers: invocations
// holding a common lane run one at a time, different lanes run at once.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::{
    cell::RefCell,
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
};

// Third Party Imports
use embassy_futures::select::{Either3, select3};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, signal::Signal, waitqueue::MultiWakerRegistration};
use embassy_time::{Duration, Instant, Timer};

// Local Imports
use super::{
    context::{ConfigCell, Context, Origin},
    definition::{Node, Operations},
};
use crate::diagnostics::Diagnostics;
use hyphos_protocol::{
    contract::Payload,
    error::Error,
    node::{InvocationId, InvocationSnapshot, InvocationState, LaneSet, NodeId, RequestId},
};

/* === Constants === */

/// Invocations that run at once on one node.
pub const WORKERS: usize = 4;

/// Admitted invocations waiting for a worker or their lanes.
pub const MAX_QUEUED: usize = 8;

/// Invocations a node tracks, settled ones included, so hosts can read their outcome.
pub const MAX_RECORDS: usize = 16;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

pub(crate) struct Invocations {
    state: RefCell<State>,
    workers: [Worker; WORKERS],
    changed: Signal<NoopRawMutex, ()>,
}

struct Worker {
    start: Signal<NoopRawMutex, Start>,
    first: Signal<NoopRawMutex, First>,
    cancel: Signal<NoopRawMutex, ()>,
}

/// An admitted call, as a worker starts it.
pub(crate) struct Start {
    id: InvocationId,
    index: u8,
    lanes: LaneSet,
    origin: Option<Origin>,
    request_id: Option<RequestId>,
    timeout: Option<Duration>,
    payload: Payload,
    // Whether the request loop waits for the first poll to answer the call.
    report: bool,
}

/// A call the request loop admits.
pub(crate) struct Call {
    pub(crate) index: u8,
    pub(crate) operation: u8,
    pub(crate) lanes: LaneSet,
    pub(crate) priority: u8,
    pub(crate) timeout: Option<Duration>,
    pub(crate) origin: Option<Origin>,
    pub(crate) request_id: Option<RequestId>,
    pub(crate) payload: Payload,
}

/// A settled invocation the request loop reports to the caller that started it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settled {
    pub(crate) invocation: InvocationId,
    pub(crate) state: InvocationState,
    pub(crate) origin: Option<Origin>,
}

struct Queued {
    start: Start,
    priority: u8,
}

struct Record {
    snapshot: InvocationSnapshot,
    origin: Option<Origin>,
    worker: Option<usize>,
    cancelled: bool,
}

struct State {
    sequence: u32,
    queue: heapless::Vec<Queued, MAX_QUEUED>,
    records: heapless::Vec<Record, MAX_RECORDS>,
    running: [Option<InvocationId>; WORKERS],
    settled: heapless::Deque<Settled, MAX_RECORDS>,
    waiters: MultiWakerRegistration<WORKERS>,
}

/* === Enums === */

/// How a call's first poll ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum First {
    Completed,

    Failed(Error),

    Running,
}

enum Failure {
    Error(Error),

    Cancelled,

    Timeout,
}

/* === Traits === */

/* === Implementations === */

impl Worker {
    const fn new() -> Self {
        Self {
            start: Signal::new(),
            first: Signal::new(),
            cancel: Signal::new(),
        }
    }
}

impl Invocations {
    pub(crate) const fn new() -> Self {
        Self {
            state: RefCell::new(State {
                sequence: 0,
                queue: heapless::Vec::new(),
                records: heapless::Vec::new(),
                running: [None; WORKERS],
                settled: heapless::Deque::new(),
                waiters: MultiWakerRegistration::new(),
            }),
            workers: [const { Worker::new() }; WORKERS],
            changed: Signal::new(),
        }
    }

    /// Admits a call and starts it when a worker and its lanes are free; returns the worker that started it.
    pub(crate) fn admit(&self, call: Call) -> Result<(InvocationId, Option<usize>), Error> {
        let id = {
            let mut state = self.state.borrow_mut();
            if state.queue.is_full() {
                return Err(Error::Busy);
            }
            if state.records.is_full() {
                let oldest = state.records.iter().position(|record| record.snapshot.is_settled()).ok_or(Error::Busy)?;
                state.records.remove(oldest);
            }
            state.sequence = state.sequence.wrapping_add(1).max(1);
            let id = InvocationId(state.sequence);
            let record = Record {
                snapshot: InvocationSnapshot::active(id, call.operation, call.lanes),
                origin: call.origin,
                worker: None,
                cancelled: false,
            };
            let queued = Queued {
                start: Start {
                    id,
                    index: call.index,
                    lanes: call.lanes,
                    origin: call.origin,
                    request_id: call.request_id,
                    timeout: call.timeout,
                    payload: call.payload,
                    report: true,
                },
                priority: call.priority,
            };
            state.records.push(record).unwrap_or_else(|_| unreachable!("a record slot was freed"));
            state.queue.push(queued).unwrap_or_else(|_| unreachable!("queue capacity checked"));
            id
        };
        self.schedule();
        let worker = self.state.borrow().running.iter().position(|running| *running == Some(id));
        if worker.is_none() {
            // A queued call answers at once; only a started one reports its first poll.
            if let Some(queued) = self.state.borrow_mut().queue.iter_mut().find(|queued| queued.start.id == id) {
                queued.start.report = false;
            }
        }
        Ok((id, worker))
    }

    /// Waits for the first poll of the call a worker started from [`Invocations::admit`].
    pub(crate) async fn first(&self, worker: usize) -> First {
        self.workers[worker].first.wait().await
    }

    #[must_use]
    pub(crate) fn status(&self, id: InvocationId) -> Option<InvocationSnapshot> {
        self.state.borrow().records.iter().find(|record| record.snapshot.id == id).map(|record| record.snapshot.clone())
    }

    /// Cancels an invocation: a queued one stops at once, a running one once its cleanup finishes.
    pub(crate) fn cancel(&self, id: InvocationId) -> Result<InvocationSnapshot, Error> {
        let queued = {
            let mut state = self.state.borrow_mut();
            let position = state.queue.iter().position(|queued| queued.start.id == id);
            position.map(|position| state.queue.remove(position))
        };
        if queued.is_some() {
            self.finish(id, InvocationState::Stopped, |_| {});
            self.schedule();
        } else {
            let mut state = self.state.borrow_mut();
            let record = state.records.iter_mut().find(|record| record.snapshot.id == id).ok_or(Error::NotFound)?;
            if let Some(worker) = record.worker {
                record.cancelled = true;
                self.workers[worker].cancel.signal(());
            }
        }
        self.status(id).ok_or(Error::NotFound)
    }

    /// Cancels every active invocation other than `except` that holds or waits for one of `lanes`.
    pub(crate) fn cancel_lanes(&self, lanes: LaneSet, except: InvocationId) {
        let targets: heapless::Vec<InvocationId, MAX_RECORDS> = self
            .state
            .borrow()
            .records
            .iter()
            .filter(|record| record.snapshot.id != except && !record.snapshot.is_settled() && record.snapshot.lanes.intersects(lanes))
            .map(|record| record.snapshot.id)
            .collect();
        for id in targets {
            let _ = self.cancel(id);
        }
    }

    /// Waits until no active invocation other than `except` holds or waits for one of `lanes`.
    pub(crate) fn idle(&self, lanes: LaneSet, except: InvocationId) -> impl Future<Output = ()> + '_ {
        poll_fn(move |cx| {
            let mut state = self.state.borrow_mut();
            let busy = state
                .records
                .iter()
                .any(|record| record.snapshot.id != except && !record.snapshot.is_settled() && record.snapshot.lanes.intersects(lanes));
            if busy {
                state.waiters.register(cx.waker());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
    }

    /// Whether any invocation is queued or running.
    pub(crate) fn busy(&self) -> bool {
        self.state.borrow().records.iter().any(|record| !record.snapshot.is_settled())
    }

    /// Cancels every active invocation, whatever lanes it holds.
    pub(crate) fn cancel_all(&self) {
        let targets: heapless::Vec<InvocationId, MAX_RECORDS> =
            self.state.borrow().records.iter().filter(|record| !record.snapshot.is_settled()).map(|record| record.snapshot.id).collect();
        for id in targets {
            let _ = self.cancel(id);
        }
    }

    /// Waits until no invocation is queued or running.
    pub(crate) fn settled(&self) -> impl Future<Output = ()> + '_ {
        poll_fn(move |cx| {
            let mut state = self.state.borrow_mut();
            if state.records.iter().any(|record| !record.snapshot.is_settled()) {
                state.waiters.register(cx.waker());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
    }

    /// Waits until an invocation settles.
    pub(crate) async fn changed(&self) {
        self.changed.wait().await;
    }

    pub(crate) fn next_settled(&self) -> Option<Settled> {
        self.state.borrow_mut().settled.pop_front()
    }

    fn schedule(&self) {
        loop {
            let mut state = self.state.borrow_mut();
            let Some(worker) = state.running.iter().position(Option::is_none) else {
                return;
            };
            let mut blocked = state
                .records
                .iter()
                .filter(|record| record.worker.is_some())
                .fold(LaneSet::EMPTY, |lanes, record| lanes.union(record.snapshot.lanes));
            let mut order: heapless::Vec<usize, MAX_QUEUED> = (0..state.queue.len()).collect();
            order.sort_unstable_by_key(|&index| (state.queue[index].priority, index));
            // A call waiting for a lane reserves it against less important calls behind it.
            let mut chosen = None;
            for index in order {
                let lanes = state.queue[index].start.lanes;
                if !lanes.intersects(blocked) {
                    chosen = Some(index);
                    break;
                }
                blocked = blocked.union(lanes);
            }
            let Some(index) = chosen else {
                return;
            };
            let Queued { start, .. } = state.queue.remove(index);
            state.running[worker] = Some(start.id);
            if let Some(record) = state.records.iter_mut().find(|record| record.snapshot.id == start.id) {
                record.worker = Some(worker);
            }
            drop(state);
            self.workers[worker].start.signal(start);
        }
    }

    async fn next(&self, worker: usize) -> Start {
        let start = self.workers[worker].start.wait().await;
        self.workers[worker].cancel.reset();
        let cancelled = self.state.borrow().records.iter().any(|record| record.snapshot.id == start.id && record.cancelled);
        if cancelled {
            self.workers[worker].cancel.signal(());
        }
        start
    }

    fn settle(&self, worker: usize, id: InvocationId, result: Result<Payload, Failure>, cleanup: Option<Result<(), Error>>) {
        {
            let mut state = self.state.borrow_mut();
            state.running[worker] = None;
            if let Some(record) = state.records.iter_mut().find(|record| record.snapshot.id == id) {
                record.worker = None;
            }
        }
        let state = match &result {
            Ok(_) => InvocationState::Completed,
            Err(Failure::Cancelled) => InvocationState::Stopped,
            Err(Failure::Error(_) | Failure::Timeout) => InvocationState::Failed,
        };
        self.finish(id, state, |snapshot| {
            match result {
                Ok(response) => snapshot.response = Some(response),
                Err(Failure::Error(error)) => snapshot.error = Some(error),
                Err(Failure::Timeout) => snapshot.error = Some(Error::Timeout),
                Err(Failure::Cancelled) => {}
            }
            snapshot.cleanup_error = cleanup.and_then(Result::err);
        });
        self.schedule();
    }

    fn finish(&self, id: InvocationId, state: InvocationState, update: impl FnOnce(&mut InvocationSnapshot)) {
        let mut inner = self.state.borrow_mut();
        let Some(record) = inner.records.iter_mut().find(|record| record.snapshot.id == id) else {
            return;
        };
        record.snapshot.state = state;
        update(&mut record.snapshot);
        let settled = Settled {
            invocation: id,
            state,
            origin: record.origin,
        };
        if inner.settled.is_full() {
            inner.settled.pop_front();
        }
        let _ = inner.settled.push_back(settled);
        inner.waiters.wake();
        drop(inner);
        self.changed.signal(());
    }
}

/* === Public Functions === */

/* === Private Functions === */

/// One worker: runs the invocations the scheduler hands it, one at a time, for the life of the runtime.
pub(crate) async fn work<N: Node>(
    node: &N, node_id: NodeId, diagnostics: &Diagnostics, config: &ConfigCell<N::Config>, invocations: &Invocations, worker: usize,
) -> ! {
    loop {
        let start = invocations.next(worker).await;
        let cx = Context {
            node: node_id,
            origin: start.origin,
            request_id: start.request_id,
            invocation: start.id,
            lanes: start.lanes,
            diagnostics,
            config,
            invocations,
        };
        let begun = Instant::now();
        let result = {
            let mut call = pin!(<N::Operations as Operations<N>>::run(node, &cx, start.index, &start.payload));
            match poll_fn(|task| Poll::Ready(call.as_mut().poll(task))).await {
                Poll::Ready(result) => {
                    if start.report {
                        invocations.workers[worker].first.signal(match &result {
                            Ok(_) => First::Completed,
                            Err(error) => First::Failed(*error),
                        });
                    }
                    result.map_err(Failure::Error)
                }
                Poll::Pending => {
                    if start.report {
                        invocations.workers[worker].first.signal(First::Running);
                    }
                    let deadline = async {
                        match start.timeout {
                            Some(timeout) => Timer::at(begun + timeout).await,
                            None => core::future::pending().await,
                        }
                    };
                    match select3(call.as_mut(), invocations.workers[worker].cancel.wait(), deadline).await {
                        Either3::First(result) => result.map_err(Failure::Error),
                        Either3::Second(()) => Err(Failure::Cancelled),
                        Either3::Third(()) => Err(Failure::Timeout),
                    }
                }
            }
            // The call's future drops here, before cleanup, releasing whatever it held.
        };
        let cleanup = match result {
            Ok(_) => None,
            Err(_) => Some(<N::Operations as Operations<N>>::cleanup(node, &cx, start.index).await),
        };
        invocations.settle(worker, start.id, result, cleanup);
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use core::{
        cell::{Cell, RefCell},
        pin::Pin,
        task::{Context as TaskContext, Waker},
    };

    use embassy_futures::join::join_array;
    use hyphos_protocol::{
        contract::{Lane, Metadata, Operation, encode_payload},
        node::LaneId,
    };

    use super::*;
    use crate::node::definition::Handle;

    struct Quick;

    struct Hold;

    struct Slow;

    struct Clear;

    struct Lanes {
        release: [Signal<NoopRawMutex, ()>; 2],
        started: RefCell<std::vec::Vec<u32>>,
        cleanups: Cell<u32>,
    }

    impl Operation for Quick {
        type Request = u8;

        type Response = u8;

        const METADATA: Metadata = Metadata::new("test.lanes.quick", "Quick");
    }

    impl Operation for Hold {
        type Request = u8;

        type Response = u8;

        const METADATA: Metadata = Metadata::new("test.lanes.hold", "Hold");
    }

    impl Operation for Slow {
        type Request = ();

        type Response = ();

        const METADATA: Metadata = Metadata::new("test.lanes.slow", "Slow");

        const TIMEOUT: Option<core::time::Duration> = Some(core::time::Duration::from_secs(1));
    }

    impl Operation for Clear {
        type Request = u8;

        type Response = ();

        const METADATA: Metadata = Metadata::new("test.lanes.clear", "Clear");
    }

    impl Node for Lanes {
        type Config = ();

        type Operations = (Quick, Hold, Slow, Clear);

        type Events = ();

        const METADATA: Metadata = Metadata::new("test.lanes", "Lanes");

        const VERSION: hyphos_protocol::node::FirmwareVersion = hyphos_protocol::node::FirmwareVersion::new(1, 0, 0);

        const LANES: &'static [Lane] = &[Lane::new("test.lanes.a", "A"), Lane::new("test.lanes.b", "B")];
    }

    impl Handle<Quick> for Lanes {
        fn call(&self, _cx: &Context<'_, Self>, request: u8) -> impl Future<Output = Result<u8, Error>> {
            core::future::ready(Ok(request + 1))
        }
    }

    impl Handle<Hold> for Lanes {
        fn lanes(&self, lane: &u8) -> Result<LaneSet, Error> {
            Ok(LaneSet::one(LaneId(*lane)))
        }

        async fn call(&self, cx: &Context<'_, Self>, lane: u8) -> Result<u8, Error> {
            self.started.borrow_mut().push(cx.invocation().0);
            self.release[usize::from(lane)].wait().await;
            Ok(lane)
        }

        fn cleanup(&self, _cx: &Context<'_, Self>) -> impl Future<Output = Result<(), Error>> {
            self.cleanups.set(self.cleanups.get() + 1);
            core::future::ready(Ok(()))
        }
    }

    impl Handle<Slow> for Lanes {
        async fn call(&self, _cx: &Context<'_, Self>, (): ()) -> Result<(), Error> {
            core::future::pending().await
        }

        fn cleanup(&self, _cx: &Context<'_, Self>) -> impl Future<Output = Result<(), Error>> {
            self.cleanups.set(self.cleanups.get() + 1);
            core::future::ready(Err(Error::Unavailable))
        }
    }

    impl Handle<Clear> for Lanes {
        async fn call(&self, cx: &Context<'_, Self>, lane: u8) -> Result<(), Error> {
            let lanes = LaneSet::one(LaneId(lane));
            cx.cancel(lanes);
            cx.idle(lanes).await;
            Ok(())
        }
    }

    struct Harness {
        node: &'static Lanes,
        invocations: &'static Invocations,
        _clock: std::sync::MutexGuard<'static, ()>,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                node: std::boxed::Box::leak(std::boxed::Box::new(Lanes {
                    release: [const { Signal::new() }; 2],
                    started: RefCell::default(),
                    cleanups: Cell::new(0),
                })),
                invocations: std::boxed::Box::leak(std::boxed::Box::new(Invocations::new())),
                _clock: crate::node::testing::clock(),
            }
        }

        fn workers(&self) -> Pin<std::boxed::Box<dyn Future<Output = ()>>> {
            let diagnostics: &'static Diagnostics = std::boxed::Box::leak(std::boxed::Box::new(Diagnostics::new()));
            let config: &'static ConfigCell<()> = std::boxed::Box::leak(std::boxed::Box::new(ConfigCell::new(None)));
            let (node, invocations) = (self.node, self.invocations);
            let workers: [_; WORKERS] = core::array::from_fn(|worker| work(node, NodeId(1), diagnostics, config, invocations, worker));
            std::boxed::Box::pin(async move {
                let _never = join_array(workers).await;
            })
        }

        fn call<O: Operation>(&self, index: u8, request: &O::Request, priority: u8) -> (InvocationId, Option<usize>) {
            let payload = encode_payload(request).unwrap();
            let lanes = <<Lanes as Node>::Operations as Operations<Lanes>>::lanes(self.node, index, &payload).unwrap();
            self.invocations
                .admit(Call {
                    index,
                    operation: 0x40 + index,
                    lanes,
                    priority,
                    timeout: O::TIMEOUT.map(|timeout| Duration::from_millis(u64::try_from(timeout.as_millis()).unwrap())),
                    origin: Some(Origin::Usb),
                    request_id: None,
                    payload,
                })
                .unwrap()
        }

        fn state(&self, id: InvocationId) -> InvocationState {
            self.invocations.status(id).unwrap().state
        }
    }

    fn spin(future: &mut Pin<std::boxed::Box<dyn Future<Output = ()>>>) {
        let mut cx = TaskContext::from_waker(Waker::noop());
        for _ in 0..8 {
            assert!(future.as_mut().poll(&mut cx).is_pending());
        }
    }

    fn first(invocations: &Invocations, worker: usize) -> First {
        let mut cx = TaskContext::from_waker(Waker::noop());
        match core::pin::pin!(invocations.first(worker)).poll(&mut cx) {
            Poll::Ready(first) => first,
            Poll::Pending => panic!("the first poll has not been reported"),
        }
    }

    #[test]
    fn completes_on_first_poll() {
        // A handler that finishes without waiting answers with its response, as a completed invocation.
        let harness = Harness::new();
        let mut workers = harness.workers();
        let (id, worker) = harness.call::<Quick>(0, &4, 128);
        spin(&mut workers);
        assert_eq!(first(harness.invocations, worker.unwrap()), First::Completed);
        let status = harness.invocations.status(id).unwrap();
        assert_eq!(status.state, InvocationState::Completed);
        assert_eq!(status.response.unwrap().as_slice(), [5]);
        assert_eq!(status.lanes, LaneSet::EMPTY);
        assert_eq!(harness.invocations.next_settled().unwrap().invocation, id);
    }

    #[test]
    fn lanes_serialize_by_priority() {
        let harness = Harness::new();
        let mut workers = harness.workers();
        let (a, started) = harness.call::<Hold>(1, &0, 128);
        assert!(started.is_some());
        spin(&mut workers);
        assert_eq!(first(harness.invocations, started.unwrap()), First::Running);
        // A second call on the busy lane waits; another lane runs at once; a more important call jumps the queue.
        let (later, queued) = harness.call::<Hold>(1, &0, 128);
        assert!(queued.is_none());
        let (b, parallel) = harness.call::<Hold>(1, &1, 128);
        assert!(parallel.is_some());
        let (urgent, queued) = harness.call::<Hold>(1, &0, 16);
        assert!(queued.is_none());
        spin(&mut workers);
        assert_eq!(*harness.node.started.borrow(), [a.0, b.0]);

        harness.node.release[0].signal(());
        spin(&mut workers);
        assert_eq!(harness.state(a), InvocationState::Completed);
        assert_eq!(*harness.node.started.borrow(), [a.0, b.0, urgent.0]);
        assert_eq!(harness.state(later), InvocationState::Active);
        harness.node.release[0].signal(());
        spin(&mut workers);
        assert_eq!(*harness.node.started.borrow(), [a.0, b.0, urgent.0, later.0]);
        assert_eq!(harness.state(b), InvocationState::Active);
    }

    #[test]
    fn cancellation_runs_cleanup() {
        let harness = Harness::new();
        let mut workers = harness.workers();
        let (running, _) = harness.call::<Hold>(1, &0, 128);
        let (queued, _) = harness.call::<Hold>(1, &0, 128);
        spin(&mut workers);
        // A queued invocation stops at once without running; a running one stops once its cleanup finished.
        assert_eq!(harness.invocations.cancel(queued).unwrap().state, InvocationState::Stopped);
        assert_eq!(harness.invocations.cancel(running).unwrap().state, InvocationState::Active);
        spin(&mut workers);
        assert_eq!(harness.state(running), InvocationState::Stopped);
        assert_eq!(harness.node.cleanups.get(), 1);
        assert_eq!(*harness.node.started.borrow(), [running.0]);
        assert_eq!(harness.invocations.cancel(InvocationId(99)), Err(Error::NotFound));
    }

    #[test]
    fn context_clears_lane() {
        // A laneless call cancels the work on a lane and completes once the lane is idle, as a motor stop does.
        let harness = Harness::new();
        let mut workers = harness.workers();
        let (hold, _) = harness.call::<Hold>(1, &1, 128);
        spin(&mut workers);
        let (clear, worker) = harness.call::<Clear>(3, &1, 16);
        spin(&mut workers);
        assert_eq!(first(harness.invocations, worker.unwrap()), First::Running);
        assert_eq!(harness.state(hold), InvocationState::Stopped);
        assert_eq!(harness.state(clear), InvocationState::Completed);
        assert_eq!(harness.node.cleanups.get(), 1);
    }

    #[test]
    fn timeout_fails_invocation() {
        let harness = Harness::new();
        let mut workers = harness.workers();
        let (slow, _) = harness.call::<Slow>(2, &(), 128);
        spin(&mut workers);
        assert_eq!(harness.state(slow), InvocationState::Active);
        embassy_time::MockDriver::get().advance(embassy_time::Duration::from_secs(2));
        spin(&mut workers);
        let status = harness.invocations.status(slow).unwrap();
        assert_eq!(status.state, InvocationState::Failed);
        assert_eq!(status.error, Some(Error::Timeout));
        assert_eq!(status.cleanup_error, Some(Error::Unavailable));
    }

    #[test]
    fn refuses_foreign_lane() {
        let harness = Harness::new();
        let payload = encode_payload(&5_u8).unwrap();
        assert_eq!(<<Lanes as Node>::Operations as Operations<Lanes>>::lanes(harness.node, 1, &payload), Err(Error::NotFound));
        assert_eq!(<<Lanes as Node>::Operations as Operations<Lanes>>::lanes(harness.node, 9, &payload), Err(Error::UnknownOperation));
    }
}
