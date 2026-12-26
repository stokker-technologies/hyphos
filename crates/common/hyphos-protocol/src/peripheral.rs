/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Boot-time peripheral availability reported by each node.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use serde::{Deserialize, Serialize};

// Local Imports
use crate::contract::Metadata;

/* === Constants === */

/// The most peripherals one node reports.
pub const MAX_PERIPHERALS: usize = 8;

/// The longest peripheral identifier, such as `adafruit.motor_featherwing`.
pub const MAX_PERIPHERAL_IDENTIFIER: usize = 32;

/* === Macros === */

/* === Type Aliases === */

pub type PeripheralIdentifier = heapless::String<MAX_PERIPHERAL_IDENTIFIER>;

/* === Structs === */

/// One peripheral's state, as `node.describe` lists it in boot order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PeripheralStatus {
    /// Whether the node serves its own operations only when this peripheral is ready.
    pub required: bool,

    pub state: PeripheralState,
}

/// One peripheral, named, as `node.peripheral` answers it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PeripheralReport {
    /// Its position in boot order, as in `node.describe`.
    pub index: u8,

    /// Its dotted metadata identifier.
    pub identifier: PeripheralIdentifier,

    pub required: bool,

    pub state: PeripheralState,
}

/// One declared peripheral as a node's descriptor lists it: its metadata and whether the node needs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeripheralDefinition {
    pub metadata: Metadata,

    pub required: bool,
}

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PeripheralState {
    /// It initialized and the node owns it.
    Ready,

    /// Its presence check found nothing; its pins stay at their safe levels.
    Absent,

    /// It was present but failed to initialize; its pins stay at their safe levels.
    Faulted,
}

/* === Traits === */

/* === Implementations === */

impl PeripheralStatus {
    /// Whether this peripheral puts the node in its fault state: required and not ready.
    #[must_use]
    pub const fn faults_node(&self) -> bool {
        self.required && !matches!(self.state, PeripheralState::Ready)
    }
}

/* === Public Functions === */

/// A peripheral identifier; `None` unless it is dotted and at most [`MAX_PERIPHERAL_IDENTIFIER`] bytes.
#[must_use]
pub fn peripheral_identifier(identifier: &str) -> Option<PeripheralIdentifier> {
    if crate::contract::is_dotted_id(identifier, MAX_PERIPHERAL_IDENTIFIER) {
        PeripheralIdentifier::try_from(identifier).ok()
    } else {
        None
    }
}

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_faults_node() {
        let status = |required, state| PeripheralStatus { required, state };
        assert!(status(true, PeripheralState::Faulted).faults_node());
        assert!(status(true, PeripheralState::Absent).faults_node());
        assert!(!status(true, PeripheralState::Ready).faults_node());
        assert!(!status(false, PeripheralState::Faulted).faults_node());
        assert!(peripheral_identifier("adafruit.motor_featherwing").is_some());
        assert!(peripheral_identifier("Motor").is_none());
    }
}
