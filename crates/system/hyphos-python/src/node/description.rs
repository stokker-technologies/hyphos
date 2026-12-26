/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node description bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::prelude::*;

// Local Imports
use super::{PyNodeId, PyPeripheralStatus};
use hyphos::node::{FirmwareVersion, NodeDescription, NodeInfo};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[pyclass(name = "FirmwareVersion", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyFirmwareVersion {
    pub(super) inner: FirmwareVersion,
}

#[pyclass(name = "NodeInfo", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyNodeInfo {
    inner: NodeInfo,
}

#[pyclass(name = "NodeDescription", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyNodeDescription {
    inner: NodeDescription,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[pymethods]
impl PyFirmwareVersion {
    #[getter]
    const fn major(&self) -> u8 {
        self.inner.major
    }

    #[getter]
    const fn minor(&self) -> u8 {
        self.inner.minor
    }

    #[getter]
    const fn patch(&self) -> u8 {
        self.inner.patch
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("FirmwareVersion({}, {}, {})", self.inner.major, self.inner.minor, self.inner.patch)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl PyNodeInfo {
    pub(crate) const fn wrap(inner: NodeInfo) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyNodeInfo {
    #[getter]
    fn identifier(&self) -> String {
        self.inner.identifier().to_owned()
    }

    #[getter]
    const fn id(&self) -> PyNodeId {
        PyNodeId::wrap(self.inner.id)
    }

    #[getter]
    const fn firmware(&self) -> PyFirmwareVersion {
        PyFirmwareVersion { inner: self.inner.firmware }
    }

    fn __repr__(&self) -> String {
        format!("NodeInfo(id=NodeId({}), identifier={:?}, firmware={})", self.inner.id.0, self.inner.identifier(), self.inner.firmware)
    }
}

impl PyNodeDescription {
    pub(crate) const fn wrap(inner: NodeDescription) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyNodeDescription {
    #[getter]
    fn info(&self) -> PyNodeInfo {
        PyNodeInfo::wrap(self.inner.info.clone())
    }

    /// The node's human-readable label from its metadata, such as `Gateway`.
    #[getter]
    fn label(&self) -> &str {
        &self.inner.label
    }

    /// Every declared peripheral's state in boot order; `node.peripherals()` names them.
    #[getter]
    fn peripherals(&self) -> Vec<PyPeripheralStatus> {
        self.inner.peripherals.iter().map(|status| PyPeripheralStatus { inner: *status }).collect()
    }

    /// The names of the operations this node serves, such as `hyphos.gpio.pulse`.
    #[getter]
    fn operations(&self) -> Vec<&'static str> {
        self.inner.operations.iter().map(|operation| operation.name).collect()
    }

    fn __repr__(&self) -> String {
        format!(
            "NodeDescription(id=NodeId({}), label={:?}, peripherals={})",
            self.inner.info.id.0,
            self.inner.label.as_str(),
            self.inner.peripherals.len()
        )
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
