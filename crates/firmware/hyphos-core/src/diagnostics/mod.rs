/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Dispatcher-owned ephemeral diagnostics shared with node residents.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::cell::RefCell;

// Third Party Imports
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embassy_time::Instant;

// Local Imports
use crate::journal::Journal;
use hyphos_protocol::{
    diagnostics::{JournalEvent, JournalPage, NodeDiagnostics, RequestDiagnostics},
    node::NodeId,
};

/* === Constants === */

const JOURNAL_CAPACITY: usize = 64;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

pub struct Diagnostics {
    state: Mutex<CriticalSectionRawMutex, RefCell<State>>,
}

struct State {
    journal: Journal<JOURNAL_CAPACITY>,
    requests: RequestDiagnostics,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Diagnostics {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(RefCell::new(State {
                journal: Journal::new(),
                requests: RequestDiagnostics { received: 0, succeeded: 0, failed: 0 },
            })),
        }
    }

    pub fn record(&self, event: JournalEvent) {
        self.state.lock(|state| {
            state.borrow_mut().journal.push(Instant::now().as_millis(), event);
        });
    }

    pub fn request_received(&self) {
        self.state.lock(|state| {
            let requests = &mut state.borrow_mut().requests;
            requests.received = requests.received.saturating_add(1);
        });
    }

    pub fn request_completed(&self, succeeded: bool) {
        self.state.lock(|state| {
            let requests = &mut state.borrow_mut().requests;
            let count = if succeeded { &mut requests.succeeded } else { &mut requests.failed };
            *count = count.saturating_add(1);
        });
    }

    #[must_use]
    pub fn page(&self, after_sequence: u32) -> JournalPage {
        self.state.lock(|state| state.borrow().journal.page(after_sequence))
    }

    #[must_use]
    pub fn snapshot(&self, node: NodeId) -> NodeDiagnostics {
        self.state.lock(|state| {
            let state = state.borrow();
            NodeDiagnostics {
                node,
                uptime_ms: Instant::now().as_millis(),
                requests: state.requests,
                journal: state.journal.summary(),
            }
        })
    }
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self::new()
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::{
        diagnostics::JournalEvent,
        node::{NodeId, RequestId},
    };

    use super::Diagnostics;

    #[test]
    fn snapshot_projects_summary() {
        let diagnostics = Diagnostics::new();
        diagnostics.request_received();
        diagnostics.request_completed(true);
        diagnostics.request_received();
        diagnostics.request_completed(false);
        diagnostics.record(JournalEvent::MeshRequestReceived {
            peer: NodeId(273_282),
            request_id: RequestId(7),
        });

        let snapshot = diagnostics.snapshot(NodeId(566_114));

        assert_eq!(snapshot.node, NodeId(566_114));
        assert_eq!(snapshot.requests.received, 2);
        assert_eq!(snapshot.requests.succeeded, 1);
        assert_eq!(snapshot.requests.failed, 1);
        assert_eq!(snapshot.journal.retained, 1);
        assert_eq!(snapshot.journal.oldest_sequence, 1);
        assert_eq!(snapshot.journal.latest_sequence, 1);
        assert_eq!(snapshot.journal.overwritten, 0);
    }
}
