/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Preserve Firmware Domain Errors At The Crate Boundary

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::{convert::Infallible, fmt::Debug};

// Third Party Imports

// Local Imports
use crate::{boot::CatalogError, link, node::storage};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

pub type Result<T, E = Infallible> = core::result::Result<T, Error<E>>;

/* === Structs === */

/* === Enums === */

#[derive(Debug, thiserror::Error)]
pub enum Error<E: Debug + 'static = Infallible> {
    #[error("boot catalog failed: {0}")]
    Catalog(#[from] CatalogError),

    #[error("storage failed: {0}")]
    Storage(#[from] storage::Error<E>),

    #[error("mesh link failed: {0}")]
    Mesh(#[from] link::Error),
}

/* === Traits === */

/* === Implementations === */

impl<E: Debug + 'static> defmt::Format for Error<E> {
    fn format(&self, formatter: defmt::Formatter<'_>) {
        defmt::write!(formatter, "{:?}", defmt::Debug2Format(self));
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
