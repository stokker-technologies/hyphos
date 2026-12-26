/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.move_relative`: turns one axis by a delta, holding its lane until the motor settles.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use super::super::{MoveRelative, Reached, Requested, Rotator};
use hyphos::{Context, Handle, LaneSet, RequestError as Error};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<MoveRelative> for Rotator {
    fn lanes(&self, request: &MoveRelative) -> Result<LaneSet, Error> {
        self.lane(request.lane)
    }

    async fn call(&self, cx: &Context<'_, Self>, request: MoveRelative) -> Result<Reached, Error> {
        self.turn(cx, request.lane, Requested::Relative(request.microdegrees), request.settings).await
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
