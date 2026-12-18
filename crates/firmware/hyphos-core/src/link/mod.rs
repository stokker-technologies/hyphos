/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Links: the adapters a node talks through, and the manager that owns them.
//
// A link adapter owns its medium. It knows what the medium can do (`LinkCapabilities`), and it enforces the medium's
// rules itself: a half-duplex radio pauses before every transmission so its peer is listening again, and a radio in a
// regulated band spends airtime against its duty cycle. The `LinkManager` asks a link when it may next send
// (`Link::ready_in`) before it schedules a transmission, and the link holds a transmission back until then anyway.

/* === Modules === */

pub mod airtime;
mod lora;
pub mod manager;
#[cfg(feature = "std")]
pub mod simulated;
pub mod usb;

/* === Re-Exports === */

pub use lora::{Band, LoraConfig, LoraLink, MAX_POWER_DBM};
pub use manager::LinkManager;

/* === Imports === */

// Standard Library Imports
use core::future::Future;

// Third Party Imports
use embassy_time::{Duration, Instant, Timer};

// Local Imports
use hyphos_protocol::mesh::{self, Envelope, Frame, MAX_PACKET_SIZE};

/* === Constants === */

/// The pause before a half-duplex link transmits, so a peer that just transmitted is listening again.
pub const HALF_DUPLEX_TURNAROUND: Duration = Duration::from_millis(2);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// What a link can do; the mesh shapes its exchanges to fit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LinkCapabilities {
    /// The largest frame the link carries; at least the protocol's packet size.
    pub mtu: usize,

    /// Whether the link sends and receives at once; a half-duplex link pauses before every transmission.
    pub full_duplex: bool,

    /// Whether one frame reaches every peer, which discovery relies on.
    pub broadcast: bool,

    /// Whether the link itself guarantees delivery; replay protection stays either way.
    pub reliable: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SendTiming {
    pub turnaround_ms: u32,

    pub preparation_ms: u32,

    pub transmit_ms: u32,
}

/// Carries mesh envelopes over a [`Link`]: encodes, decodes, and listens until a deadline.
pub struct Transceiver<L> {
    link: L,
}

/* === Enums === */

/// How a link failed one frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("no frame arrived before the deadline")]
    Timeout,

    #[error("the link failed")]
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("link failed")]
    Link,

    #[error("mesh packet encoding or decoding failed")]
    Packet,

    #[error("mesh receive window expired")]
    Timeout,
}

/* === Traits === */

/// A packet link: `LoRa` today, simulated in tests, `WiFi` or `BLE` later. USB is the host link beside it.
pub trait Link {
    const CAPABILITIES: LinkCapabilities;

    /// Transmits one frame to every peer in range, first waiting out the medium's rules: the half-duplex turnaround
    /// and any duty-cycle wait.
    fn send(&mut self, frame: &[u8]) -> impl Future<Output = Result<(), LinkError>>;

    /// Receives one frame into `buffer`, returning its length, or `Timeout` once `timeout` passes. A link may
    /// return `Timeout` early; the transceiver listens again until its own deadline.
    fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> impl Future<Output = Result<usize, LinkError>>;

    /// How long until the medium lets the link send a frame of `length` bytes; zero when it may send now.
    fn ready_in(&self, _length: usize) -> Duration {
        Duration::from_ticks(0)
    }

    /// The longest [`send`](Self::send) takes for a frame of `length` bytes once the medium's budget is spent. A peer
    /// on the same medium may take this long to answer.
    fn longest_send(&self, _length: usize) -> Duration {
        Duration::MIN
    }

    /// How long the last transmission took the hardware, when the link measures it.
    fn send_timing(&self) -> SendTiming {
        SendTiming::default()
    }
}

/* === Implementations === */

impl<L: Link> Transceiver<L> {
    pub const fn new(link: L) -> Self {
        const { assert!(L::CAPABILITIES.mtu >= MAX_PACKET_SIZE, "a link carries at least one protocol packet") };
        Self { link }
    }

    pub async fn send(&mut self, packet: &Envelope) -> Result<(), Error> {
        let mut buffer = [0_u8; MAX_PACKET_SIZE];
        let encoded = mesh::encode(packet, &mut buffer).map_err(|_| Error::Packet)?;
        self.link.send(encoded).await.map_err(|_| Error::Link)
    }

    /// How long until the link may send a packet of the largest size; the manager waits this out before it starts
    /// an exchange.
    #[must_use]
    pub fn ready_in(&self) -> Duration {
        self.link.ready_in(MAX_PACKET_SIZE)
    }

    /// The longest a peer's answer may wait for the medium, whatever its size.
    #[must_use]
    pub fn longest_answer(&self) -> Duration {
        self.link.longest_send(MAX_PACKET_SIZE)
    }

    #[must_use]
    pub fn last_send_timing(&self) -> SendTiming {
        self.link.send_timing()
    }

    /// Receives the next envelope. Only the responder answers rejections, so here one costs its own packet, not the
    /// rest of the window.
    pub async fn receive_timeout(&mut self, duration: Duration) -> Result<Envelope, Error> {
        let deadline = Instant::now() + duration;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if let Frame::Envelope(envelope) = self.receive_frame_timeout(remaining).await? {
                return Ok(envelope);
            }
        }
    }

    /// Receives envelopes and request rejections, so the responder can answer a frame it cannot serve.
    pub async fn receive_frame_timeout(&mut self, duration: Duration) -> Result<Frame, Error> {
        let deadline = Instant::now() + duration;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining == Duration::MIN {
                return Err(Error::Timeout);
            }
            let mut buffer = [0_u8; MAX_PACKET_SIZE];
            match self.link.receive(&mut buffer, remaining).await {
                // A Malformed Frame Costs One Packet, Not The Remaining Receive Budget.
                Ok(length) => {
                    if let Ok(frame) = mesh::decode_frame(&buffer[..length]) {
                        return Ok(frame);
                    }
                }
                Err(LinkError::Timeout) if Instant::now() < deadline => {}
                Err(LinkError::Timeout) => return Err(Error::Timeout),
                Err(LinkError::Failed) => return Err(Error::Link),
            }
        }
    }
}

/* === Public Functions === */

/// Waits out the half-duplex turnaround and returns how long that took; adapters call it before transmitting.
pub async fn turnaround() -> u32 {
    let started = Instant::now();
    Timer::after(HALF_DUPLEX_TURNAROUND).await;
    elapsed_ms(started, Instant::now())
}

/* === Private Functions === */

pub(crate) fn elapsed_ms(started: Instant, completed: Instant) -> u32 {
    u32::try_from(completed.duration_since(started).as_millis()).unwrap_or(u32::MAX)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turnaround_retains_guard() {
        assert!(HALF_DUPLEX_TURNAROUND >= Duration::from_millis(2));
    }
}
