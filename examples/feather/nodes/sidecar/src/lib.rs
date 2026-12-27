/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The sidecar: the `hyphos.gpio` operations over two auxiliary pins, one lane each.

// The sidecar drives the board's auxiliary pins, so the node only exists on the RP2040; hosts see its metadata.

#![no_std]

/* === Modules === */

#[cfg(target_arch = "arm")]
mod operations;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
#[cfg(target_arch = "arm")]
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex};

// Local Imports
#[cfg(target_arch = "arm")]
use hyphos::{AuxGpioId, FirmwareVersion, Lane, LaneId, LaneSet, Node, RequestError, gpio};
#[cfg(target_arch = "arm")]
use hyphos_board_feather_rp2040::{AuxiliaryPin, Board};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// Who the sidecar is, on its status screen and to hosts.
pub const METADATA: Metadata = Metadata::new("hyphos.sidecar", "Sidecar").description("Two auxiliary GPIOs.").tags(&["gpio"]);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[cfg(target_arch = "arm")]
pub struct Sidecar {
    pins: [Mutex<NoopRawMutex, Option<AuxiliaryPin>>; 2],
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[cfg(target_arch = "arm")]
impl Sidecar {
    pub fn initialize(board: &mut Board) -> Self {
        Self {
            pins: [Mutex::new(board.take_auxiliary(AuxGpioId(1)).ok()), Mutex::new(board.take_auxiliary(AuxGpioId(2)).ok())],
        }
    }

    /// GPIO `n` runs on lane `n - 1`.
    fn lane(id: AuxGpioId) -> Result<LaneSet, RequestError> {
        match id.0 {
            1 | 2 => Ok(LaneSet::one(LaneId(id.0 - 1))),
            _ => Err(RequestError::NotFound),
        }
    }

    fn pin(&self, id: AuxGpioId) -> Result<&Mutex<NoopRawMutex, Option<AuxiliaryPin>>, RequestError> {
        Self::lane(id)?;
        Ok(&self.pins[usize::from(id.0 - 1)])
    }
}

#[cfg(target_arch = "arm")]
impl Node for Sidecar {
    type Config = ();

    type Operations = (gpio::Configure, gpio::Pulse);

    type Events = ();

    const METADATA: Metadata = METADATA;

    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));

    const LANES: &'static [Lane] = &[Lane::new("hyphos.sidecar.gpio_1", "GPIO 1"), Lane::new("hyphos.sidecar.gpio_2", "GPIO 2")];
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
