/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The firmware entry point: one node runtime and one link manager, run together for the life of the board.
//
// A firmware binary composes its runtime and its link manager into statics, then hands both here. The runtime handle is
// available before running, so the binary can start its own residents (a display, motor steppers) that watch the node.
//
// ```ignore
// static NODE: StaticCell<Runtime<Lamp, MyStorage, MyPlatform>> = StaticCell::new();
// static LINKS: StaticCell<LinkManager<MyUsbReader, MyUsbWriter, MyRadio>> = StaticCell::new();
//
// #[embassy_executor::main]
// async fn main(spawner: Spawner) {
//     let board = MyBoard::start(spawner).await;
//     let runtime = NODE.init(Runtime::compose(board.identity, board.storage, board.platform, boot, Lamp::new()));
//     let links = LINKS.init(LinkManager::new(UsbLink::new(board.usb_reader, board.usb_writer), board.radio));
//     Firmware::new(runtime, links).run().await
// }
// ```

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_futures::join::join;

// Local Imports
use crate::{
    link::{
        Link, LinkManager,
        usb::{FrameRead, FrameWrite},
    },
    node::{Node, Runner, Runtime, RuntimeHandle, storage::Storage},
    platform::Platform,
};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A node's runtime and link manager, ready to run.
pub struct Firmware<N, S, P, UR, UW, L>
where
    N: Node + 'static,
    S: Storage + 'static,
    P: Platform + 'static,
    UR: 'static,
    UW: 'static,
    L: 'static,
{
    runner: Runner<N, S, P>,
    handle: RuntimeHandle<N>,
    links: &'static mut LinkManager<UR, UW, L>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<N, S, P, UR, UW, L> Firmware<N, S, P, UR, UW, L>
where
    N: Node + 'static,
    S: Storage + 'static,
    P: Platform + 'static,
    UR: FrameRead + 'static,
    UW: FrameWrite + 'static,
    L: Link + 'static,
{
    /// Joins a composed runtime and the link manager that carries its requests.
    pub fn new(runtime: &'static mut Runtime<N, S, P>, links: &'static mut LinkManager<UR, UW, L>) -> Self {
        let (runner, handle) = runtime.split();
        Self { runner, handle, links }
    }

    /// The runtime's handle, for residents that watch the node (its display snapshots, for example).
    #[must_use]
    pub const fn handle(&self) -> RuntimeHandle<N> {
        self.handle
    }

    /// Runs the node and its links for the life of the firmware.
    pub async fn run(self) -> ! {
        let Self { runner, handle, links } = self;
        join(runner.run(), links.run(handle)).await;
        unreachable!("the runtime and the link manager never return")
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
