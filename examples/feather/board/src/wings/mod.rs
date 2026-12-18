/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The FeatherWings this board can carry, one file each: peripheral declaration, driver and RP2040 resources.

/* === Modules === */

pub mod motor;
pub mod oled;
pub mod tft_v2;

/* === Re-Exports === */

pub use motor::MotorFeatherWing;
pub use oled::OledFeatherWing;
pub use tft_v2::TftFeatherWing;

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

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{feather::FeatherRp2040Rfm95, radio};
    use hyphos_core::peripheral::{Board as _, Capabilities, Claim, Declaration, Electrical, Level, Role, verify};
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

    pub(crate) const RADIO: Declaration = declaration(radio::METADATA, radio::CLAIMS, radio::ELECTRICAL);
    pub(crate) const TFT: Declaration = declaration(tft_v2::METADATA, tft_v2::CLAIMS, tft_v2::ELECTRICAL);
    pub(crate) const OLED: Declaration = declaration(oled::METADATA, oled::CLAIMS, oled::ELECTRICAL);
    pub(crate) const MOTOR: Declaration = declaration(motor::METADATA, motor::CLAIMS, motor::ELECTRICAL);

    /// A device on the pin of auxiliary GPIO 1, which no built-in wing uses.
    pub(crate) const D11: Declaration = declaration(
        Metadata::new("acme.button", "Button"),
        &[Claim::Pin {
            role: Role::D11,
            safe: Level::PullUp,
            needs: Capabilities::DIGITAL,
        }],
        Electrical::LOGIC_3V3,
    );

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

    #[test]
    #[should_panic(expected = "reserves for itself")]
    fn bus_pin_refused() {
        const CLAIMS: &[Claim] = &[Claim::Pin {
            role: Role::Sck,
            safe: Level::PullUp,
            needs: Capabilities::DIGITAL,
        }];
        check(&[declaration(Metadata::new("acme.button", "Button"), CLAIMS, Electrical::LOGIC_3V3)]);
    }
}
