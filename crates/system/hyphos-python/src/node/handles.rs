/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node handles bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::time::Duration;

// Third Party Imports
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

// Local Imports
use super::{
    PyAuxGpioId, PyAuxGpioMode, PyBootloader, PyDeviceSelector, PyInvocationId, PyInvocationSnapshot, PyJournalEntry, PyJournalPage,
    PyLeaseStatus, PyNodeDescription, PyNodeDiagnostics, PyNodeId, PyNodeStatus, PyPeripheralReport,
};
use crate::runtime::{awaitable, coroutine};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[pyclass(name = "NodeHandle", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyNodeHandle {
    pub(crate) inner: hyphos::NodeHandle,
}

/// `async with node.lease():` holds the node's lease for the block and releases it on exit.
#[pyclass(name = "Lease", module = "hyphos.node", frozen, skip_from_py_object)]
pub(crate) struct PyLease {
    node: hyphos::NodeHandle,
    duration: Option<Duration>,
}

#[pyclass(name = "Invocation", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyInvocation {
    pub(super) inner: hyphos::Invocation,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl PyNodeHandle {
    pub(crate) const fn wrap(inner: hyphos::NodeHandle) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyNodeHandle {
    #[staticmethod]
    #[pyo3(signature = (selector = None, *, port = None, device = None))]
    fn connect<'py>(
        py: Python<'py>, selector: Option<&PyDeviceSelector>, port: Option<String>, device: Option<&PyNodeId>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let selector = crate::gateway::resolve_selector(selector, port, device)?;
        awaitable(py, async move { hyphos::NodeHandle::connect(selector).await.map(Self::wrap) })
    }

    #[getter]
    const fn id(&self) -> PyNodeId {
        PyNodeId::wrap(self.inner.id())
    }

    #[getter]
    const fn is_remote(&self) -> bool {
        self.inner.is_remote()
    }

    fn with_timeout(&self, seconds: f64) -> PyResult<Self> {
        let timeout = Duration::try_from_secs_f64(seconds).map_err(|error| PyValueError::new_err(error.to_string()))?;
        Ok(Self::wrap(self.inner.clone().with_timeout(timeout)))
    }

    fn describe<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.describe().await.map(PyNodeDescription::wrap) })
    }

    fn status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.status().await.map(PyNodeStatus::wrap) })
    }

    fn identify<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.identify().await })
    }

    /// Sets an auxiliary GPIO through `hyphos.gpio.configure`.
    fn set_gpio<'py>(&self, py: Python<'py>, gpio: &PyAuxGpioId, mode: &PyAuxGpioMode) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        let (gpio, mode) = (gpio.inner, mode.inner);
        awaitable(py, async move { node.configure_aux_gpio(gpio, mode).await })
    }

    /// Starts a pulse through `hyphos.gpio.pulse`; the invocation settles when the pulse ends.
    fn pulse_gpio<'py>(&self, py: Python<'py>, gpio: &PyAuxGpioId, duration: Duration) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        let gpio = gpio.inner;
        awaitable(py, async move { node.pulse_aux_gpio(gpio, duration).await.map(PyInvocation::wrap) })
    }

    fn diagnostics<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.diagnostics().await.map(PyNodeDiagnostics::wrap) })
    }

    fn journal_page<'py>(&self, py: Python<'py>, after_sequence: u32) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.journal_page(after_sequence).await.map(|inner| PyJournalPage { inner }) })
    }

    fn journal<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.journal().await.map(|entries| entries.into_iter().map(PyJournalEntry::wrap).collect::<Vec<_>>()) })
    }

    #[pyo3(signature = (bootloader = None))]
    fn restart<'py>(&self, py: Python<'py>, bootloader: Option<&PyBootloader>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        let bootloader = bootloader.map(|bootloader| bootloader.inner);
        awaitable(py, async move { node.restart(bootloader).await })
    }

    fn invocation_status<'py>(&self, py: Python<'py>, invocation: &PyInvocationId) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        let invocation = invocation.inner;
        awaitable(py, async move { node.invocation_status(invocation).await.map(PyInvocationSnapshot::wrap) })
    }

    fn poll<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.poll().await })
    }

    /// Takes the node's lease, or renews it, for `duration` seconds of silence (60 by default).
    #[pyo3(signature = (duration = None))]
    fn acquire_lease<'py>(&self, py: Python<'py>, duration: Option<f64>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        let duration = lease_duration(duration)?;
        awaitable(py, async move { node.acquire_lease(duration).await.map(PyLeaseStatus::wrap) })
    }

    /// Ends this host's lease; the node cancels the work started under it.
    fn release_lease<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.release_lease().await })
    }

    /// Every peripheral the node declared, named, in boot order.
    fn peripherals<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move {
            let reports = node.peripherals(&node.describe().await?).await?;
            Ok(reports.into_iter().map(|inner| PyPeripheralReport { inner }).collect::<Vec<_>>())
        })
    }

    fn lease_status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        awaitable(py, async move { node.lease().await.map(PyLeaseStatus::wrap) })
    }

    /// A context manager that holds the lease for an `async with` block.
    #[pyo3(signature = (duration = None))]
    fn lease(&self, duration: Option<f64>) -> PyResult<PyLease> {
        Ok(PyLease {
            node: self.inner.clone(),
            duration: lease_duration(duration)?,
        })
    }

    /// Reads the node's catalog: `{"operations": [...], "events": [...]}`, one dict per entry with its identifier, key,
    /// fingerprint and the per-node identifier or kind it takes.
    fn catalog<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        json_awaitable(py, async move {
            let catalog = node.catalog().await?;
            let descriptor = node.descriptor().await?;
            let entries = |entries: &[hyphos::CatalogEntry], identifier: &dyn Fn(hyphos::Key) -> Option<String>| {
                entries
                    .iter()
                    .zip(hyphos::operations::OPERATION_BASE..)
                    .map(|(entry, id)| {
                        serde_json::json!({
                            "identifier": identifier(entry.key),
                            "key": entry.key.0,
                            "fingerprint": entry.fingerprint.0,
                            "id": id,
                        })
                    })
                    .collect::<Vec<_>>()
            };
            Ok(serde_json::json!({
                "operations": entries(&catalog.operations, &|key| descriptor.operation_by_key(key).map(|operation| operation.identifier.clone())),
                "events": entries(&catalog.events, &|key| descriptor.event_by_key(key).map(|event| event.identifier.clone())),
            }))
        })
    }

    /// Reads the node's descriptor as a dict: its metadata, lanes, peripherals, operations with their schemas, and
    /// events.
    fn descriptor<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        json_awaitable(py, async move {
            let descriptor = node.descriptor().await?;
            serde_json::to_value(&*descriptor).map_err(|error| hyphos::Error::Payload(error.to_string()))
        })
    }

    /// Lists the operations the node serves, in identifier order, one dict per operation with its identifier, label,
    /// description, tags, per-node id and rules.
    fn operations<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.inner.clone();
        json_awaitable(py, async move {
            let descriptor = node.descriptor().await?;
            Ok(serde_json::Value::Array(
                descriptor
                    .operations
                    .iter()
                    .zip(hyphos::operations::OPERATION_BASE..)
                    .map(|(operation, id)| {
                        serde_json::json!({
                            "identifier": operation.identifier,
                            "label": operation.label,
                            "description": operation.description,
                            "tags": operation.tags,
                            "id": id,
                            "usb": operation.usb,
                            "mesh": operation.mesh,
                            "write": operation.write,
                            "priority": operation.priority,
                            "timeout_ms": operation.timeout_ms,
                        })
                    })
                    .collect(),
            ))
        })
    }

    /// Calls an operation by identifier, such as `hyphos.gpio.pulse`, with a JSON-compatible body.
    #[pyo3(signature = (operation, body = None))]
    fn operation<'py>(&self, py: Python<'py>, operation: String, body: Option<&Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        let body = json_body(body)?;
        let node = self.inner.clone();
        json_awaitable(py, async move { node.operation(&operation, &body).await })
    }

    /// Starts an operation by identifier, as `operation` does, and returns its invocation, which can be cancelled, once
    /// the node admits it.
    #[pyo3(signature = (operation, body = None))]
    fn start_operation<'py>(&self, py: Python<'py>, operation: String, body: Option<&Bound<'py, PyAny>>) -> PyResult<Bound<'py, PyAny>> {
        let body = json_body(body)?;
        let node = self.inner.clone();
        awaitable(py, async move { node.start_operation(&operation, &body).await.map(PyInvocation::wrap) })
    }

    fn invocation(&self, id: &PyInvocationId) -> PyInvocation {
        PyInvocation { inner: self.inner.invocation(id.inner) }
    }

    fn __repr__(&self) -> String {
        format!("NodeHandle(id=NodeId({}), is_remote={})", self.inner.id().0, if self.inner.is_remote() { "True" } else { "False" })
    }
}

