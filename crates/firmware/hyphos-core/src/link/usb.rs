/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The USB host link: COBS-framed requests in, responses out, full duplex.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::future::Future;

// Third Party Imports
use embassy_time::{Duration, with_timeout};

// Local Imports
use hyphos_protocol::{
    codec::{MAX_FRAME_SIZE, RequestFrame, decode_request_frame, encode_response},
    wire::ResponseEnvelope,
};

/* === Constants === */

const READ_CHUNK: usize = 64;
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The USB host link: a CDC endpoint pair the board hands over, read and written at once.
pub struct UsbLink<R, W> {
    reader: R,
    writer: W,
}

/// The receiving half: requests from the host.
pub struct UsbReceiver<R> {
    reader: R,
    frames: Accumulator,
    chunk: [u8; READ_CHUNK],
    pending: usize,
    consumed: usize,
    connected: bool,
}

/// The sending half: responses to the host.
pub struct UsbSender<W> {
    writer: W,
    connected: bool,
}

struct Accumulator {
    buffer: [u8; MAX_FRAME_SIZE],
    length: usize,
}

/* === Enums === */

/// What the host link delivered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Received {
    Frame(RequestFrame),

    /// The host went away; requests resume once it reconnects.
    Disconnected,
}

/* === Traits === */

pub trait FrameRead {
    type Error;

    fn wait_connected(&mut self) -> impl Future<Output = ()>;

    fn read(&mut self, buffer: &mut [u8]) -> impl Future<Output = Result<usize, Self::Error>>;
}

pub trait FrameWrite {
    type Error;

    fn wait_connected(&mut self) -> impl Future<Output = ()>;

    fn write(&mut self, frame: &[u8]) -> impl Future<Output = Result<(), Self::Error>>;
}

/* === Implementations === */

impl<R: FrameRead, W: FrameWrite> UsbLink<R, W> {
    pub const fn new(reader: R, writer: W) -> Self {
        Self { reader, writer }
    }

    pub fn split(self) -> (UsbReceiver<R>, UsbSender<W>) {
        (
            UsbReceiver {
                reader: self.reader,
                frames: Accumulator::new(),
                chunk: [0; READ_CHUNK],
                pending: 0,
                consumed: 0,
                connected: false,
            },
            UsbSender { writer: self.writer, connected: false },
        )
    }
}

impl<R: FrameRead> UsbReceiver<R> {
    /// The next request frame, or the host's disconnection.
    pub async fn receive(&mut self) -> Received {
        loop {
            if !self.connected {
                self.reader.wait_connected().await;
                defmt::info!("USB request endpoint connected");
                self.frames.reset();
                self.pending = 0;
                self.consumed = 0;
                self.connected = true;
            }
            while self.consumed < self.pending {
                let byte = self.chunk[self.consumed];
                self.consumed += 1;
                if let Some(frame) = self.frames.push(byte) {
                    return Received::Frame(frame);
                }
            }
            let Ok(length) = self.reader.read(&mut self.chunk).await else {
                defmt::info!("USB request endpoint disconnected");
                self.connected = false;
                return Received::Disconnected;
            };
            self.pending = length;
            self.consumed = 0;
        }
    }
}

impl<W: FrameWrite> UsbSender<W> {
    /// Writes one response; a host that stops draining loses it rather than stalling the node.
    pub async fn send(&mut self, response: &ResponseEnvelope) {
        let mut outgoing = [0; MAX_FRAME_SIZE];
        let Ok(frame) = encode_response(response, &mut outgoing) else {
            defmt::warn!("USB response frame overflow");
            return;
        };
        if !self.connected {
            self.writer.wait_connected().await;
            defmt::info!("USB response endpoint connected");
            self.connected = true;
        }
        match with_timeout(WRITE_TIMEOUT, self.writer.write(frame)).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => self.connected = false,
            Err(_) => {
                defmt::warn!("USB response write timed out; host not draining, dropping frame");
                self.connected = false;
            }
        }
    }
}

impl Accumulator {
    const fn new() -> Self {
        Self { buffer: [0; MAX_FRAME_SIZE], length: 0 }
    }

    fn reset(&mut self) {
        self.length = 0;
    }

    fn push(&mut self, byte: u8) -> Option<RequestFrame> {
        if self.length == self.buffer.len() {
            self.length = 0;
        }
        self.buffer[self.length] = byte;
        self.length += 1;
        if byte != 0 {
            return None;
        }
        let frame_length = self.length;
        self.length = 0;
        decode_request_frame(&mut self.buffer[..frame_length]).ok()
    }
}

/* === Public Functions === */

/// An in-memory USB host link for tests: the host end, and the reader and writer the manager takes.
#[cfg(feature = "std")]
#[must_use]
pub fn pipe() -> (pipe::Host, pipe::Reader, pipe::Writer) {
    pipe::new()
}

