/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Typed Python USB discovery and node handles.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::prelude::*;

// Local Imports
use crate::{
    error::map_error,
    node::{PyNodeHandle, PyNodeInfo},
    runtime::awaitable,
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// Node identifiers the library knows; any dotted identifier is valid.
#[pyclass(name = "NodeKind", module = "hyphos", frozen)]
pub(crate) struct PyNodeKind;

#[pyclass(name = "DiscoveredNode", module = "hyphos", frozen, skip_from_py_object)]
pub(crate) struct PyDiscoveredNode {
    inner: hyphos::DiscoveredNode,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[pymethods]
impl PyNodeKind {
    #[classattr]
    const GATEWAY: &'static str = hyphos::kinds::GATEWAY;
}

#[pymethods]
impl PyDiscoveredNode {
    #[getter]
    fn info(&self) -> PyNodeInfo {
        PyNodeInfo::wrap(self.inner.info.clone())
    }
    #[getter]
    fn kind(&self) -> String {
        self.inner.kind().to_owned()
    }
    #[getter]
    fn port(&self) -> String {
        self.inner.port.clone()
    }
    fn connect<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let entry = self.inner.clone();
        pyo3_async_runtimes::tokio::future_into_py(py, async move {
            let node = entry.connect().await.map_err(|error| map_error(&error))?;
            Python::attach(|py| wrap_connected(py, node))
        })
    }
}

/* === Public Functions === */

#[pyfunction]
#[pyo3(signature = (identifier = None))]
pub(crate) fn discover(py: Python<'_>, identifier: Option<String>) -> PyResult<Bound<'_, PyAny>> {
    awaitable(py, async move {
        let nodes = match identifier {
            Some(identifier) => hyphos::discover_identifier(&identifier).await?,
            None => hyphos::discover().await?,
        };
        Ok(nodes.into_iter().map(|inner| PyDiscoveredNode { inner }).collect::<Vec<_>>())
    })
}

pub(crate) fn wrap_connected(py: Python<'_>, node: hyphos::ConnectedNode) -> PyResult<Py<PyAny>> {
    match node {
        hyphos::ConnectedNode::Gateway(inner) => Py::new(py, crate::gateway::PyGatewayNode::wrap(inner)).map(Py::into_any),
        hyphos::ConnectedNode::Generic(inner) => Py::new(py, PyNodeHandle::wrap(inner)).map(Py::into_any),
    }
}

/* === Private Functions === */

/* === Tests === */
