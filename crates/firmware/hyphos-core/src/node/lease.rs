/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The node's lease: who may run writes, until when, and how a holder changes hands.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use super::Origin;
use hyphos_protocol::{
    Error,
    node::{LeaseHolder, LeaseStatus},
};

/* === Constants === */

/// How long a lease lasts without a command from its holder, unless the holder asks for another duration.
pub const LEASE_DURATION_MS: u32 = 60_000;

/// The shortest and longest durations a holder may ask for.
pub const LEASE_DURATION_RANGE_MS: core::ops::RangeInclusive<u32> = 1_000..=600_000;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The lease latch. Expiry counts down only while no work started under the lease runs.
#[derive(Clone, Copy, Debug)]
pub struct Lease {
    holder: Option<LeaseHolder>,
    duration_ms: u32,
    deadline_ms: u64,
    // When work started running under the lease; the countdown resumes from here once it stops.
    paused_at_ms: Option<u64>,
}

/* === Enums === */

/// Why a lease ended; [`crate::node::Node::finalize`] receives it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeaseEnd {
    /// The holder released it.
    Released,

    /// Its holder went silent for its whole duration, with no work running.
    Expired,

    /// A USB host, or the same gateway after a reboot, took it over.
    TakenOver,

    /// The USB host holding it disconnected.
    Disconnected,

    /// [`crate::node::Node::initialize`] failed, so the lease never became usable.
    InitializeFailed,

    /// The node is restarting.
    Restart,
}

/// What a request does to the lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    /// The caller holds the lease; its command renews it.
    Held,

    /// A read from someone else: the lease is untouched.
    Open,

    /// A write on a free node: the caller takes the lease.
    Acquire,

    /// A write from a caller that outranks the holder: the old lease ends and the caller takes a new one.
    Takeover,
}

/* === Traits === */

/* === Implementations === */

impl Lease {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            holder: None,
            duration_ms: LEASE_DURATION_MS,
            deadline_ms: 0,
            paused_at_ms: None,
        }
    }

    /// The lease holder a request from `origin` would be.
    #[must_use]
    pub const fn caller(origin: Origin) -> LeaseHolder {
        match origin {
            Origin::Usb => LeaseHolder::Usb,
            Origin::Lora { peer, session, .. } => LeaseHolder::Gateway { node: peer, session },
        }
    }

    #[must_use]
    pub const fn holder(&self) -> Option<LeaseHolder> {
        self.holder
    }

    /// Decides what a request does to the lease; a write from someone the holder outranks is refused.
    pub fn admit(&self, caller: LeaseHolder, write: bool) -> Result<Admission, Error> {
        let Some(holder) = self.holder else {
            return Ok(if write { Admission::Acquire } else { Admission::Open });
        };
        if holder == caller {
            return Ok(Admission::Held);
        }
        if !write {
            return Ok(Admission::Open);
        }
        match (holder, caller) {
            // USB always beats a gateway, and a rebooted gateway reclaims its own lease at once.
            (LeaseHolder::Gateway { .. }, LeaseHolder::Usb) => Ok(Admission::Takeover),
            (LeaseHolder::Gateway { node, .. }, LeaseHolder::Gateway { node: caller, .. }) if node == caller => Ok(Admission::Takeover),
            _ => Err(Error::Leased { holder }),
        }
    }

    /// Starts a lease for `holder` with the default duration.
    pub fn start(&mut self, holder: LeaseHolder, now_ms: u64) {
        self.holder = Some(holder);
        self.duration_ms = LEASE_DURATION_MS;
        self.paused_at_ms = None;
        self.renew(now_ms);
    }

    /// Restarts the countdown, as every command from the holder does.
    pub fn renew(&mut self, now_ms: u64) {
        self.deadline_ms = now_ms + u64::from(self.duration_ms);
        if self.paused_at_ms.is_some() {
            self.paused_at_ms = Some(now_ms);
        }
    }

    /// Sets how long the lease lasts without a command, and renews it.
    pub(crate) fn set_duration(&mut self, duration_ms: u32, now_ms: u64) -> Result<(), Error> {
        if !LEASE_DURATION_RANGE_MS.contains(&duration_ms) {
            return Err(Error::InvalidInput);
        }
        self.duration_ms = duration_ms;
        self.renew(now_ms);
        Ok(())
    }

    /// Advances the countdown: it stays paused while `busy`, and reports whether the lease has expired.
    pub(crate) fn tick(&mut self, now_ms: u64, busy: bool) -> bool {
        if self.holder.is_none() {
            return false;
        }
        match (self.paused_at_ms, busy) {
            (None, true) => self.paused_at_ms = Some(now_ms),
            (Some(paused_at_ms), false) => {
                self.deadline_ms += now_ms.saturating_sub(paused_at_ms);
                self.paused_at_ms = None;
            }
            _ => {}
        }
        self.paused_at_ms.is_none() && now_ms >= self.deadline_ms
    }

    /// Clears the lease, returning who held it.
    pub(crate) fn end(&mut self) -> Option<LeaseHolder> {
        self.paused_at_ms = None;
        self.holder.take()
    }

    #[must_use]
    pub fn status(&self, now_ms: u64) -> LeaseStatus {
        let remaining_ms = match (self.holder, self.paused_at_ms) {
            (None, _) => 0,
            (Some(_), Some(paused_at_ms)) => self.deadline_ms.saturating_sub(paused_at_ms),
            (Some(_), None) => self.deadline_ms.saturating_sub(now_ms),
        };
        LeaseStatus {
            holder: self.holder,
            duration_ms: self.duration_ms,
            remaining_ms: u32::try_from(remaining_ms).unwrap_or(u32::MAX),
        }
    }
}

