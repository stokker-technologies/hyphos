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
use super::super::{Requested, Rotator};
use hyphos::{Context, Handle, LaneSet, RequestError as Error, motion};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<motion::MoveRelative> for Rotator {
    fn lanes(&self, request: &motion::MoveRelative) -> Result<LaneSet, Error> {
        self.lane(request.lane)
    }

    async fn call(&self, cx: &Context<'_, Self>, request: motion::MoveRelative) -> Result<(), Error> {
        let motion::Delta::Rotational { microdegrees } = request.delta else {
            return Err(Error::Unsupported);
        };
        self.turn(cx, request.lane, Requested::Relative(microdegrees), request.settings).await
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
