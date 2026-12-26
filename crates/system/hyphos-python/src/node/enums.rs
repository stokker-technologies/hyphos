/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Python node enums bindings.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use pyo3::prelude::*;

// Local Imports
use hyphos::node::{AuxGpioAccess, AuxGpioError, AuxGpioMode, Bootloader, InvocationState, PeripheralState};

/* === Constants === */

/* === Macros === */

unit_enum!(
    PyAuxGpioAccess, AuxGpioAccess, "AuxGpioAccess", "hyphos.node" {
        NotAllocated => NOT_ALLOCATED, "not_allocated";
        Reserved => RESERVED, "reserved";
        InputOnly => INPUT_ONLY, "input_only";
        PushPull => PUSH_PULL, "push_pull";
    }
);

unit_enum!(
    PyAuxGpioError, AuxGpioError, "AuxGpioError", "hyphos.node" {
        InvalidId => INVALID_ID, "invalid_id";
        NotAllocated => NOT_ALLOCATED, "not_allocated";
        Reserved => RESERVED, "reserved";
        ModeNotAllowed => MODE_NOT_ALLOWED, "mode_not_allowed";
        InvalidDuration => INVALID_DURATION, "invalid_duration";
        Busy => BUSY, "busy";
    }
);

unit_enum!(
    PyAuxGpioMode, AuxGpioMode, "AuxGpioMode", "hyphos.node" {
        HighImpedance => HIGH_IMPEDANCE, "high_impedance";
        DriveHigh => DRIVE_HIGH, "drive_high";
        DriveLow => DRIVE_LOW, "drive_low";
    }
);

unit_enum!(
    PyBootloader, Bootloader, "Bootloader", "hyphos.node" {
        Usb => USB, "usb";
    }
);

unit_enum!(
    PyInvocationState, InvocationState, "InvocationState", "hyphos.node" {
        Active => ACTIVE, "active";
        Completed => COMPLETED, "completed";
        Stopped => STOPPED, "stopped";
        Failed => FAILED, "failed";
    }
    methods {
                const fn is_terminal(&self) -> bool {
            !matches!(self.inner, InvocationState::Active)
        }
    }
);

unit_enum!(
    PyPeripheralState, PeripheralState, "PeripheralState", "hyphos.node" {
        Ready => READY, "ready";
        Absent => ABSENT, "absent";
        Faulted => FAULTED, "faulted";
    }
);

/* === Type Aliases === */

/* === Structs === */

#[pyclass(name = "AuxGpioAccess", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyAuxGpioAccess {
    pub(crate) inner: AuxGpioAccess,
}

#[pyclass(name = "AuxGpioError", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyAuxGpioError {
    pub(crate) inner: AuxGpioError,
}

#[pyclass(name = "AuxGpioMode", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyAuxGpioMode {
    pub(crate) inner: AuxGpioMode,
}

#[pyclass(name = "Bootloader", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyBootloader {
    pub(crate) inner: Bootloader,
}

#[pyclass(name = "InvocationState", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyInvocationState {
    pub(crate) inner: InvocationState,
}

#[pyclass(name = "PeripheralState", module = "hyphos.node", frozen, skip_from_py_object)]
#[derive(Clone)]
pub(crate) struct PyPeripheralState {
    pub(crate) inner: PeripheralState,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
