/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Preserve Board Setup And Peripheral Failures

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

pub type Result<T> = core::result::Result<T, Error>;

/* === Structs === */

/* === Enums === */

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("radio failed: {0}")]
    Radio(#[from] crate::RadioUnavailable),

    #[error("motor wing failed: {0}")]
    Motor(#[from] crate::wings::MotorUnavailable),
}

/* === Traits === */

/* === Implementations === */

impl defmt::Format for Error {
    fn format(&self, formatter: defmt::Formatter<'_>) {
        defmt::write!(formatter, "{:?}", defmt::Debug2Format(self));
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
