/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The hardware an image declares, and the pad plan that follows from it, checked when the firmware builds.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::feather::{FeatherRp2040Rfm95, RED_LED};
use hyphos_core::peripheral::{self, Claim, Declaration, Level, Peripherals, Role};
use hyphos_protocol::node::{AuxGpioId, AuxGpioMode};

#[cfg(any(target_arch = "arm", test))]
use hyphos_protocol::node::{AuxGpioAccess, AuxGpioError};

/* === Constants === */

/// The header pins behind auxiliary GPIOs 1 to 4.
pub const AUXILIARY_PINS: [Role; 4] = [Role::D11, Role::D12, Role::D24, Role::D25];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// What an image attaches to the board: its peripherals, the red LED and its auxiliary GPIOs. Declare it as a constant,
/// so that a conflict fails the build.
#[derive(Clone, Copy, Debug)]
#[cfg_attr(not(any(target_arch = "arm", test)), allow(dead_code))]
pub struct Hardware {
    declarations: &'static [Declaration],
    claimed: [bool; 30],
    idle: [Level; 30],
    i2c: bool,
    red_led: bool,
    auxiliary: [Option<Auxiliary>; 4],
}

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Drive {
    Ma2,
    Ma4,
    Ma8,
    Ma12,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pull {
    None,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Auxiliary {
    InputOnly,

    PushPull { initial: AuxGpioMode, drive: Drive, pull: Pull },
}

/* === Traits === */

/* === Implementations === */

impl Auxiliary {
    #[must_use]
    pub const fn pulse_modes(self) -> (AuxGpioMode, AuxGpioMode) {
        match self {
            Self::PushPull { pull: Pull::Up, .. } => (AuxGpioMode::DriveLow, AuxGpioMode::HighImpedance),
            _ => (AuxGpioMode::DriveHigh, AuxGpioMode::DriveLow),
        }
    }
}

impl Hardware {
    /// The pads `P` claims, at their safe levels; every other pad stays high impedance.
    ///
    /// # Panics
    ///
    /// When the peripherals cannot share the board; see [`peripheral::verified`].
    #[must_use]
    pub const fn new<P: Peripherals>() -> Self {
        peripheral::verified::<FeatherRp2040Rfm95, P>();
        Self::plan(P::DECLARATIONS)
    }

    pub(crate) const fn plan(declarations: &'static [Declaration]) -> Self {
        let mut hardware = Self {
            declarations,
            claimed: [false; 30],
            idle: [Level::HighImpedance; 30],
            i2c: false,
            red_led: false,
            auxiliary: [None; 4],
        };
        let mut index = 0;
        while index < declarations.len() {
            let claims = declarations[index].claims;
            let mut claim = 0;
            while claim < claims.len() {
                match claims[claim] {
                    Claim::Pin { role, safe, .. } => hardware.claim(role, safe),
                    Claim::I2c { .. } => hardware.i2c = true,
                    Claim::Spi => {}
                }
                claim += 1;
            }
            index += 1;
        }
        hardware
    }

    /// Claims the onboard red LED on D13, which `Board::take_red_led` then hands out as an output.
    ///
    /// # Panics
    ///
    /// When a peripheral claims D13.
    #[must_use]
    pub const fn red_led(mut self) -> Self {
        // The LED pulls current through its resistor when driven high; a pulled-down pad keeps it dark.
        self.claim(RED_LED, Level::PullDown);
        self.red_led = true;
        self
    }

    /// Allocates auxiliary GPIO `id`, which `Board::take_auxiliary` then hands out.
    ///
    /// # Panics
    ///
    /// When `id` is not 1 to 4, or its pin is already claimed.
    #[must_use]
    pub const fn auxiliary(mut self, id: AuxGpioId, allocation: Auxiliary) -> Self {
        assert!(id.0 >= 1 && id.0 <= 4, "auxiliary GPIOs are numbered 1 to 4");
        let index = id.0 as usize - 1;
        let idle = match allocation {
            Auxiliary::PushPull { pull: Pull::Up, .. } => Level::PullUp,
            Auxiliary::PushPull { pull: Pull::Down, .. } => Level::PullDown,
            _ => Level::HighImpedance,
        };
        self.claim(AUXILIARY_PINS[index], idle);
        self.auxiliary[index] = Some(allocation);
        self
    }

    const fn claim(&mut self, role: Role, idle: Level) {
        let pad = FeatherRp2040Rfm95::gpio(role).expect("the board has no such pin") as usize;
        assert!(!self.claimed[pad], "a pin is claimed twice");
        assert!(!idle.drives(), "the board parks idle pins undriven; claim a pull instead");
        self.claimed[pad] = true;
        self.idle[pad] = idle;
    }
}

#[cfg(any(target_arch = "arm", test))]
impl Hardware {
    pub(crate) const fn i2c(&self) -> bool {
        self.i2c
    }

    pub(crate) const fn idle(&self, pin: u8) -> Level {
        self.idle[pin as usize]
    }

    pub(crate) const fn auxiliary_allocations(&self) -> [Option<Auxiliary>; 4] {
        self.auxiliary
    }

    pub(crate) fn auxiliary_access(&self) -> [AuxGpioAccess; 4] {
        core::array::from_fn(|index| match self.auxiliary[index] {
            Some(Auxiliary::InputOnly) => AuxGpioAccess::InputOnly,
            Some(Auxiliary::PushPull { .. }) => AuxGpioAccess::PushPull,
            None if FeatherRp2040Rfm95::gpio(AUXILIARY_PINS[index]).is_some_and(|pin| self.claimed[usize::from(pin)]) => {
                AuxGpioAccess::Reserved
            }
            None => AuxGpioAccess::NotAllocated,
        })
    }

    pub(crate) fn declares(&self, identifier: &str) -> bool {
        self.declarations.iter().any(|declaration| declaration.metadata.identifier == identifier)
    }

    pub(crate) const fn has_red_led(&self) -> bool {
        self.red_led
    }
}

/* === Public Functions === */

#[cfg(any(target_arch = "arm", test))]
pub(crate) fn authorize(access: [AuxGpioAccess; 4], id: AuxGpioId, mode: AuxGpioMode) -> Result<usize, AuxGpioError> {
    let index = id.0.checked_sub(1).map(usize::from).filter(|n| *n < 4).ok_or(AuxGpioError::InvalidId)?;
    match access[index] {
        AuxGpioAccess::NotAllocated => Err(AuxGpioError::NotAllocated),
        AuxGpioAccess::Reserved => Err(AuxGpioError::Reserved),
        AuxGpioAccess::InputOnly => match mode {
            AuxGpioMode::HighImpedance => Ok(index),
            AuxGpioMode::DriveHigh | AuxGpioMode::DriveLow => Err(AuxGpioError::ModeNotAllowed),
        },
        AuxGpioAccess::PushPull => Ok(index),
    }
}

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wings::tests::{MOTOR, OLED, RADIO, TFT};
    use hyphos_core::peripheral::{Capabilities, Electrical};
    use hyphos_protocol::contract::Metadata;

    const OUTPUT: Auxiliary = Auxiliary::PushPull {
        initial: AuxGpioMode::HighImpedance,
        drive: Drive::Ma12,
        pull: Pull::Up,
    };

    const D11_LOW: Declaration = Declaration {
        metadata: Metadata::new("acme.relay", "Relay"),
        claims: &[Claim::Pin {
            role: Role::D11,
            safe: Level::Low,
            needs: Capabilities::DIGITAL,
        }],
        electrical: Electrical::LOGIC_3V3,
        required: false,
    };

    fn assert_plan(hardware: &Hardware, i2c: bool, biased: &[(u8, Level)]) {
        assert_eq!(hardware.i2c(), i2c);
        for pin in 0..30 {
            let expected = biased.iter().find(|(biased, _)| *biased == pin).map_or(Level::HighImpedance, |(_, level)| *level);
            assert_eq!(hardware.idle(pin), expected, "GPIO {pin}");
        }
    }

    #[test]
    fn built_in_images_park_pads() {
        const SCREEN: [(u8, Level); 3] = [(5, Level::PullUp), (6, Level::PullUp), (9, Level::PullUp)];
        const SIDECAR: Hardware = Hardware::plan(&[RADIO, OLED]).auxiliary(AuxGpioId(1), OUTPUT).auxiliary(AuxGpioId(2), OUTPUT);
        assert_plan(&Hardware::plan(&[RADIO]).red_led(), false, &[(13, Level::PullDown)]);
        assert_plan(&Hardware::plan(&[RADIO, TFT]), true, &SCREEN);
        assert_plan(&Hardware::plan(&[RADIO, MOTOR]), true, &[]);
        assert_plan(&SIDECAR, true, &[SCREEN.as_slice(), &[(11, Level::PullUp), (12, Level::PullUp)]].concat());
        assert_eq!(
            SIDECAR.auxiliary_access(),
            [AuxGpioAccess::PushPull, AuxGpioAccess::PushPull, AuxGpioAccess::NotAllocated, AuxGpioAccess::NotAllocated]
        );
    }

    #[test]
    fn declares_listed_peripherals() {
        let gateway = Hardware::plan(&[RADIO, TFT]);
        assert!(gateway.declares(TFT.metadata.identifier) && !gateway.declares(OLED.metadata.identifier));
        assert!(!gateway.has_red_led() && gateway.red_led().has_red_led());
    }

    #[test]
    #[should_panic(expected = "a pin is claimed twice")]
    fn claimed_auxiliary_refused() {
        let _ = Hardware::plan(&[crate::wings::tests::D11]).auxiliary(AuxGpioId(1), OUTPUT);
    }

    #[test]
    #[should_panic(expected = "a pin is claimed twice")]
    fn auxiliary_allocated_twice() {
        let _ = Hardware::plan(&[]).auxiliary(AuxGpioId(1), OUTPUT).auxiliary(AuxGpioId(1), OUTPUT);
    }

    #[test]
    #[should_panic(expected = "numbered 1 to 4")]
    fn unknown_auxiliary_refused() {
        let _ = Hardware::plan(&[]).auxiliary(AuxGpioId(5), OUTPUT);
    }

    #[test]
    #[should_panic(expected = "parks idle pins undriven")]
    fn driven_idle_refused() {
        let _ = Hardware::plan(&[D11_LOW]);
    }
}
