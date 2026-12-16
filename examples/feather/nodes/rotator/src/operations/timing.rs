/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Reads how punctually an axis's last completed move ran.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use super::super::{ReadTiming, Rotator, Timing};
use hyphos::{Context, Handle, RequestError as Error};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

#[allow(clippy::unused_async_trait_impl)]
impl Handle<ReadTiming> for Rotator {
    async fn call(&self, _cx: &Context<'_, Self>, request: ReadTiming) -> Result<Option<Timing>, Error> {
        self.timing(request.lane)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
