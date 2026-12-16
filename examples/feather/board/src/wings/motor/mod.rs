/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The DC Motor + Stepper FeatherWing (Adafruit 2927): its wiring and peripheral declaration, the PCA9685 driver for its
// stepper and DC ports, the portable stepper engine that runs on them, and on the RP2040 its bus device.

/* === Modules === */

pub mod pca9685;
pub mod plan;
mod stepper;

/* === Re-Exports === */

pub use plan::{Axis, Direction, Plan, nearest_heading_target, normalize_heading};
pub use stepper::{
    COMMAND_DEPTH, COMPLETION_DEPTH, Command, CommandReceiver, Commands, Completion, CompletionSender, Completions, Config, Duty, Handle,
    Mechanics, Microsteps, Move, Outcome, Power, Rejected, StepTiming, Stepper, StepperDriver, Timing,
};

#[cfg(target_arch = "arm")]
pub use rp2040::{MotorResources, MotorRunner, MotorUnavailable, MotorWing};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::hardware::{HardwareError, Reservation};
use hyphos_core::peripheral::{Claim, Electrical};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// Adafruit product 2927 at address `0x60`.
pub const METADATA: Metadata = Metadata::new("adafruit.motor_featherwing", "DC Motor + Stepper FeatherWing");

/// The PCA9685 on `0x60`, which also answers the all-call address `0x70`. Motor power comes from its own terminal.
pub const CLAIMS: &[Claim] = &[Claim::I2c { address: 0x60 }, Claim::I2c { address: 0x70 }];

pub const ELECTRICAL: Electrical = Electrical {
    min_mv: 2_300,
    max_mv: 5_500,
    current_ma: 10,
};

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Motor;

/// The wing as a peripheral.
pub struct MotorFeatherWing;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Motor {
    #[must_use]
    pub const fn standard() -> Self {
        Self
    }
}

impl Motor {
    pub(crate) fn reserve(self, reservation: &mut Reservation) -> Result<(), HardwareError> {
        let Self = self;
        reservation.i2c_address(0x60)?;
        // PCA9685 also listens to all-call by default.
        reservation.i2c_address(0x70)
    }
}

/* === Public Functions === */

/* === Private Functions === */

#[cfg(target_arch = "arm")]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports

    // Third Party Imports
    use defmt::Debug2Format;

    // Local Imports
    use super::{CLAIMS, ELECTRICAL, METADATA, MotorFeatherWing, pca9685};
    use crate::{I2cBus, bus::PolledI2cDevice};
    use hyphos_core::{
        boot::Outcome,
        peripheral::{Claim, Electrical, Peripheral},
    };
    use hyphos_protocol::contract::Metadata;

    /* === Constants === */

    /* === Macros === */

    /* === Type Aliases === */

    type I2cDevice = PolledI2cDevice<'static, embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex>;
    pub type MotorWing = pca9685::Wing<I2cDevice>;
    pub type MotorRunner = pca9685::WingRunner<I2cDevice>;

    /* === Structs === */

    #[derive(Debug, thiserror::Error)]
    #[error("motor initialization failed: {0}")]
    pub struct MotorUnavailable(#[source] pub pca9685::WingError<<I2cDevice as embedded_hal::i2c::ErrorType>::Error>);

    pub struct MotorResources {
        i2c: &'static I2cBus,
    }

    /* === Enums === */

    /* === Traits === */

    /* === Implementations === */

    impl MotorResources {
        pub(crate) const fn new(i2c: &'static I2cBus) -> Self {
            Self { i2c }
        }
        pub async fn connect(self) -> crate::Result<MotorWing> {
            let mut config = embassy_rp::i2c::Config::default();
            config.frequency = pca9685::MAXIMUM_I2C_FREQUENCY_HZ;
            MotorWing::connect(self.i2c.polled_device(config)).await.map_err(|error| MotorUnavailable(error).into())
        }
    }

    impl Peripheral for MotorFeatherWing {
        const METADATA: Metadata = METADATA;
        const CLAIMS: &'static [Claim] = CLAIMS;
        const ELECTRICAL: Electrical = ELECTRICAL;

        type Resources = MotorResources;
        type Ready = MotorWing;
        type Fault = ();

        async fn initialize(resources: MotorResources) -> Outcome<MotorWing, ()> {
            match resources.connect().await {
                Ok(wing) => Outcome::Ready(wing),
                // A wing that does not answer is reported absent; its bus stays idle.
                Err(error) => {
                    defmt::warn!("motor wing unavailable: {:?}", Debug2Format(&error));
                    Outcome::Absent
                }
            }
        }
    }

    /* === Public Functions === */

    /* === Private Functions === */

    /* === Tests === */
}

/* === Tests === */
