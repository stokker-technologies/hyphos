/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// A deterministic in-process `Link` for mesh tests: a scripted air that answers every transmission on the embassy clock.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{boxed::Box, cell::RefCell, collections::VecDeque, rc::Rc, vec, vec::Vec};

// Third Party Imports
use embassy_time::{Duration, Instant, Timer};

// Local Imports
use super::{Link, LinkCapabilities, LinkError, turnaround};
use hyphos_protocol::mesh::{self, Envelope, MAX_PACKET_SIZE};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/// Answers one transmitted envelope by scheduling arrivals on the air.
pub type Script = dyn FnMut(&Envelope, &mut VecDeque<Arrival>);

/* === Structs === */

/// A frame that reaches the simulated receiver at `at`, if it is listening then.
pub struct Arrival {
    pub at: Instant,
    pub bytes: Vec<u8>,
}

/// The shared medium: every transmission, the pending arrivals, and the script that answers transmissions.
pub struct Air {
    pub sent: Vec<(Instant, Envelope)>,
    pub arrivals: VecDeque<Arrival>,
    pub script: Box<Script>,
}

/// A half-duplex, LoRa-shaped link over a shared [`Air`]. Frames that arrive while it is not listening are lost.
pub struct SimulatedLink {
    air: Rc<RefCell<Air>>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Arrival {
    /// An encoded envelope arriving `delay_ms` from now.
    ///
    /// # Panics
    ///
    /// Panics if the envelope does not fit one protocol packet.
    #[must_use]
    pub fn packet(delay_ms: u64, packet: &Envelope) -> Self {
        let mut buffer = [0; MAX_PACKET_SIZE];
        let bytes = mesh::encode(packet, &mut buffer).expect("test envelopes fit one packet").to_vec();
        Self {
            at: Instant::now() + Duration::from_millis(delay_ms),
            bytes,
        }
    }

    /// A malformed frame arriving `delay_ms` from now.
    #[must_use]
    pub fn corrupt(delay_ms: u64) -> Self {
        Self {
            at: Instant::now() + Duration::from_millis(delay_ms),
            bytes: vec![0xff],
        }
    }
}

impl Air {
    /// A medium that answers transmissions with `script`.
    #[must_use]
    pub fn new(script: impl FnMut(&Envelope, &mut VecDeque<Arrival>) + 'static) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            sent: Vec::new(),
            arrivals: VecDeque::new(),
            script: Box::new(script),
        }))
    }
}

impl SimulatedLink {
    #[must_use]
    pub const fn new(air: Rc<RefCell<Air>>) -> Self {
        Self { air }
    }
}

impl Link for SimulatedLink {
    const CAPABILITIES: LinkCapabilities = LinkCapabilities {
        mtu: MAX_PACKET_SIZE,
        full_duplex: false,
        broadcast: true,
        reliable: false,
    };

    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        // Half duplex, like the radio it stands in for.
        turnaround().await;
        mesh::decode(frame).map_err(|_| LinkError::Failed).map(|packet| {
            let mut air = self.air.borrow_mut();
            air.sent.push((Instant::now(), packet.clone()));
            let Air { script, arrivals, .. } = &mut *air;
            script(&packet, arrivals);
            arrivals.make_contiguous().sort_by_key(|arrival| arrival.at);
        })
    }

    async fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LinkError> {
        let deadline = Instant::now() + timeout;
        // Frames Sent While The Receiver Was Not Listening Are Lost.
        self.air.borrow_mut().arrivals.retain(|arrival| arrival.at >= Instant::now());
        let arrival = self.air.borrow().arrivals.front().map(|arrival| arrival.at).filter(|at| *at <= deadline);
        let Some(at) = arrival else {
            Timer::at(deadline).await;
            return Err(LinkError::Timeout);
        };
        Timer::at(at).await;
        let bytes = self.air.borrow_mut().arrivals.pop_front().map(|arrival| arrival.bytes).unwrap_or_default();
        let length = bytes.len().min(buffer.len());
        buffer[..length].copy_from_slice(&bytes[..length]);
        Ok(length)
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
