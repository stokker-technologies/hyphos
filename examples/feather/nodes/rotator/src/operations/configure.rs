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
use super::super::{Config, LANES, Rotator};
use hyphos::{Context, Handle, LaneSet, RequestError as Error, motion};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<motion::Configure> for Rotator {
    fn lanes(&self, _request: &motion::Configure) -> Result<LaneSet, Error> {
        self.lane(LANES[0])?;
        Ok(LaneSet::all(LANES.len()))
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: motion::Configure) -> Result<motion::Response, Error> {
        let config = Config::try_from(&request.configuration).map_err(|_| Error::InvalidInput)?;
        let mut axes = self.lock_all().await?;
        if axes.iter().any(|axis| axis.faulted) {
            return Err(Error::Unavailable);
        }
        // Both locks exclude other producers; the driver can only free space.
        if axes.iter().any(|axis| !axis.motor.can_accept()) {
            return Err(Error::Busy);
        }
        for (index, axis) in axes.iter_mut().enumerate() {
            axis.motor.try_reconfigure(config.motor(index)).map_err(|_| Error::Busy)?;
            axis.configuration = Some(config.steppers[index]);
            axis.homed = false;
            axis.position = 0;
        }
        Ok(motion::Response::Configured)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