impl PyInvocation {
    pub(crate) const fn wrap(inner: hyphos::Invocation) -> Self {
        Self { inner }
    }
}

#[pymethods]
impl PyInvocation {
    fn cancel<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let invocation = self.inner.clone();
        awaitable(py, async move { invocation.cancel().await.map(PyInvocationSnapshot::wrap) })
    }

    #[getter]
    const fn id(&self) -> PyInvocationId {
        PyInvocationId::wrap(self.inner.id())
    }

    fn status<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let invocation = self.inner.clone();
        awaitable(py, async move { invocation.status().await.map(PyInvocationSnapshot::wrap) })
    }

    fn completed<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let invocation = self.inner.clone();
        awaitable(py, async move { invocation.completed().await.map(PyInvocationSnapshot::wrap) })
    }

    fn settled<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let invocation = self.inner.clone();
        awaitable(py, async move { invocation.settled().await.map(PyInvocationSnapshot::wrap) })
    }

    fn __repr__(&self) -> String {
        format!("Invocation(id=InvocationId({}))", self.inner.id().0)
    }
}

#[pymethods]
impl PyLease {
    fn __aenter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let node = self.node.clone();
        let duration = self.duration;
        awaitable(py, async move { node.acquire_lease(duration).await.map(PyLeaseStatus::wrap) })
    }

    fn __aexit__<'py>(
        &self, py: Python<'py>, exc_type: &Bound<'py, PyAny>, exc_value: &Bound<'py, PyAny>, traceback: &Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let _ = (exc_type, exc_value, traceback);
        let node = self.node.clone();
        awaitable(py, async move { node.release_lease().await.map(|()| false) })
    }

    fn __repr__(&self) -> String {
        format!("Lease(node=NodeId({}))", self.node.id().0)
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn lease_duration(seconds: Option<f64>) -> PyResult<Option<Duration>> {
    seconds
        .map(|seconds| {
            Duration::try_from_secs_f64(seconds).map_err(|_| PyValueError::new_err("a lease duration is a positive number of seconds"))
        })
        .transpose()
}

fn json_body(body: Option<&Bound<'_, PyAny>>) -> PyResult<serde_json::Value> {
    let Some(body) = body else {
        return Ok(serde_json::Value::Null);
    };
    let text: String = body.py().import("json")?.call_method1("dumps", (body,))?.extract()?;
    serde_json::from_str(&text).map_err(|error| PyValueError::new_err(error.to_string()))
}

fn json_awaitable(
    py: Python<'_>, future: impl Future<Output = hyphos::Result<serde_json::Value>> + Send + 'static,
) -> PyResult<Bound<'_, PyAny>> {
    coroutine(py, async move {
        let value = future.await.map_err(|error| crate::error::map_error(&error))?;
        Python::attach(|py| -> PyResult<Py<PyAny>> { Ok(py.import("json")?.call_method1("loads", (value.to_string(),))?.unbind()) })
    })
}

/* === Tests === */
