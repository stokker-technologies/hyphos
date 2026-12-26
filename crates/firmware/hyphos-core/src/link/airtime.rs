/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Duty-cycle accounting for links in regulated bands.
//
// ERC Recommendation 70-03 and ETSI EN 300 220 measure a duty cycle as the transmitter's on-time over any one-hour
// period. A token bucket keeps that bound while still allowing short bursts, such as a paged descriptor read: it holds
// at most `burst` of airtime and refills at the rate that, together with one full burst, adds up to exactly the hourly
// allowance. Any hour therefore carries at most `burst + rate * 1 h = allowance` of airtime.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_time::{Duration, Instant};

// Local Imports

/* === Constants === */

/// The period a duty cycle is measured over.
pub const DUTY_CYCLE_PERIOD: Duration = Duration::from_secs(3_600);

const PERIOD_US: u64 = DUTY_CYCLE_PERIOD.as_micros();

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The airtime a transmitter may still spend, refilled continuously at its duty cycle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DutyCycle {
    /// Thousandths of the period the transmitter may be on; 1000 means no limit.
    permille: u16,

    /// The most airtime the bucket holds, in microseconds.
    burst_us: u64,

    /// The airtime left at `updated`, in microseconds.
    credit_us: u64,

    updated: Instant,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl DutyCycle {
    /// A full bucket for a `permille` duty cycle; the burst is a hundredth of the hourly allowance, at least one
    /// second and at most half of it.
    #[must_use]
    pub const fn new(permille: u16) -> Self {
        assert!(permille > 0 && permille <= 1_000, "a duty cycle is 1 to 1000 permille");
        let allowance = PERIOD_US * permille as u64 / 1_000;
        let mut burst_us = allowance / 100;
        if burst_us < 1_000_000 {
            burst_us = 1_000_000;
        }
        if burst_us > allowance / 2 {
            burst_us = allowance / 2;
        }
        Self {
            permille,
            burst_us,
            credit_us: burst_us,
            updated: Instant::from_ticks(0),
        }
    }

    #[must_use]
    pub const fn permille(&self) -> u16 {
        self.permille
    }

    /// How long until `airtime` may be spent; zero when it may be spent now.
    #[must_use]
    pub fn ready_in(&self, now: Instant, airtime: Duration) -> Duration {
        if self.unlimited() {
            return Duration::from_ticks(0);
        }
        self.refill_time(airtime.as_micros().min(self.burst_us).saturating_sub(self.credit_at(now)))
    }

    /// How long until `airtime` may be spent once the bucket is empty: the longest [`ready_in`](Self::ready_in) gets.
    #[must_use]
    pub fn longest_wait(&self, airtime: Duration) -> Duration {
        if self.unlimited() {
            return Duration::from_ticks(0);
        }
        self.refill_time(airtime.as_micros().min(self.burst_us))
    }

    /// Spends `airtime` at `now`.
    pub fn spend(&mut self, now: Instant, airtime: Duration) {
        if self.unlimited() {
            return;
        }
        self.credit_us = self.credit_at(now).saturating_sub(airtime.as_micros());
        self.updated = now;
    }

    /// Rounded up, so waiting this long always leaves enough credit.
    const fn refill_time(&self, missing_us: u64) -> Duration {
        Duration::from_micros((missing_us * PERIOD_US).div_ceil(self.refill_per_period()))
    }

    const fn unlimited(&self) -> bool {
        self.permille >= 1_000
    }

    /// The airtime the bucket gains per period: the allowance less one burst.
    const fn refill_per_period(&self) -> u64 {
        PERIOD_US * self.permille as u64 / 1_000 - self.burst_us
    }

    fn credit_at(&self, now: Instant) -> u64 {
        let elapsed = now.saturating_duration_since(self.updated).as_micros();
        let gained = u64::try_from(u128::from(elapsed) * u128::from(self.refill_per_period()) / u128::from(PERIOD_US)).unwrap_or(u64::MAX);
        self.credit_us.saturating_add(gained).min(self.burst_us)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    const PACKET: Duration = Duration::from_millis(100);

    #[test]
    fn burst_then_refill() {
        // A 10% band: 360 s an hour, of which 3.6 s may go out at once.
        let mut duty = DutyCycle::new(100);
        let start = Instant::from_secs(10);
        let mut now = start;
        let mut sent = 0;
        while duty.ready_in(now, PACKET) == Duration::from_ticks(0) {
            duty.spend(now, PACKET);
            sent += 1;
        }
        assert_eq!(sent, 36);
        let wait = duty.ready_in(now, PACKET);
        // The bucket refills at (360 - 3.6) s per hour, so 100 ms of airtime takes just over a second.
        assert!(wait > Duration::from_millis(1_000) && wait < Duration::from_millis(1_020), "{wait:?}");
        assert_eq!(duty.longest_wait(PACKET), wait);
        now += wait;
        assert_eq!(duty.ready_in(now, PACKET), Duration::from_ticks(0));
    }

    #[test]
    fn hour_within_allowance() {
        // Transmitting as fast as allowed for an hour never exceeds the allowance.
        let mut duty = DutyCycle::new(100);
        let start = Instant::from_secs(1);
        let mut now = start;
        let mut airtime = Duration::from_ticks(0);
        while now < start + DUTY_CYCLE_PERIOD {
            now += duty.ready_in(now, PACKET);
            if now >= start + DUTY_CYCLE_PERIOD {
                break;
            }
            duty.spend(now, PACKET);
            airtime += PACKET;
            now += PACKET;
        }
        assert!(airtime <= Duration::from_secs(360), "{airtime:?}");
        assert!(airtime >= Duration::from_secs(355), "{airtime:?}");
    }

    #[test]
    fn unlimited_never_waits() {
        let mut duty = DutyCycle::new(1_000);
        let now = Instant::from_secs(1);
        duty.spend(now, Duration::from_secs(10));
        assert_eq!(duty.ready_in(now, Duration::from_secs(10)), Duration::from_ticks(0));
    }

    #[test]
    fn narrow_band_burst_bounded() {
        // A 0.1% band allows 3.6 s an hour; the burst is half of that, never more.
        let duty = DutyCycle::new(1);
        assert_eq!(duty.burst_us, 1_000_000);
        assert_eq!(DutyCycle::new(10).burst_us, 1_000_000);
        assert_eq!(DutyCycle::new(100).burst_us, 3_600_000);
    }
}
