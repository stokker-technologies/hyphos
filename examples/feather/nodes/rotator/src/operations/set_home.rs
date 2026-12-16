/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.set_home`: homes one configured axis, holding its lane until the motor reports it homed.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_time::Duration;

// Local Imports
use super::super::Rotator;
use hyphos::{Context, Handle, LaneSet, RequestError as Error, motion};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<motion::SetHome> for Rotator {
    fn lanes(&self, request: &motion::SetHome) -> Result<LaneSet, Error> {
        self.lane(request.lane)
    }

    async fn call(&self, cx: &Context<'_, Self>, request: motion::SetHome) -> Result<(), Error> {
        let mut axis = self.axis(request.lane)?.lock().await;
        if axis.faulted {
            return Err(Error::Unavailable);
        }
        axis.configuration.ok_or(Error::Conflict)?;
        let invocation = cx.invocation();
        axis.run(cx.diagnostics(), invocation, Duration::from_secs(30), |motor| motor.try_set_home(invocation).map_err(|_| ())).await
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
