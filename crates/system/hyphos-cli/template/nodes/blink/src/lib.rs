/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The blink starter node: one LED and two operations, free of hardware so the host can test it.
//
// An operation is a type implementing `Operation` with a dotted identifier, explicit request and response types, and
// its rules as constants. The node lists the operations it serves in `Node::Operations` and implements `Handle` for
// each. Copy this folder to start a node of your own; see "Authoring A Node" in the board guide.

#![no_std]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::cell::RefCell;

// Third Party Imports
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use embedded_hal::digital::OutputPin;
use postcard_schema::Schema;
use serde::{Deserialize, Serialize};

// Local Imports
use hyphos::{Context, FirmwareVersion, Handle, Metadata, Node, Operation, RequestError};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// `{{crate}}.blink.set`: turns the LED on or off.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Set {
    pub on: bool,
}

/// `{{crate}}.blink.toggle`: flips the LED.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Toggle {}

/// Whether the LED is lit after the call.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct State {
    pub on: bool,
}

/// The node, over any `embedded-hal` output. Handlers take `&self` because calls run concurrently, so the LED lives
/// behind a lock.
pub struct Blink<L> {
    led: Mutex<CriticalSectionRawMutex, RefCell<Led<L>>>,
}

struct Led<L> {
    pin: Option<L>,
    on: bool,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Operation for Set {
    type Request = Self;
    type Response = State;
    const METADATA: Metadata = Metadata::new("{{crate}}.blink.set", "Set").description("Turns the LED on or off.");
    const WRITE: bool = true;
}

impl Operation for Toggle {
    type Request = Self;
    type Response = State;
    const METADATA: Metadata = Metadata::new("{{crate}}.blink.toggle", "Toggle").description("Flips the LED.");
    const WRITE: bool = true;
}

impl<L: OutputPin> Blink<L> {
    /// Takes the LED and turns it off. Without one, as in images built to claim no hardware, every call is refused as
    /// unavailable.
    pub fn new(mut pin: Option<L>) -> Self {
        if let Some(pin) = &mut pin {
            let _ = pin.set_low();
        }
        Self {
            led: Mutex::new(RefCell::new(Led { pin, on: false })),
        }
    }

    fn set(&self, on: bool) -> Result<State, RequestError> {
        self.led.lock(|led| {
            let mut led = led.borrow_mut();
            let pin = led.pin.as_mut().ok_or(RequestError::Unavailable)?;
            let driven = if on { pin.set_high() } else { pin.set_low() };
            driven.map_err(|_| RequestError::Unavailable)?;
            led.on = on;
            Ok(State { on })
        })
    }

    fn is_on(&self) -> bool {
        self.led.lock(|led| led.borrow().on)
    }
}

impl<L: OutputPin + 'static> Node for Blink<L> {
    type Config = ();
    type Operations = (Set, Toggle);
    type Events = ();
    const METADATA: Metadata = Metadata::new("{{crate}}.blink", "Blink").description("Lights an LED on request.").tags(&["led"]);
    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));
}

// These handlers finish at once; real ones usually await a lock, a timer or a peripheral.
#[allow(clippy::unused_async_trait_impl)]
impl<L: OutputPin + 'static> Handle<Set> for Blink<L> {
    async fn call(&self, _cx: &Context<'_, Self>, request: Set) -> Result<State, RequestError> {
        self.set(request.on)
    }
}

#[allow(clippy::unused_async_trait_impl)]
impl<L: OutputPin + 'static> Handle<Toggle> for Blink<L> {
    async fn call(&self, _cx: &Context<'_, Self>, _request: Toggle) -> Result<State, RequestError> {
        self.set(!self.is_on())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
