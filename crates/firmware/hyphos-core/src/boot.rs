/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// One-shot boot-time peripheral initialization and its sealed report.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use defmt::Format;

// Local Imports
use crate::peripheral::{Declared, Peripheral, Peripherals};
use hyphos_protocol::{
    contract::Metadata,
    peripheral::{MAX_PERIPHERALS, PeripheralDefinition, PeripheralReport, PeripheralState, PeripheralStatus, peripheral_identifier},
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// Initializes a node's peripherals in boot order, recording each outcome.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Boot {
    entries: heapless::Vec<Entry, MAX_PERIPHERALS>,
}

/// Every peripheral's outcome, sealed once boot finishes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BootReport {
    entries: heapless::Vec<Entry, MAX_PERIPHERALS>,
}

/// One peripheral's metadata and outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Entry {
    pub metadata: Metadata,

    pub status: PeripheralStatus,
}

/* === Enums === */

/// How a peripheral's initialization went.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome<T, F = ()> {
    Ready(T),
    Absent,
    Faulted(F),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum CatalogError {
    #[error("peripheral {0} is initialized twice")]
    Duplicate(&'static str),

    #[error("the peripheral catalog is full")]
    Full,
}

/* === Traits === */

/* === Implementations === */

impl Boot {
    #[must_use]
    pub const fn new() -> Self {
        Self { entries: heapless::Vec::new() }
    }

    /// Initializes one declared peripheral from the resources the board handed out, or records it absent when the
    /// board had none for it.
    ///
    /// # Errors
    ///
    /// The peripheral was already initialized, or the catalog is full.
    pub async fn initialize<D: Declared>(
        &mut self, resources: Option<<D::Peripheral as Peripheral>::Resources>,
    ) -> crate::Result<Option<<D::Peripheral as Peripheral>::Ready>> {
        let metadata = <D::Peripheral as Peripheral>::METADATA;
        let identifier = metadata.identifier;
        self.reserve(identifier)?;
        let outcome = match resources {
            Some(resources) => D::Peripheral::initialize(resources).await,
            None => Outcome::Absent,
        };
        let (state, ready) = match outcome {
            Outcome::Ready(ready) => (PeripheralState::Ready, Some(ready)),
            Outcome::Absent => (PeripheralState::Absent, None),
            Outcome::Faulted(fault) => {
                warn_fault(identifier, &fault);
                (PeripheralState::Faulted, None)
            }
        };
        let status = PeripheralStatus { required: D::REQUIRED, state };
        self.entries.push(Entry { metadata, status }).map_err(|_| CatalogError::Full)?;
        Ok(ready)
    }

    #[must_use]
    pub fn seal(self) -> BootReport {
        BootReport { entries: self.entries }
    }

    fn reserve(&self, identifier: &'static str) -> Result<(), CatalogError> {
        if self.entries.iter().any(|entry| entry.metadata.identifier == identifier) {
            return Err(CatalogError::Duplicate(identifier));
        }
        if self.entries.is_full() {
            return Err(CatalogError::Full);
        }
        Ok(())
    }
}

impl BootReport {
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[must_use]
    pub fn state(&self, identifier: &str) -> Option<PeripheralState> {
        self.entries.iter().find(|entry| entry.metadata.identifier == identifier).map(|entry| entry.status.state)
    }

    #[must_use]
    pub fn is_ready(&self, identifier: &str) -> bool {
        self.state(identifier) == Some(PeripheralState::Ready)
    }

    /// Whether peripheral `P` initialized.
    #[must_use]
    pub fn is_ready_of<P: Peripheral>(&self) -> bool {
        self.is_ready(P::METADATA.identifier)
    }

    /// Whether a required peripheral did not initialize, leaving the node in its fault state.
    #[must_use]
    pub fn faulted(&self) -> bool {
        self.entries.iter().any(|entry| entry.status.faults_node())
    }

    /// The named report for the peripheral at boot-order `index`.
    #[must_use]
    pub fn report(&self, index: u8) -> Option<PeripheralReport> {
        let entry = self.entries.get(usize::from(index))?;
        Some(PeripheralReport {
            index,
            identifier: peripheral_identifier(entry.metadata.identifier).unwrap_or_default(),
            required: entry.status.required,
            state: entry.status.state,
        })
    }

    /// Whether boot initialized exactly the peripherals `P` declares, in its order and with its requirements, so the
    /// build-time checks on `P` cover what actually runs.
    #[must_use]
    pub fn declares<P: Peripherals>(&self) -> bool {
        self.entries.len() == P::DECLARATIONS.len()
            && self.entries.iter().zip(P::DECLARATIONS).all(|(entry, declaration)| {
                entry.metadata.identifier == declaration.metadata.identifier && entry.status.required == declaration.required
            })
    }

    /// Every declared peripheral's metadata and requirement, for the node's descriptor.
    #[must_use]
    pub fn definitions(&self) -> heapless::Vec<PeripheralDefinition, MAX_PERIPHERALS> {
        self.entries
            .iter()
            .map(|entry| PeripheralDefinition {
                metadata: entry.metadata,
                required: entry.status.required,
            })
            .collect()
    }

    pub(crate) fn statuses(&self) -> heapless::Vec<PeripheralStatus, MAX_PERIPHERALS> {
        self.entries.iter().map(|entry| entry.status).collect()
    }
}

impl Format for CatalogError {
    fn format(&self, formatter: defmt::Formatter) {
        match self {
            Self::Duplicate(identifier) => defmt::write!(formatter, "peripheral {=str} initialized twice", identifier),
            Self::Full => defmt::write!(formatter, "peripheral catalog full"),
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn warn_fault<F: Format>(identifier: &str, fault: &F) {
    defmt::warn!("peripheral {=str} faulted: {}", identifier, fault);
}

/* === Tests === */
