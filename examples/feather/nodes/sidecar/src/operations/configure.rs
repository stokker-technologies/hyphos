/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `hyphos.gpio.configure`: sets a pin's mode once its lane is free.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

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

impl Handle<gpio::Configure> for Sidecar {
    fn lanes(&self, request: &gpio::Configure) -> Result<LaneSet, RequestError> {
        Self::lane(request.gpio)
    }

    async fn call(&self, _cx: &Context<'_, Self>, request: gpio::Configure) -> Result<gpio::Configure, RequestError> {
        let mut pin = self.pin(request.gpio)?.lock().await;
        pin.as_mut().ok_or(RequestError::Unavailable)?.set(request.mode)?;
        Ok(request)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
