/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node identity bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

// Local Imports
use hyphos::node::{AuxGpioId, InvocationId, LaneId, NodeId};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[pyclass(name = "NodeId", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyNodeId {
    pub(crate) inner: NodeId,
}

#[pyclass(name = "LaneId", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyLaneId {
    pub(crate) inner: LaneId,
}

#[pyclass(name = "InvocationId", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyInvocationId {
    pub(crate) inner: InvocationId,
}

#[pyclass(name = "AuxGpioId", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyAuxGpioId {
    pub(crate) inner: AuxGpioId,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl PyNodeId {
    pub(crate) const fn wrap(inner: NodeId) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyNodeId {
    #[new]
    const fn new(value: u32) -> Self {
        Self::wrap(NodeId(value))
    }

    #[getter]
    const fn value(&self) -> u32 {
        self.inner.0
    }

    const fn is_device(&self) -> bool {
        self.inner.is_device()
    }

    const fn __int__(&self) -> u32 {
        self.inner.0
    }

    fn __str__(&self) -> String {
        format!("{:06}", self.inner.0)
    }

    fn __repr__(&self) -> String {
        format!("NodeId({})", self.inner.0)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }

    const fn __hash__(&self) -> u64 {
        self.inner.0 as u64
    }
}

impl PyLaneId {
    pub(crate) const fn wrap(inner: LaneId) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyLaneId {
    #[new]
    fn new(value: u8) -> PyResult<Self> {
        if usize::from(value) >= hyphos::MAX_LANES {
            return Err(PyValueError::new_err("lane IDs are zero-based indexes below MAX_LANES"));
        }
        Ok(Self::wrap(LaneId(value)))
    }

    #[getter]
    const fn value(&self) -> u8 {
        self.inner.0
    }

    const fn __int__(&self) -> u8 {
        self.inner.0
    }

    fn __repr__(&self) -> String {
        format!("LaneId({})", self.inner.0)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }

    const fn __hash__(&self) -> u64 {
        self.inner.0 as u64
    }
}

impl PyInvocationId {
    pub(crate) const fn wrap(inner: InvocationId) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyInvocationId {
    #[new]
    const fn new(value: u32) -> Self {
        Self::wrap(InvocationId(value))
    }

    #[getter]
    const fn value(&self) -> u32 {
        self.inner.0
    }

    const fn __int__(&self) -> u32 {
        self.inner.0
    }

    fn __repr__(&self) -> String {
        format!("InvocationId({})", self.inner.0)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }

    const fn __hash__(&self) -> u64 {
        self.inner.0 as u64
    }
}

#[pymethods]
impl PyAuxGpioId {
    #[new]
    fn new(value: u8) -> PyResult<Self> {
        let inner = AuxGpioId(value);
        if !inner.is_valid() {
            return Err(PyValueError::new_err("auxiliary GPIO IDs are 1 through 4"));
        }
        Ok(Self { inner })
    }

    #[getter]
    const fn value(&self) -> u8 {
        self.inner.0
    }

    const fn __int__(&self) -> u8 {
        self.inner.0
    }

    fn __repr__(&self) -> String {
        format!("AuxGpioId({})", self.inner.0)
    }

    fn __eq__(&self, other: &Self) -> bool {
        self.inner == other.inner
    }

    const fn __hash__(&self) -> u64 {
        self.inner.0 as u64
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
