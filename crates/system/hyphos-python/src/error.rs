/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Typed exception hierarchy mapped one category per facade error kind.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::{
    Bound, PyErr, PyResult, Python, create_exception,
    exceptions::PyException,
    prelude::PyModuleMethods,
    types::{PyAnyMethods, PyModule},
};

// Local Imports

/* === Constants === */

/* === Macros === */

create_exception!(hyphos, HyphosError, PyException, "Base of every Hyphos facade error.");

// Device discovery and connection.
create_exception!(hyphos, DeviceNotFoundError, HyphosError, "No matching directly attached Hyphos USB node could be discovered.");

create_exception!(
    hyphos,
    AmbiguousDeviceError,
    HyphosError,
    "More than one candidate matched an ambiguous selection: several \
     directly attached USB devices with no single coordinator among them, \
     or several Gateway.scan_one() roster matches."
);

create_exception!(hyphos, TransportError, HyphosError, "The USB device could not be opened or its connection was interrupted.");

create_exception!(hyphos, TimeoutError, HyphosError, "The request produced no response within its timeout.");

create_exception!(hyphos, ProtocolMismatchError, HyphosError, "The device speaks a different protocol version than this host.");

create_exception!(hyphos, UnexpectedResponseError, HyphosError, "The device answered with a payload that does not match the request.");

// Local validation.
create_exception!(hyphos, InvalidArgumentError, HyphosError, "A locally validated argument is outside the facade's accepted range.");

// Invocation outcomes.
create_exception!(hyphos, InvocationStoppedError, HyphosError, "An awaited invocation stopped before reaching its requested result.");

create_exception!(hyphos, InvocationFailedError, HyphosError, "An awaited invocation failed in its hardware driver.");

create_exception!(hyphos, NodeUnreachableError, HyphosError, "A mesh-attached node's gateway roster confirms it has gone dark.");

// Wire rejections, mapped one class per contract error kind.
create_exception!(hyphos, InvalidInputError, HyphosError, "Request values are malformed, out of range, or violate device limits.");

create_exception!(hyphos, UnsupportedError, HyphosError, "The addressed node or channel cannot perform this request.");

create_exception!(hyphos, UnauthorizedError, HyphosError, "The caller is not allowed to perform this request.");

create_exception!(hyphos, NotFoundError, HyphosError, "The addressed node, channel, or invocation does not exist.");

create_exception!(hyphos, BusyError, HyphosError, "The resource is executing conflicting work; retry after it completes.");

create_exception!(hyphos, ConflictError, HyphosError, "The node handle's state does not allow the request yet; change that state first.");

create_exception!(hyphos, LeasedError, HyphosError, "Another host holds the node's lease; writes wait until it is released or expires.");

create_exception!(hyphos, UnavailableError, HyphosError, "The node cannot serve the request right now; retry later.");

create_exception!(hyphos, DuplicateRequestError, HyphosError, "A request identifier was reused with different request contents.");

create_exception!(
    hyphos,
    OperationError,
    HyphosError,
    "The node lacks the operation, runs a different version of it, or the host has no descriptor for it."
);

create_exception!(
    hyphos,
    AuxGpioRejectedError,
    HyphosError,
    "Auxiliary GPIO permissions, pulse duration, or active state refused the request."
);

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) fn map_error(error: &hyphos::Error) -> PyErr {
    use hyphos::Error;

    let message = error.to_string();
    match error {
        Error::DeviceNotFound | Error::DeviceIdNotFound(_) => DeviceNotFoundError::new_err(message),
        Error::AmbiguousDevices(_) => AmbiguousDeviceError::new_err(message),
        Error::Device(_) | Error::Connection(_) => TransportError::new_err(message),
        Error::Timeout => TimeoutError::new_err(message),
        Error::ProtocolMismatch { .. } => ProtocolMismatchError::new_err(message),
        Error::UnexpectedResponse => UnexpectedResponseError::new_err(message),
        Error::InvalidArgument(_) | Error::Payload(_) => InvalidArgumentError::new_err(message),

        Error::InvocationStopped(_) => InvocationStoppedError::new_err(message),
        Error::InvocationFailed(_) => InvocationFailedError::new_err(message),
        Error::NodeUnreachable { .. } => NodeUnreachableError::new_err(message),
        Error::AuxGpio { gpio, reason } => Python::attach(|py| {
            let exception = AuxGpioRejectedError::new_err(message);
            let value = exception.value(py);
            if let Err(error) = value.setattr("gpio", crate::node::PyAuxGpioId { inner: *gpio }) {
                return error;
            }
            if let Err(error) = value.setattr("reason", crate::node::PyAuxGpioError { inner: *reason }) {
                return error;
            }
            exception
        }),
        Error::InvalidInput => InvalidInputError::new_err(message),
        Error::Unsupported => UnsupportedError::new_err(message),
        Error::Unauthorized => UnauthorizedError::new_err(message),
        Error::NotFound => NotFoundError::new_err(message),
        Error::Busy => BusyError::new_err(message),
        Error::Conflict => ConflictError::new_err(message),
        Error::Leased { .. } => LeasedError::new_err(message),
        Error::Unavailable => UnavailableError::new_err(message),
        Error::DuplicateRequest => DuplicateRequestError::new_err(message),
        Error::OperationMissing { .. } | Error::OperationMismatch { .. } | Error::UnknownOperation(_) => OperationError::new_err(message),
    }
}

pub(crate) fn register(py: Python<'_>, module: &Bound<'_, PyModule>) -> PyResult<()> {
    let exceptions = [
        ("HyphosError", py.get_type::<HyphosError>()),
        ("AuxGpioRejectedError", py.get_type::<AuxGpioRejectedError>()),
        ("DeviceNotFoundError", py.get_type::<DeviceNotFoundError>()),
        ("AmbiguousDeviceError", py.get_type::<AmbiguousDeviceError>()),
        ("TransportError", py.get_type::<TransportError>()),
        ("TimeoutError", py.get_type::<TimeoutError>()),
        ("ProtocolMismatchError", py.get_type::<ProtocolMismatchError>()),
        ("UnexpectedResponseError", py.get_type::<UnexpectedResponseError>()),
        ("InvalidArgumentError", py.get_type::<InvalidArgumentError>()),
        ("InvocationStoppedError", py.get_type::<InvocationStoppedError>()),
        ("InvocationFailedError", py.get_type::<InvocationFailedError>()),
        ("NodeUnreachableError", py.get_type::<NodeUnreachableError>()),
        ("InvalidInputError", py.get_type::<InvalidInputError>()),
        ("UnsupportedError", py.get_type::<UnsupportedError>()),
        ("UnauthorizedError", py.get_type::<UnauthorizedError>()),
        ("NotFoundError", py.get_type::<NotFoundError>()),
        ("BusyError", py.get_type::<BusyError>()),
        ("ConflictError", py.get_type::<ConflictError>()),
        ("LeasedError", py.get_type::<LeasedError>()),
        ("UnavailableError", py.get_type::<UnavailableError>()),
        ("DuplicateRequestError", py.get_type::<DuplicateRequestError>()),
        ("OperationError", py.get_type::<OperationError>()),
    ];
    for (name, exception) in exceptions {
        module.add(name, exception)?;
    }
    Ok(())
}

/* === Private Functions === */

/* === Tests === */