#[cfg(feature = "std")]
pub mod pipe {
    //! Byte queues standing in for a CDC endpoint pair; each side polls on a 1 ms timer.

    extern crate std;

    use std::{cell::RefCell, collections::VecDeque, rc::Rc, vec::Vec};

    use embassy_time::Timer;
    use hyphos_protocol::{
        codec::{MAX_FRAME_SIZE, decode_response, encode_request},
        wire::{RequestEnvelope, ResponseEnvelope},
    };

    use super::{FrameRead, FrameWrite};

    #[derive(Default)]
    struct Queues {
        requests: VecDeque<u8>,
        responses: VecDeque<Vec<u8>>,
    }

    /// The host's end: writes request frames and reads response frames.
    #[derive(Clone)]
    pub struct Host(Rc<RefCell<Queues>>);

    pub struct Reader(Rc<RefCell<Queues>>);

    pub struct Writer(Rc<RefCell<Queues>>);

    pub(super) fn new() -> (Host, Reader, Writer) {
        let queues = Rc::new(RefCell::new(Queues::default()));
        (Host(queues.clone()), Reader(queues.clone()), Writer(queues))
    }

    impl Host {
        pub fn request(&self, envelope: &RequestEnvelope) {
            let mut buffer = [0; MAX_FRAME_SIZE];
            let frame = encode_request(envelope, &mut buffer).expect("test requests fit one frame");
            self.0.borrow_mut().requests.extend(frame.iter().copied());
        }

        pub async fn response(&self) -> ResponseEnvelope {
            loop {
                let frame = self.0.borrow_mut().responses.pop_front();
                if let Some(mut frame) = frame {
                    return decode_response(&mut frame).expect("the manager writes whole response frames");
                }
                Timer::after_millis(1).await;
            }
        }
    }

    impl FrameRead for Reader {
        type Error = core::convert::Infallible;

        async fn wait_connected(&mut self) {}

        async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Self::Error> {
            loop {
                {
                    let mut queues = self.0.borrow_mut();
                    if !queues.requests.is_empty() {
                        let length = buffer.len().min(queues.requests.len());
                        for (slot, byte) in buffer.iter_mut().zip(queues.requests.drain(..length)) {
                            *slot = byte;
                        }
                        return Ok(length);
                    }
                }
                Timer::after_millis(1).await;
            }
        }
    }

    impl FrameWrite for Writer {
        type Error = core::convert::Infallible;

        async fn wait_connected(&mut self) {}

        fn write(&mut self, frame: &[u8]) -> impl Future<Output = Result<(), Self::Error>> {
            self.0.borrow_mut().responses.push_back(frame.to_vec());
            core::future::ready(Ok(()))
        }
    }
}

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use hyphos_protocol::{
        codec::{RequestFrame, RequestHeader, encode_request},
        error::Error,
        node::{self, NodeId, RequestId},
        wire::{PROTOCOL_VERSION, Request},
    };

    use super::Accumulator;

    fn envelope() -> hyphos_protocol::wire::RequestEnvelope {
        hyphos_protocol::wire::RequestEnvelope {
            version: PROTOCOL_VERSION,
            request_id: RequestId(7),
            destination: NodeId(566_114),
            request: Request::Node(node::Request::Status(node::Status)),
        }
    }

    #[test]
    fn corrupt_frames_delimiter() {
        let mut frames = Accumulator::new();
        let mut buffer = [0; hyphos_protocol::codec::MAX_FRAME_SIZE];
        let frame = encode_request(&envelope(), &mut buffer).unwrap();

        // A garbage prefix terminated by a zero is dropped silently.
        for byte in [0x17, 0x2A, 0x00] {
            assert!(frames.push(byte).is_none());
        }
        // The next complete frame decodes.
        let mut decoded = None;
        for &byte in frame {
            decoded = frames.push(byte);
        }
        assert_eq!(decoded, Some(RequestFrame::Request(envelope())));
    }

    #[test]
    fn other_version_rejected() {
        let mut frames = Accumulator::new();
        let mut buffer = [0; hyphos_protocol::codec::MAX_FRAME_SIZE];
        let older = hyphos_protocol::wire::RequestEnvelope {
            version: PROTOCOL_VERSION - 1,
            ..envelope()
        };
        let frame = encode_request(&older, &mut buffer).unwrap();
        let mut decoded = None;
        for &byte in frame {
            decoded = frames.push(byte);
        }
        let header = RequestHeader {
            version: PROTOCOL_VERSION - 1,
            request_id: RequestId(7),
            destination: NodeId(566_114),
        };
        assert_eq!(decoded, Some(RequestFrame::Rejected { header, error: Error::UnsupportedVersion }));
    }
}
