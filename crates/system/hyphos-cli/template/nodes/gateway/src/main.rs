/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The gateway image: a Feather with an optional TFT wing whose link manager routes USB requests to the mesh.

#![no_std]
#![no_main]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use defmt::info;
use defmt_rtt as _;
use embassy_executor::Spawner;
use panic_probe as _;
use static_cell::StaticCell;

// Local Imports
use hyphos_board_feather_rp2040::{
    self as board, FeatherRp2040Rfm95, Hardware, Wing,
    radio::LoraRadio,
    wings::{TftFeatherWing, TftV2},
};
use hyphos_core::{
    boot::Boot,
    firmware::Firmware,
    link::{LinkManager, manager::Routes, usb::UsbLink},
    node::{self, Node as _},
    peripheral::{self, Optional},
};
use {{crate}}_node_gateway::Gateway;

/* === Constants === */

static NODE: StaticCell<node::Runtime<Gateway, board::Storage, board::Platform>> = StaticCell::new();
static ROUTES: StaticCell<Routes> = StaticCell::new();
static LINKS: StaticCell<Links> = StaticCell::new();

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<board::UsbReader, board::UsbWriter, board::RadioLink>;

type NodeFirmware = Firmware<Gateway, board::Storage, board::Platform, board::UsbReader, board::UsbWriter, board::RadioLink>;

type Peripherals = (Optional<LoraRadio>, Optional<TftFeatherWing>);

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    // The node runs above thread mode, so the screen's redraws never hold up the radio or USB.
    let node = board::priority::start_node_executor();
    node.spawn(defmt::unwrap!(gateway()));
    board::priority::serve_screen(spawner).await;
}

// Boot and serving are separate tasks: the boot's temporaries would otherwise widen the stack frame of every later
// poll of the serving task.
#[embassy_executor::task]
async fn gateway() {
    let spawner = board::priority::current_spawner().await;
    peripheral::verified::<FeatherRp2040Rfm95, Peripherals>();
    let hardware = defmt::unwrap!(Hardware::new().wing(Wing::Tft(TftV2::standard())).validate());
    let mut board = board::Board::start(spawner, Gateway::METADATA.identifier, hardware).await;
    let node_id = board.identity.node;
    let mut boot = Boot::new();
    let radio = defmt::unwrap!(boot.initialize::<Optional<LoraRadio>>(board.radio.take()).await);
    let display = defmt::unwrap!(boot.initialize::<Optional<TftFeatherWing>>(board.take_tft()).await).map(board::Display::Tft);
    let boot = boot.seal();
    defmt::assert!(boot.declares::<Peripherals>());
    let role = Gateway;
    let runtime = NODE
        .init_with(|| node::Runtime::compose(board.identity, node::storage::FlashStorage::new(board.flash), board.platform, boot, role));

    info!("gateway ready id={}", node_id.0);

    let (usb_reader, usb_writer) = board.usb;
    // A gateway is a node whose link manager routes USB requests to the other nodes over its radio.
    let firmware = Firmware::new(
        runtime,
        LINKS.init_with(|| LinkManager::new(UsbLink::new(usb_reader, usb_writer), radio).routing(ROUTES.init_with(Routes::new))),
    );
    let handle = firmware.handle();
    if let (Some(display), Some(snapshots)) = (display, handle.ui()) {
        display.hand_over(snapshots);
    }
    spawner.spawn(defmt::unwrap!(serve(firmware)));
}

#[embassy_executor::task]
async fn serve(firmware: NodeFirmware) -> ! {
    firmware.run().await
}

/* === Tests === */
