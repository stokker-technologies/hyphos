/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node status bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::prelude::*;

// Local Imports
use super::{PyAuxGpioAccess, PyAuxGpioMode, PyInvocationId, PyInvocationState, PyLaneId, PyNodeId, PyNodeInfo, PyPeripheralState};
use hyphos::node::{InvocationSnapshot, NodeStatus, PeripheralReport, PeripheralStatus};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// One declared peripheral's state, as `NodeDescription.peripherals` lists it in boot order.
#[pyclass(name = "PeripheralStatus", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyPeripheralStatus {
    pub(super) inner: PeripheralStatus,
}

/// One declared peripheral, named, as `node.peripherals()` returns it.
#[pyclass(name = "PeripheralReport", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyPeripheralReport {
    pub(crate) inner: PeripheralReport,
}

#[pyclass(name = "NodeStatus", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyNodeStatus {
    inner: NodeStatus,
}

#[pyclass(name = "InvocationSnapshot", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyInvocationSnapshot {
    inner: InvocationSnapshot,
}

/// A node's lease: who holds it, how long it lasts without a command, and how much of that is left.
#[pyclass(name = "LeaseStatus", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyLeaseStatus {
    pub(crate) inner: hyphos::LeaseStatus,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[pymethods]
impl PyPeripheralStatus {
    /// Whether the node serves its own operations only when this peripheral is ready.
    #[getter]
    const fn required(&self) -> bool {
        self.inner.required
    }

    #[getter]
    const fn state(&self) -> PyPeripheralState {
        PyPeripheralState::wrap(self.inner.state)
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.inner)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

#[pymethods]
impl PyPeripheralReport {
    /// Its position in boot order.
    #[getter]
    const fn index(&self) -> u8 {
        self.inner.index
    }

    /// Its dotted identifier, such as `adafruit.motor_featherwing`.
    #[getter]
    fn identifier(&self) -> &str {
        &self.inner.identifier
    }

    #[getter]
    const fn required(&self) -> bool {
        self.inner.required
    }

    #[getter]
    const fn state(&self) -> PyPeripheralState {
        PyPeripheralState::wrap(self.inner.state)
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.inner)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl PyNodeStatus {
    pub(crate) const fn wrap(inner: NodeStatus) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyNodeStatus {
    #[getter]
    fn info(&self) -> PyNodeInfo {
        PyNodeInfo::wrap(self.inner.info.clone())
    }

    #[getter]
    fn auxiliary_gpio_access(&self) -> Vec<PyAuxGpioAccess> {
        self.inner.auxiliary_gpio_access.into_iter().map(|inner| PyAuxGpioAccess { inner }).collect()
    }

    #[getter]
    fn auxiliary_gpio(&self) -> Vec<PyAuxGpioMode> {
        self.inner.auxiliary_gpio.iter().map(|mode| PyAuxGpioMode::wrap(*mode)).collect()
    }

    fn __repr__(&self) -> String {
        format!("NodeStatus(id=NodeId({}))", self.inner.info.id.0)
    }
}

impl PyInvocationSnapshot {
    pub(crate) const fn wrap(inner: InvocationSnapshot) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyInvocationSnapshot {
    #[getter]
    fn error(&self) -> Option<String> {
        self.inner.error.map(|error| error.to_string())
    }
    #[getter]
    fn cleanup_error(&self) -> Option<String> {
        self.inner.cleanup_error.map(|error| error.to_string())
    }
    #[getter]
    const fn id(&self) -> PyInvocationId {
        PyInvocationId::wrap(self.inner.id)
    }

    /// The catalog index of the operation this invocation runs.
    #[getter]
    const fn operation(&self) -> u8 {
        self.inner.operation
    }

    /// The lanes the invocation holds while it runs.
    #[getter]
    fn lanes(&self) -> Vec<PyLaneId> {
        self.inner.lanes.iter().map(PyLaneId::wrap).collect()
    }

    /// The encoded response, once the invocation has completed.
    #[getter]
    fn response(&self) -> Option<std::borrow::Cow<'_, [u8]>> {
        self.inner.response.as_ref().map(|payload| std::borrow::Cow::Borrowed(&payload[..]))
    }

    #[getter]
    const fn state(&self) -> PyInvocationState {
        PyInvocationState::wrap(self.inner.state)
    }

    fn __repr__(&self) -> String {
        format!(
            "InvocationSnapshot(id=InvocationId({}), operation={}, state={:?})",
            self.inner.id.0, self.inner.operation, self.inner.state
        )
    }
}

impl PyLeaseStatus {
    pub(crate) const fn wrap(inner: hyphos::LeaseStatus) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyLeaseStatus {
    /// Whether anyone holds the lease.
    #[getter]
    const fn held(&self) -> bool {
        self.inner.holder.is_some()
    }

    /// Whether a USB host holds the lease.
    #[getter]
    const fn usb(&self) -> bool {
        matches!(self.inner.holder, Some(hyphos::LeaseHolder::Usb))
    }

    /// The gateway that holds the lease, if one does.
    #[getter]
    const fn gateway(&self) -> Option<PyNodeId> {
        match self.inner.holder {
            Some(hyphos::LeaseHolder::Gateway { node, .. }) => Some(PyNodeId::wrap(node)),
            _ => None,
        }
    }

    /// Seconds the lease lasts without a command from its holder.
    #[getter]
    fn duration(&self) -> f64 {
        f64::from(self.inner.duration_ms) / 1_000.0
    }

    /// Seconds left before it expires; frozen while work started under it runs.
    #[getter]
    fn remaining(&self) -> f64 {
        f64::from(self.inner.remaining_ms) / 1_000.0
    }

    fn __repr__(&self) -> String {
        match self.inner.holder {
            Some(holder) => format!("LeaseStatus(holder={holder}, remaining={:.1}s)", self.remaining()),
            None => "LeaseStatus(holder=None)".to_owned(),
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
