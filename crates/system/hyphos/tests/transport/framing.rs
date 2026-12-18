/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Exercise The Host Runtime Through In-Process Byte Streams.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

// Third Party Imports
use tokio::{
    io::{AsyncRead, AsyncWriteExt, ReadBuf},
    time::{Instant, timeout},
};

// Local Imports
use hyphos::testing::FrameReader;
use hyphos_protocol::codec::MAX_FRAME_SIZE;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A port whose reads complete empty `empty_reads` times before it delivers `bytes`, then forever.
struct EmptyingPort {
    empty_reads: u32,
    bytes: &'static [u8],
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl AsyncRead for EmptyingPort {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        if self.empty_reads > 0 {
            self.empty_reads -= 1;
        } else {
            buffer.put_slice(std::mem::take(&mut self.bytes));
        }
        Poll::Ready(Ok(()))
    }
}

/* === Public Functions === */

/* === Private Functions === */

#[tokio::test(start_paused = true)]
async fn splits_multiple_chunk() {
    let mut frames = FrameReader::new(b"\x01\x02\0\x03\0".as_slice());
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x01\x02\0");
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x03\0");
    assert_eq!(frames.next_frame().await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn reassembles_frames_reads() {
    let (host, mut device) = tokio::io::duplex(64);
    let mut frames = FrameReader::new(host);
    device.write_all(b"\x01\x02").await.unwrap();
    device.write_all(b"\x03\0\x04").await.unwrap();
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x01\x02\x03\0");
    device.write_all(b"\0").await.unwrap();
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x04\0");
}

#[tokio::test(start_paused = true)]
async fn discards_overlong_resynchronizes() {
    let mut bytes = vec![1_u8; MAX_FRAME_SIZE + 16];
    bytes.push(0);
    bytes.extend_from_slice(b"\x07\0");
    let mut frames = FrameReader::new(bytes.as_slice());
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x07\0");
}

#[tokio::test(start_paused = true)]
async fn skips_lone_corruption() {
    let mut frames = FrameReader::new(b"\0\0\x05\0".as_slice());
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x05\0");
    assert_eq!(frames.next_frame().await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn windows_serial_empty() {
    let mut frames = FrameReader::windows_serial(EmptyingPort { empty_reads: 2, bytes: b"\x05\0" });
    assert_eq!(frames.next_frame().await.unwrap().unwrap(), b"\x05\0");
}

#[tokio::test(start_paused = true)]
async fn windows_serial_closes() {
    let started = Instant::now();
    let mut frames = FrameReader::windows_serial(EmptyingPort { empty_reads: 0, bytes: b"" });
    assert_eq!(timeout(Duration::from_secs(1), frames.next_frame()).await.unwrap().unwrap(), None);
    // Virtual time passes only while the reader sleeps, so this also shows it does not spin.
    assert!(started.elapsed() >= Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn other_streams_empty() {
    let mut frames = FrameReader::new(EmptyingPort { empty_reads: 1, bytes: b"\x05\0" });
    assert_eq!(frames.next_frame().await.unwrap(), None);
}

/* === Tests === */
