/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Board support for the Adafruit Feather RP2040 RFM95 used by Hyphos firmware, one file per physical board: the
// Feather itself (`feather`), its onboard radio (`radio`), and each FeatherWing it can carry (`wings`). The shared buses,
// the status display, auxiliary GPIO, USB and the status pixel are the subsystems those boards share.

#![no_std]

/* === Modules === */

pub mod bus;
pub mod display;
#[cfg(target_arch = "arm")]
pub mod error;
pub mod feather;
pub mod hardware;

#[cfg(target_arch = "arm")]
pub mod priority;
pub mod radio;
pub mod wings;

#[cfg(any(target_arch = "arm", test))]
mod auxiliary;

#[cfg(target_arch = "arm")]
mod status_led;

#[cfg(target_arch = "arm")]
mod usb;

/* === Re-Exports === */

#[cfg(target_arch = "arm")]
pub use error::{Error, Result};
pub use feather::FeatherRp2040Rfm95;
pub use hardware::{Auxiliary, Drive, Hardware, Pull};

#[cfg(target_arch = "arm")]
pub use auxiliary::AuxiliaryPin;

#[cfg(target_arch = "arm")]
pub use display::Display;

#[cfg(target_arch = "arm")]
pub use feather::{Board, Flash, I2cBus, Platform, RedLed, SecondaryCore, SpiBus, Storage};

#[cfg(target_arch = "arm")]
pub use radio::{Radio, RadioDelay, RadioKind, RadioLink, RadioUnavailable};

#[cfg(target_arch = "arm")]
pub use usb::{UsbReader, UsbWriter};

#[cfg(target_arch = "arm")]
pub use wings::{MotorResources, MotorRunner, MotorUnavailable, MotorWing, OledPanel, OledResources, TftPanel, TftResources};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
