/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Bounded constant retry timing for gateway-owned LoRa exchanges.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_time::Duration;

// Local Imports

/* === Constants === */

pub const INTERACTIVE: Policy = Policy {
    attempts: 3,
    response_timeout: Duration::from_millis(200),
    short_attempts: 3,
    hold: Duration::MIN,
    retry_interval: Duration::from_millis(20),
};
pub const BACKGROUND: Policy = Policy {
    attempts: 1,
    response_timeout: Duration::from_millis(120),
    short_attempts: 1,
    hold: Duration::MIN,
    retry_interval: Duration::MIN,
};

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    pub attempts: u8,

    /// How long an attempt waits for a node that may transmit at once.
    pub response_timeout: Duration,

    /// How many attempts wait only that long; the rest also wait out `hold`.
    pub short_attempts: u8,

    /// How long the node may hold its answer for airtime.
    pub hold: Duration,

    pub retry_interval: Duration,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Policy {
    /// How long attempt number `attempt`, from zero, waits for an answer.
    #[must_use]
    pub fn window(&self, attempt: u8) -> Duration {
        if attempt < self.short_attempts { self.response_timeout } else { self.response_timeout + self.hold }
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_work_retries() {
        assert_eq!(BACKGROUND.attempts, 1);
        assert_eq!(BACKGROUND.window(0), Duration::from_millis(120));
    }
}
