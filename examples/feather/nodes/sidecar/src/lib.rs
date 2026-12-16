/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The sidecar: the `hyphos.gpio` operations over two auxiliary pins, one lane each.

// The sidecar drives the board's auxiliary pins, so it only exists on the RP2040.
#![cfg(target_arch = "arm")]
#![no_std]

/* === Modules === */

mod operations;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex};

// Local Imports
use hyphos::{AuxGpioId, FirmwareVersion, Lane, LaneId, LaneSet, Metadata, Node, RequestError, gpio};
use hyphos_board_feather_rp2040::{AuxiliaryPin, Board};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

pub struct Sidecar {
    pins: [Mutex<NoopRawMutex, Option<AuxiliaryPin>>; 2],
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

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

impl Node for Sidecar {
    type Config = ();

    type Operations = (gpio::Configure, gpio::Pulse);

    type Events = ();

    const METADATA: Metadata = Metadata::new("hyphos.sidecar", "Sidecar").description("Two auxiliary GPIOs.").tags(&["gpio"]);

    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));

    const LANES: &'static [Lane] = &[Lane::new("hyphos.sidecar.gpio_1", "GPIO 1"), Lane::new("hyphos.sidecar.gpio_2", "GPIO 2")];
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
