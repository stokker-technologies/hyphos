/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The rotator's operations: turn, stop, home and configure its two stepper axes, and read how punctually a move ran.

/* === Modules === */

/* === Re-Exports === */

pub use hyphos_board_feather_rp2040::wings::motor::{Mechanics, Microsteps, Power, Timing};

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use postcard_schema::Schema;
use serde::{Deserialize, Serialize};

// Local Imports
use hyphos::{LaneId, Metadata, Operation};

/* === Constants === */

/// Stop runs ahead of queued traffic.
pub const STOP_PRIORITY: u8 = 16;

/// The highest absolute heading, just under a full turn.
pub const MAXIMUM_HEADING: i32 = 359_999_999;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// An axis's top speed in degrees per second and its acceleration in degrees per second squared.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Limits {
    pub speed: u16,

    pub acceleration: u16,
}

/// One axis's motor and the limits its moves keep to.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct StepperConfiguration {
    pub mechanics: Mechanics,

    pub limits: Limits,

    pub power: Power,
}

/// A move's speed and acceleration; an omitted value uses the axis limit.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Settings {
    pub speed: Option<u16>,

    pub acceleration: Option<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct MoveTo {
    pub lane: LaneId,

    /// The heading, from 0 up to [`MAXIMUM_HEADING`]; the axis takes the shorter way round.
    pub microdegrees: i32,

    pub settings: Settings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct MoveRelative {
    pub lane: LaneId,

    pub microdegrees: i32,

    pub settings: Settings,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct MoveTogether {
    pub moves: heapless::Vec<MoveTo, 2>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Stop {
    pub lane: LaneId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct SetHome {
    pub lane: LaneId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Configure {
    pub steppers: [StepperConfiguration; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct ReadTiming {
    pub lane: LaneId,
}

/// Where an axis settled.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, Schema)]
pub struct Reached {
    pub microdegrees: i32,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Operation for MoveTo {
    type Request = Self;

    type Response = Reached;

    const METADATA: Metadata = Metadata::new("hyphos.rotator.move_to", "Move to").description("Turns one axis to an absolute heading.");

    const WRITE: bool = true;
}

impl Operation for MoveRelative {
    type Request = Self;

    type Response = Reached;

    const METADATA: Metadata = Metadata::new("hyphos.rotator.move_relative", "Move relative").description("Turns one axis by a delta.");

    const WRITE: bool = true;
}

impl Operation for MoveTogether {
    type Request = Self;

    type Response = ();

    const METADATA: Metadata =
        Metadata::new("hyphos.rotator.move_together", "Move together").description("Starts absolute moves on both axes at once.");

    const WRITE: bool = true;
}

impl Operation for Stop {
    type Request = Self;

    type Response = ();

    const METADATA: Metadata = Metadata::new("hyphos.rotator.stop", "Stop").description("Cancels an axis's move and stops its motor.");

    const WRITE: bool = true;

    const PRIORITY: u8 = STOP_PRIORITY;
}

impl Operation for SetHome {
    type Request = Self;

    type Response = ();

    const METADATA: Metadata = Metadata::new("hyphos.rotator.set_home", "Set home").description("Homes an axis at its current position.");

    const WRITE: bool = true;
}

impl Operation for Configure {
    type Request = Self;

    type Response = ();

    const METADATA: Metadata = Metadata::new("hyphos.rotator.configure", "Configure").description("Configures both axes and unhomes them.");

    const WRITE: bool = true;
}

impl Operation for ReadTiming {
    type Request = Self;

    type Response = Option<Timing>;

    const METADATA: Metadata =
        Metadata::new("hyphos.rotator.timing", "Timing").description("How punctually the axis's last completed move ran.");
}

impl StepperConfiguration {
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.mechanics.is_valid() && self.limits.speed > 0 && self.limits.acceleration > 0 && self.power.is_valid()
    }
}

impl Configure {
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.steppers[0].is_valid() && self.steppers[1].is_valid()
    }
}

impl Settings {
    #[must_use]
    pub const fn is_valid_for(self, limits: Limits) -> bool {
        matches!(self.speed, None | Some(1..))
            && matches!(self.acceleration, None | Some(1..))
            && match self.speed {
                Some(speed) => speed <= limits.speed,
                None => true,
            }
            && match self.acceleration {
                Some(acceleration) => acceleration <= limits.acceleration,
                None => true,
            }
    }

    #[must_use]
    pub const fn speed(self, limits: Limits) -> u16 {
        match self.speed {
            Some(speed) => speed,
            None => limits.speed,
        }
    }

    #[must_use]
    pub const fn acceleration(self, limits: Limits) -> u16 {
        match self.acceleration {
            Some(acceleration) => acceleration,
            None => limits.acceleration,
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits { speed: 360, acceleration: 720 };

    fn stepper() -> StepperConfiguration {
        StepperConfiguration {
            mechanics: Mechanics {
                full_steps: 200,
                microsteps: Microsteps::Eight,
                reversed: false,
            },
            limits: LIMITS,
            power: Power { moving: 25, holding: 10 },
        }
    }

    #[test]
    fn omitted_settings_limits() {
        let settings = Settings::default();
        assert!(settings.is_valid_for(LIMITS));
        assert_eq!(settings.speed(LIMITS), 360);
        assert_eq!(settings.acceleration(LIMITS), 720);
    }

    #[test]
    fn requested_settings_limits() {
        assert!(
            Settings {
                speed: Some(180),
                acceleration: Some(360)
            }
            .is_valid_for(LIMITS)
        );
        assert!(!Settings { speed: Some(0), acceleration: None }.is_valid_for(LIMITS));
        assert!(!Settings { speed: Some(361), acceleration: None }.is_valid_for(LIMITS));
    }

    #[test]
    fn rejects_unsafe_steppers() {
        assert!(Configure { steppers: [stepper(); 2] }.is_valid());
        let mut broken = stepper();
        broken.mechanics.full_steps = 0;
        assert!(!Configure { steppers: [stepper(), broken] }.is_valid());
        broken = stepper();
        broken.limits.speed = 0;
        assert!(!broken.is_valid());
        broken = stepper();
        broken.power.moving = 101;
        assert!(!broken.is_valid());
    }
}
