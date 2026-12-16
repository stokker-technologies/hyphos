/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The FeatherWings this board can carry, one file each: wiring, peripheral declaration, driver and RP2040 resources.

/* === Modules === */

pub mod motor;
pub mod oled;
pub mod tft_v2;

/* === Re-Exports === */

pub use motor::{Motor, MotorFeatherWing};
pub use oled::{Oled, OledFeatherWing};
pub use tft_v2::{TftFeatherWing, TftV2};

#[cfg(target_arch = "arm")]
pub use motor::{MotorResources, MotorRunner, MotorUnavailable, MotorWing};
#[cfg(target_arch = "arm")]
pub use oled::{OledPanel, OledResources};
#[cfg(target_arch = "arm")]
pub use tft_v2::{TftPanel, TftResources};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wing {
    Tft(TftV2),

    Oled(Oled),

    Motor(Motor),
}

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{feather::FeatherRp2040Rfm95, radio};
    use hyphos_core::peripheral::{Board as _, Claim, Declaration, Electrical, verify};
    use hyphos_protocol::contract::Metadata;

    const fn declaration(metadata: Metadata, claims: &'static [Claim], electrical: Electrical) -> Declaration {
        Declaration {
            metadata,
            claims,
            electrical,
            required: false,
        }
    }

    fn check(declarations: &[Declaration]) {
        verify(
            FeatherRp2040Rfm95::PINS,
            FeatherRp2040Rfm95::RESERVED_I2C,
            FeatherRp2040Rfm95::IO_VOLTAGE_MV,
            FeatherRp2040Rfm95::CURRENT_BUDGET_MA,
            declarations,
        );
    }

    const RADIO: Declaration = declaration(radio::METADATA, radio::CLAIMS, radio::ELECTRICAL);
    const TFT: Declaration = declaration(tft_v2::METADATA, tft_v2::CLAIMS, tft_v2::ELECTRICAL);
    const OLED: Declaration = declaration(oled::METADATA, oled::CLAIMS, oled::ELECTRICAL);
    const MOTOR: Declaration = declaration(motor::METADATA, motor::CLAIMS, motor::ELECTRICAL);

    #[test]
    fn built_in_images_verify() {
        check(&[RADIO, TFT]);
        check(&[RADIO, MOTOR]);
        check(&[RADIO, OLED]);
        check(&[RADIO, OLED, MOTOR]);
        check(&[RADIO, TFT, MOTOR]);
    }

    #[test]
    #[should_panic(expected = "two peripherals claim the same pin")]
    fn tft_and_oled_conflict() {
        check(&[TFT, OLED]);
    }
}
