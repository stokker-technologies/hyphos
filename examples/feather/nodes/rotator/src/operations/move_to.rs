/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.move_to`: turns one axis to an absolute heading, holding its lane until the motor settles.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use super::super::{MoveTo, Reached, Requested, Rotator};
use hyphos::{Context, Handle, LaneSet, RequestError as Error};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<MoveTo> for Rotator {
    fn lanes(&self, request: &MoveTo) -> Result<LaneSet, Error> {
        self.lane(request.lane)
    }

    async fn call(&self, cx: &Context<'_, Self>, request: MoveTo) -> Result<Reached, Error> {
        self.turn(cx, request.lane, Requested::Absolute(request.microdegrees), request.settings).await
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
