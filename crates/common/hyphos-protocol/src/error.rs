/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Stable request rejection kinds shaped by the caller's corrective action.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::node::{AuxGpioError, AuxGpioId, LeaseHolder};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

pub type Result<T> = core::result::Result<T, Error>;

/* === Structs === */

/* === Enums === */

// Errors Encode As A Stable One-Byte Code; See `operation`. New Codes Must Carry No Payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum Error {
    #[error("{self:?}")]
    InvalidInput,

    #[error("{self:?}")]
    AuxGpio { gpio: AuxGpioId, reason: AuxGpioError },

    #[error("{self:?}")]
    Unsupported,

    #[error("{self:?}")]
    Unauthorized,

    #[error("{self:?}")]
    NotFound,

    #[error("{self:?}")]
    Busy,

    #[error("{self:?}")]
    Conflict,

    /// A write from a caller that does not hold the node's lease; `holder` does.
    #[error("{self:?}")]
    Leased { holder: LeaseHolder },

    #[error("{self:?}")]
    Unavailable,

    #[error("{self:?}")]
    UnsupportedVersion,

    #[error("{self:?}")]
    DuplicateRequestConflict,

    #[error("{self:?}")]
    UnknownOperation,

    /// The invocation ran past its operation's timeout and was cancelled.
    #[error("{self:?}")]
    Timeout,

    // A Code From Newer Firmware.
    #[error("{self:?}")]
    Unknown { code: u8 },
}

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
