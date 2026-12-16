/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.stop`: cancels the work on one axis's lane, then stops its motor; laneless so it never waits behind a move.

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

impl Handle<motion::Stop> for Rotator {
    fn lanes(&self, request: &motion::Stop) -> Result<LaneSet, Error> {
        // Validated like a lane, but held by nothing: a stop runs beside the move it stops.
        self.lane(request.lane).map(|_| LaneSet::EMPTY)
    }

    async fn call(&self, cx: &Context<'_, Self>, request: motion::Stop) -> Result<(), Error> {
        let lanes = self.lane(request.lane)?;
        cx.cancel(lanes);
        cx.idle(lanes).await;
        let mut axis = self.axis(request.lane)?.lock().await;
        let invocation = cx.invocation();
        axis.run(cx.diagnostics(), invocation, Duration::from_secs(30), |motor| motor.try_stop(invocation).map_err(|_| ())).await
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
