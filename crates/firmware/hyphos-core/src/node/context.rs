/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// What a handler sees of the call it serves: its origin, its invocation and lanes, and the runtime services.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::cell::RefCell;

// Third Party Imports
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::Instant;

// Local Imports
use super::{definition::Node, invocations::Invocations, storage::Document};
use crate::diagnostics::Diagnostics;
use hyphos_protocol::node::{EventId, InvocationId, LaneSet, NodeId, RequestId, SessionId};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// One invocation's view of the runtime, handed to [`Handle::call`](super::Handle::call) and
/// [`Handle::cleanup`](super::Handle::cleanup).
pub struct Context<'a, N: Node> {
    pub(crate) node: NodeId,
    pub(crate) origin: Option<Origin>,
    pub(crate) request_id: Option<RequestId>,
    pub(crate) invocation: InvocationId,
    pub(crate) lanes: LaneSet,
    pub(crate) diagnostics: &'a Diagnostics,
    pub(crate) config: &'a ConfigCell<N::Config>,
    pub(crate) invocations: &'a Invocations,
}

/// The node's persisted configuration; a stored document is written to flash once the call that stored it yields.
pub(crate) struct ConfigCell<C> {
    slot: Mutex<CriticalSectionRawMutex, RefCell<ConfigSlot<C>>>,
}

#[derive(Clone, Copy)]
struct ConfigSlot<C> {
    current: Option<C>,
    pending: Option<C>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidDocument;

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Usb,

    Lora { peer: NodeId, session: SessionId, acknowledged_session: SessionId, acknowledged_event: EventId, broadcast: bool },
}

/* === Traits === */

/* === Implementations === */

impl<N: Node> Context<'_, N> {
    #[must_use]
    pub const fn node_id(&self) -> NodeId {
        self.node
    }

    /// Where the call came from; `None` only for work the runtime starts itself.
    #[must_use]
    pub const fn origin(&self) -> Option<Origin> {
        self.origin
    }

    #[must_use]
    pub const fn request_id(&self) -> Option<RequestId> {
        self.request_id
    }

    /// The invocation this call runs as.
    #[must_use]
    pub const fn invocation(&self) -> InvocationId {
        self.invocation
    }

    /// The lanes this call holds.
    #[must_use]
    pub const fn lanes(&self) -> LaneSet {
        self.lanes
    }

    #[must_use]
    pub fn now_ms(&self) -> u64 {
        Instant::now().as_millis()
    }

    #[must_use]
    pub const fn diagnostics(&self) -> &Diagnostics {
        self.diagnostics
    }

    /// The node's stored configuration.
    #[must_use]
    pub fn config(&self) -> Option<N::Config> {
        self.config.current()
    }

    /// Replaces the node's configuration.
    ///
    /// # Errors
    ///
    /// [`InvalidDocument`] when the document fails its own validation.
    pub fn store_config(&self, document: N::Config) -> Result<(), InvalidDocument> {
        self.config.store(document)
    }

    /// Cancels every other invocation that holds or waits for one of `lanes`; each runs its cleanup.
    pub fn cancel(&self, lanes: LaneSet) {
        self.invocations.cancel_matching(Some(lanes), Some(self.invocation));
    }

    /// Waits until no other invocation holds or waits for one of `lanes`.
    pub async fn idle(&self, lanes: LaneSet) {
        self.invocations.idle(Some(lanes), Some(self.invocation)).await;
    }
}

impl<C: Document> ConfigCell<C> {
    pub(crate) const fn new(current: Option<C>) -> Self {
        Self {
            slot: Mutex::new(RefCell::new(ConfigSlot { current, pending: None })),
        }
    }

    pub(crate) fn current(&self) -> Option<C> {
        self.slot.lock(|slot| slot.borrow().current)
    }

    pub(crate) fn store(&self, document: C) -> Result<(), InvalidDocument> {
        if !document.is_valid() {
            return Err(InvalidDocument);
        }
        self.slot.lock(|slot| {
            let mut slot = slot.borrow_mut();
            slot.current = Some(document);
            slot.pending = Some(document);
        });
        Ok(())
    }

    /// The document stored since the last call, which the runtime writes to flash.
    pub(crate) fn take_pending(&self) -> Option<C> {
        self.slot.lock(|slot| slot.borrow_mut().pending.take())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
