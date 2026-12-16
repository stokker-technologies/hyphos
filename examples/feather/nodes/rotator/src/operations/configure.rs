/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.configure`: applies a stepper configuration to both axes, holding both lanes.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use super::super::{Configure, LANES, Rotator};
use hyphos::{Context, Handle, LaneSet, RequestError as Error};
use hyphos_board_feather_rp2040::wings::motor;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<Configure> for Rotator {
    fn lanes(&self, _request: &Configure) -> Result<LaneSet, Error> {
        self.lane(LANES[0])?;
        Ok(LaneSet::all(LANES.len()))
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: Configure) -> Result<(), Error> {
        if !request.is_valid() {
            return Err(Error::InvalidInput);
        }
        let mut axes = self.lock_all().await?;
        if axes.iter().any(|axis| axis.faulted) {
            return Err(Error::Unavailable);
        }
        // Both locks exclude other producers; the driver can only free space.
        if axes.iter().any(|axis| !axis.motor.can_accept()) {
            return Err(Error::Busy);
        }
        for (index, axis) in axes.iter_mut().enumerate() {
            let stepper = request.steppers[index];
            let config = motor::Config {
                mechanics: stepper.mechanics,
                power: stepper.power,
            };
            axis.motor.try_reconfigure(config).map_err(|_| Error::Busy)?;
            axis.configuration = Some(stepper);
            axis.homed = false;
            axis.position = 0;
        }
        for timing in &self.timings {
            timing.lock(|timing| timing.set(None));
        }
        Ok(())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