impl Default for Lease {
    fn default() -> Self {
        Self::new()
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;
    use hyphos_protocol::node::{NodeId, SessionId};

    const GATEWAY: LeaseHolder = LeaseHolder::Gateway {
        node: NodeId(273_282),
        session: SessionId(1),
    };
    const REBOOTED: LeaseHolder = LeaseHolder::Gateway {
        node: NodeId(273_282),
        session: SessionId(2),
    };
    const OTHER: LeaseHolder = LeaseHolder::Gateway {
        node: NodeId(566_114),
        session: SessionId(1),
    };

    #[test]
    fn write_acquires_free_lease() {
        let lease = Lease::new();
        assert_eq!(lease.admit(GATEWAY, false), Ok(Admission::Open));
        assert_eq!(lease.admit(GATEWAY, true), Ok(Admission::Acquire));
    }

    #[test]
    fn holder_ranks_callers() {
        let mut lease = Lease::new();
        lease.start(GATEWAY, 0);
        assert_eq!(lease.admit(GATEWAY, true), Ok(Admission::Held));
        assert_eq!(lease.admit(GATEWAY, false), Ok(Admission::Held));
        // Reads stay open to everyone; writes from another gateway are refused.
        assert_eq!(lease.admit(OTHER, false), Ok(Admission::Open));
        assert_eq!(lease.admit(OTHER, true), Err(Error::Leased { holder: GATEWAY }));
        // USB and the same gateway after a reboot take it over.
        assert_eq!(lease.admit(LeaseHolder::Usb, true), Ok(Admission::Takeover));
        assert_eq!(lease.admit(REBOOTED, true), Ok(Admission::Takeover));
        // A gateway never takes a lease from USB.
        lease.start(LeaseHolder::Usb, 0);
        assert_eq!(lease.admit(GATEWAY, true), Err(Error::Leased { holder: LeaseHolder::Usb }));
    }

    #[test]
    fn expiry_pauses_while_busy() {
        let mut lease = Lease::new();
        lease.start(GATEWAY, 0);
        assert!(!lease.tick(10_000, false));
        // Work runs from 10 s to 100 s: the 50 s left are frozen.
        assert!(!lease.tick(10_000, true));
        assert!(!lease.tick(100_000, true));
        assert_eq!(lease.status(100_000).remaining_ms, 50_000);
        assert!(!lease.tick(100_000, false));
        assert!(!lease.tick(149_999, false));
        assert!(lease.tick(150_000, false));
    }

    #[test]
    fn commands_renew_duration() {
        let mut lease = Lease::new();
        lease.start(GATEWAY, 0);
        assert_eq!(lease.set_duration(500, 0), Err(Error::InvalidInput));
        lease.set_duration(5_000, 1_000).unwrap();
        assert!(!lease.tick(5_999, false));
        lease.renew(5_999);
        assert!(!lease.tick(10_998, false));
        assert!(lease.tick(10_999, false));
        assert_eq!(lease.end(), Some(GATEWAY));
        assert!(!lease.tick(20_000, false));
    }
}
