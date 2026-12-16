/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.motion.move_together`: starts absolute turns on both axes at one instant, or none, as one invocation.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_futures::join::join;
use embassy_time::{Duration, Instant};

// Local Imports
use super::super::{LANES, Requested, Rotator, record_admission};
use hyphos::{Context, Handle, LaneSet, RequestError as Error, motion};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<motion::MoveTogether> for Rotator {
    fn lanes(&self, request: &motion::MoveTogether) -> Result<LaneSet, Error> {
        let [first, second] = request.moves.as_slice() else {
            return Err(Error::InvalidInput);
        };
        if first.lane == second.lane {
            return Err(Error::InvalidInput);
        }
        Ok(self.lane(first.lane)?.union(self.lane(second.lane)?))
    }

    async fn call(&self, cx: &Context<'_, Self>, request: motion::MoveTogether) -> Result<(), Error> {
        let mut axes = self.lock_all().await?;
        let mut targets = [(0, motion::Settings::default()); 2];
        for movement in &request.moves {
            let motion::Target::Rotational { microdegrees } = movement.target else {
                return Err(Error::Unsupported);
            };
            let index = usize::from(movement.lane.0);
            targets[index] = (axes[index].validate(Requested::Absolute(microdegrees), movement.settings)?, movement.settings);
        }
        // Both locks exclude other producers, so both motors still accept once the first has its command.
        if axes.iter().any(|axis| !axis.motor.can_accept()) {
            return Err(Error::Busy);
        }
        let start = Instant::now() + Duration::from_millis(20);
        let mut timeouts = [Duration::from_ticks(0); 2];
        for (index, axis) in axes.iter_mut().enumerate() {
            let (target, settings) = targets[index];
            timeouts[index] = axis.start_turn(cx.invocation(), target, settings, start)?;
            axis.active = Some(cx.invocation());
            record_admission(cx, LANES[index], target);
        }
        let [first, second] = &mut axes;
        let (first_result, second_result) = join(
            first.completion(cx.diagnostics(), cx.invocation(), timeouts[0]),
            second.completion(cx.diagnostics(), cx.invocation(), timeouts[1]),
        )
        .await;
        for (axis, result) in [(first, first_result), (second, second_result)] {
            result?;
            axis.active = None;
        }
        Ok(())
    }

    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        self.cleanup_axes(cx).await
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
