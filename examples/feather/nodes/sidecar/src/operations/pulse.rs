/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.gpio.pulse`: drives a pin active for a duration, then idle, holding its lane.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_time::{Duration, Timer};

// Local Imports
use super::super::Sidecar;
use hyphos::{Context, Handle, LaneSet, RequestError, gpio};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Handle<gpio::Pulse> for Sidecar {
    fn lanes(&self, request: &gpio::Pulse) -> Result<LaneSet, RequestError> {
        if !(1..=60_000).contains(&request.duration_ms) {
            return Err(RequestError::InvalidInput);
        }
        Self::lane(request.gpio)
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: gpio::Pulse) -> Result<(), RequestError> {
        let mut pin = self.pin(request.gpio)?.lock().await;
        let pin = pin.as_mut().ok_or(RequestError::Unavailable)?;
        let (active, idle) = pin.allocation().pulse_modes();
        pin.set(active)?;
        Timer::after(Duration::from_millis(u64::from(request.duration_ms))).await;
        pin.set(idle)?;
        Ok(())
    }

    /// Returns a pulse that was cut short to its idle level.
    async fn cleanup(&self, cx: &Context<'_, Self>) -> Result<(), RequestError> {
        for lane in cx.lanes().iter() {
            let Some(pin) = self.pins.get(usize::from(lane.0)) else { continue };
            if let Some(pin) = pin.lock().await.as_mut() {
                let (_, idle) = pin.allocation().pulse_modes();
                pin.set(idle)?;
            }
        }
        Ok(())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
