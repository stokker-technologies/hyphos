/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Shared adapter between facade futures and Python awaitables.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    future::Future,
    sync::{Mutex, PoisonError},
};

// Third Party Imports
use pyo3::{
    exceptions::PyRuntimeError,
    prelude::*,
    types::{PyCFunction, PyDict, PyTuple},
};

// Local Imports
use crate::error::map_error;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) fn awaitable<'py, T>(
    py: Python<'py>, future: impl Future<Output = hyphos::Result<T>> + Send + 'static,
) -> PyResult<Bound<'py, PyAny>>
where
    T: for<'p> IntoPyObject<'p> + Send + 'static,
{
    coroutine(py, async move { future.await.map_err(|error| map_error(&error)) })
}

/// Wraps `future` in a Python coroutine, as the stubs' `async def` promises: it starts when awaited, so it needs no
/// running event loop before then and works with `asyncio.run` and `asyncio.create_task`.
pub(crate) fn coroutine<'py, T>(py: Python<'py>, future: impl Future<Output = PyResult<T>> + Send + 'static) -> PyResult<Bound<'py, PyAny>>
where
    T: for<'p> IntoPyObject<'p> + Send + 'static,
{
    let future = Mutex::new(Some(future));
    let begin = PyCFunction::new_closure(py, None, None, move |arguments: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
        let future = future.lock().unwrap_or_else(PoisonError::into_inner).take();
        let future = future.ok_or_else(|| PyRuntimeError::new_err("the call has already started"))?;
        pyo3_async_runtimes::tokio::future_into_py(arguments.py(), future).map(Bound::unbind)
    })?;
    py.import("hyphos._runtime")?.call_method1("run", (begin,))
}

/* === Private Functions === */

/* === Tests === */
