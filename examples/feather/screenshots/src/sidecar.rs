/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The sidecar node with its GPIO operations over remembered levels: the example's own drive RP2040 pads.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{cell::Cell, rc::Rc};

// Third Party Imports
use embassy_time::{Duration, Timer};

// Local Imports
use crate::Board;
use hyphos_core::node::{Context, Handle, Node};
use hyphos_protocol::{
    contract::{Lane, Metadata},
    error::Error,
    gpio,
    node::{AUX_GPIO_COUNT, AuxGpioAccess, AuxGpioId, AuxGpioMode, FirmwareVersion, LaneId, LaneSet},
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/// The auxiliary GPIOs' modes, shared between the node that sets them and the board that reports them.
pub(crate) type Pins = Rc<Cell<[AuxGpioMode; AUX_GPIO_COUNT]>>;

/* === Structs === */

pub(crate) struct Sidecar {
    pins: Pins,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Sidecar {
    /// The node and the board it runs on, which gives it GPIOs 1 and 2 as the example does.
    pub(crate) fn fitted() -> (Self, Board) {
        let mut board = Board::new();
        board.access[..2].fill(AuxGpioAccess::PushPull);
        (Self { pins: board.modes.clone() }, board)
    }

    fn lane(id: AuxGpioId) -> Result<LaneSet, Error> {
        match id.0 {
            1 | 2 => Ok(LaneSet::one(LaneId(id.0 - 1))),
            _ => Err(Error::NotFound),
        }
    }

    fn set(&self, id: AuxGpioId, mode: AuxGpioMode) {
        let mut modes = self.pins.get();
        modes[usize::from(id.0 - 1)] = mode;
        self.pins.set(modes);
    }
}

impl Node for Sidecar {
    type Config = ();
    type Operations = (gpio::Configure, gpio::Pulse);
    type Events = ();
    const METADATA: Metadata = hyphos_node_sidecar::METADATA;
    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));
    const LANES: &'static [Lane] = &[Lane::new("hyphos.sidecar.gpio_1", "GPIO 1"), Lane::new("hyphos.sidecar.gpio_2", "GPIO 2")];
}

// The handler finishes at once.
#[allow(clippy::unused_async_trait_impl)]
impl Handle<gpio::Configure> for Sidecar {
    fn lanes(&self, request: &gpio::Configure) -> Result<LaneSet, Error> {
        Self::lane(request.gpio)
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: gpio::Configure) -> Result<gpio::Configure, Error> {
        self.set(request.gpio, request.mode);
        Ok(request)
    }
}

impl Handle<gpio::Pulse> for Sidecar {
    fn lanes(&self, request: &gpio::Pulse) -> Result<LaneSet, Error> {
        Self::lane(request.gpio)
    }

    // The example's pads are pulled up, so a pulse drives them low.
    async fn call(&self, _cx: &Context<'_, Self>, request: gpio::Pulse) -> Result<(), Error> {
        self.set(request.gpio, AuxGpioMode::DriveLow);
        Timer::after(Duration::from_millis(u64::from(request.duration_ms))).await;
        self.set(request.gpio, AuxGpioMode::HighImpedance);
        Ok(())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
