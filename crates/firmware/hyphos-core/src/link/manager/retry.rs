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

// Both windows fit a node that may transmit at once; `Radio::policy` adds the wait of one that spent its airtime.
pub const INTERACTIVE: Policy = Policy {
    attempts: 3,
    response_timeout: Duration::from_millis(200),
    retry_interval: Duration::from_millis(20),
};
pub const BACKGROUND: Policy = Policy {
    attempts: 1,
    response_timeout: Duration::from_millis(120),
    retry_interval: Duration::MIN,
};

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    pub attempts: u8,

    pub response_timeout: Duration,

    pub retry_interval: Duration,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_work_retries() {
        assert_eq!(BACKGROUND.attempts, 1);
        assert_eq!(BACKGROUND.response_timeout, Duration::from_millis(120));
    }
}
