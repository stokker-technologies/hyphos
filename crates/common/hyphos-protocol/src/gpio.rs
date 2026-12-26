/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Auxiliary GPIO operations: `hyphos.gpio.configure` and `hyphos.gpio.pulse`.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::time::Duration;

// Third Party Imports
use postcard_schema::Schema;
use serde::{Deserialize, Serialize};

// Local Imports
use crate::{
    contract::{Metadata, Operation, OperationDefinition},
    node::{AuxGpioId, AuxGpioMode},
};

/* === Constants === */

/// The GPIO operations in the order the sidecar serves them.
pub const OPERATIONS: &[OperationDefinition] = &[Configure::DEFINITION, Pulse::DEFINITION];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// Sets an auxiliary GPIO's mode; the response echoes the mode now applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Configure {
    pub gpio: AuxGpioId,

    pub mode: AuxGpioMode,
}

/// Drives an auxiliary GPIO high for `duration_ms`, then low again; holding the GPIO's lane.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Pulse {
    pub gpio: AuxGpioId,

    pub duration_ms: u32,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Operation for Configure {
    type Request = Self;

    type Response = Self;

    const METADATA: Metadata = Metadata::new("hyphos.gpio.configure", "Configure GPIO").description("Sets an auxiliary GPIO's mode.");

    const WRITE: bool = true;
}

impl Operation for Pulse {
    type Request = Self;

    type Response = ();

    const METADATA: Metadata = Metadata::new("hyphos.gpio.pulse", "Pulse GPIO").description("Drives an auxiliary GPIO high, then low.");

    const WRITE: bool = true;

    // The longest pulse, plus a second of slack.
    const TIMEOUT: Option<Duration> = Some(Duration::from_secs(61));
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
