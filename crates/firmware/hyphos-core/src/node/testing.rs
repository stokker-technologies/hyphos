/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Runs a node's operations in process, with the runtime's workers, for node authors' tests.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
extern crate std;

use core::{
    future::Future,
    pin::Pin,
    task::{Context as TaskContext, Waker},
};
use std::{
    boxed::Box,
    sync::{Mutex, MutexGuard, PoisonError},
};

// Third Party Imports
use embassy_futures::join::join_array;
use embassy_time::Duration;

// Local Imports
use super::{
    context::{ConfigCell, Origin},
    definition::{Node, Operations},
    invocations::{self, Call, Invocations, WORKERS},
};
use crate::diagnostics::Diagnostics;
use hyphos_protocol::{
    contract::{OPERATION_BASE, Operation, encode_payload},
    error::Error,
    node::{InvocationId, InvocationSnapshot, NodeId},
};

/* === Constants === */

const SPINS: usize = 16;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A node served by the runtime's invocation machinery, polled by hand: calls start, run on their lanes, time out
/// and cancel exactly as on hardware, and the test advances them with [`Harness::spin`].
pub struct Harness<N: Node> {
    node: &'static N,
    invocations: &'static Invocations,
    workers: Pin<Box<dyn Future<Output = ()>>>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<N: Node> Harness<N> {
    #[must_use]
    pub fn new(node: N) -> Self {
        let node: &'static N = Box::leak(Box::new(node));
        let invocations: &'static Invocations = Box::leak(Box::new(Invocations::new()));
        let diagnostics: &'static Diagnostics = Box::leak(Box::new(Diagnostics::new()));
        let config: &'static ConfigCell<N::Config> = Box::leak(Box::new(ConfigCell::new(None)));
        let workers: [_; WORKERS] =
            core::array::from_fn(|worker| invocations::work(node, NodeId(1), diagnostics, config, invocations, worker));
        Self {
            node,
            invocations,
            workers: Box::pin(async move {
                let _never = join_array(workers).await;
            }),
        }
    }

    #[must_use]
    pub const fn node(&self) -> &'static N {
        self.node
    }

    /// Calls operation `O` as a USB host would and polls the workers.
    ///
    /// # Errors
    ///
    /// The refusal the runtime or the node answers before the invocation starts.
    pub fn call<O: Operation>(&mut self, request: &O::Request) -> Result<InvocationId, Error> {
        let index =
            N::CATALOG.operations.iter().position(|definition| definition.key == O::DEFINITION.key).ok_or(Error::UnknownOperation)?;
        let index = u8::try_from(index).map_err(|_| Error::UnknownOperation)?;
        let payload = encode_payload(request)?;
        let lanes = <N::Operations as Operations<N>>::lanes(self.node, index, &payload)?;
        let (id, _) = self.invocations.admit(Call {
            index,
            operation: OPERATION_BASE + index,
            lanes,
            priority: O::PRIORITY,
            timeout: O::TIMEOUT.map(|timeout| Duration::from_millis(u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX))),
            origin: Some(Origin::Usb),
            request_id: None,
            payload,
        })?;
        self.spin();
        Ok(id)
    }

    /// Polls the workers until they wait on something outside the node.
    pub fn spin(&mut self) {
        let mut cx = TaskContext::from_waker(Waker::noop());
        for _ in 0..SPINS {
            let _ = self.workers.as_mut().poll(&mut cx);
        }
    }

    /// # Panics
    ///
    /// When the invocation is unknown.
    #[must_use]
    pub fn status(&self, id: InvocationId) -> InvocationSnapshot {
        self.invocations.status(id).expect("a known invocation")
    }

    /// Cancels an invocation and polls its cleanup.
    ///
    /// # Errors
    ///
    /// [`Error::NotFound`] for an unknown invocation.
    pub fn cancel(&mut self, id: InvocationId) -> Result<InvocationSnapshot, Error> {
        self.invocations.cancel(id)?;
        self.spin();
        Ok(self.status(id))
    }
}

/* === Public Functions === */

/// Serializes tests that move embassy's mock clock. `MockDriver` is one process-wide clock, so a test that advances
/// it shifts every deadline of a test running beside it; hold this guard for the whole test.
pub fn clock() -> MutexGuard<'static, ()> {
    static CLOCK: Mutex<()> = Mutex::new(());
    CLOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/* === Private Functions === */

/* === Tests === */
