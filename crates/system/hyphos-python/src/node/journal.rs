/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node journal bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::prelude::*;

// Local Imports
use super::{PyInvocationId, PyNodeId};
use hyphos::node::{JournalEntry, JournalEvent, JournalPage};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[pyclass(name = "JournalEvent", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyJournalEvent {
    pub(crate) inner: JournalEvent,
}

#[pyclass(name = "JournalEntry", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyJournalEntry {
    pub(crate) inner: JournalEntry,
}

#[pyclass(name = "JournalPage", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyJournalPage {
    pub(super) inner: JournalPage,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[pymethods]
impl PyJournalEvent {
    #[staticmethod]
    const fn i2c_baud_applied(frequency_hz: u32, hcnt: u16, lcnt: u16, spklen: u8) -> Self {
        Self {
            inner: JournalEvent::I2cBaudApplied { frequency_hz, hcnt, lcnt, spklen },
        }
    }

    #[getter]
    const fn name(&self) -> &'static str {
        hyphos::journal::event_name(&self.inner)
    }

    #[getter]
    const fn peer(&self) -> Option<PyNodeId> {
        match self.inner {
            JournalEvent::EventQueued { peer, .. }
            | JournalEvent::EventReturned { peer, .. }
            | JournalEvent::RequestRetried { peer, .. }
            | JournalEvent::MeshRoundTrip { peer, .. }
            | JournalEvent::MeshRequestReceived { peer, .. }
            | JournalEvent::MeshResponseSent { peer, .. }
            | JournalEvent::MeshTransmit { peer, .. } => Some(PyNodeId::wrap(peer)),
            JournalEvent::NodeEvicted { node } | JournalEvent::InvocationCacheSaturated { node, .. } => Some(PyNodeId::wrap(node)),
            JournalEvent::PeripheralState { .. } | JournalEvent::I2cBaudApplied { .. } => None,
        }
    }

    #[getter]
    const fn request_id(&self) -> Option<u32> {
        match self.inner {
            JournalEvent::EventReturned { request_id, .. }
            | JournalEvent::RequestRetried { request_id, .. }
            | JournalEvent::MeshRoundTrip { request_id, .. }
            | JournalEvent::MeshRequestReceived { request_id, .. }
            | JournalEvent::MeshResponseSent { request_id, .. }
            | JournalEvent::MeshTransmit { request_id, .. } => Some(request_id.0),
            JournalEvent::EventQueued { .. }
            | JournalEvent::NodeEvicted { .. }
            | JournalEvent::PeripheralState { .. }
            | JournalEvent::InvocationCacheSaturated { .. }
            | JournalEvent::I2cBaudApplied { .. } => None,
        }
    }

    #[getter]
    const fn invocation(&self) -> Option<PyInvocationId> {
        match self.inner {
            JournalEvent::InvocationCacheSaturated { invocation, .. } => Some(PyInvocationId::wrap(invocation)),
            _ => None,
        }
    }

    const fn involves(&self, node: &PyNodeId) -> bool {
        self.inner.involves(node.inner)
    }

    #[getter]
    const fn frequency_hz(&self) -> Option<u32> {
        match self.inner {
            JournalEvent::I2cBaudApplied { frequency_hz, .. } => Some(frequency_hz),
            _ => None,
        }
    }

    #[getter]
    const fn hcnt(&self) -> Option<u16> {
        match self.inner {
            JournalEvent::I2cBaudApplied { hcnt, .. } => Some(hcnt),
            _ => None,
        }
    }

    #[getter]
    const fn lcnt(&self) -> Option<u16> {
        match self.inner {
            JournalEvent::I2cBaudApplied { lcnt, .. } => Some(lcnt),
            _ => None,
        }
    }

    #[getter]
    const fn spklen(&self) -> Option<u8> {
        match self.inner {
            JournalEvent::I2cBaudApplied { spklen, .. } => Some(spklen),
            _ => None,
        }
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.inner)
    }
}

impl PyJournalEntry {
    pub(crate) const fn wrap(inner: JournalEntry) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyJournalEntry {
    #[getter]
    const fn sequence(&self) -> u32 {
        self.inner.sequence
    }

    #[getter]
    const fn timestamp_ms(&self) -> u64 {
        self.inner.timestamp_ms
    }

    #[getter]
    const fn event(&self) -> PyJournalEvent {
        PyJournalEvent { inner: self.inner.event }
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.inner)
    }
}

#[pymethods]
impl PyJournalPage {
    #[getter]
    fn entries(&self) -> Vec<PyJournalEntry> {
        self.inner.entries.iter().map(|entry| PyJournalEntry::wrap(*entry)).collect()
    }

    #[getter]
    const fn latest_sequence(&self) -> u32 {
        self.inner.latest_sequence
    }

    fn __repr__(&self) -> String {
        format!("JournalPage(entries={}, latest_sequence={})", self.inner.entries.len(), self.inner.latest_sequence)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
