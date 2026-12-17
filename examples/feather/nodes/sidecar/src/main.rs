/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The sidecar image: a Feather with an optional OLED wing and two auxiliary outputs it pulses on request.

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
    self as board, Auxiliary, Drive, FeatherRp2040Rfm95, Hardware, Pull, Wing,
    radio::LoraRadio,
    wings::{Oled, OledFeatherWing},
};
use hyphos_core::{
    boot::Boot,
    firmware::Firmware,
    link::{LinkManager, usb::UsbLink},
    node::{self, Node as _},
    peripheral::{self, Optional},
};
use hyphos_node_sidecar::Sidecar;
use hyphos_protocol::node::{AuxGpioId, AuxGpioMode};

/* === Constants === */

static NODE: StaticCell<node::Runtime<Sidecar, board::Storage, board::Platform>> = StaticCell::new();
static LINKS: StaticCell<Links> = StaticCell::new();

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<board::UsbReader, board::UsbWriter, board::RadioLink>;

type NodeFirmware = Firmware<Sidecar, board::Storage, board::Platform, board::UsbReader, board::UsbWriter, board::RadioLink>;

type Peripherals = (Optional<LoraRadio>, Optional<OledFeatherWing>);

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
    node.spawn(defmt::unwrap!(sidecar()));
    board::priority::serve_screen(spawner).await;
}

// Boot and serving are separate tasks: the boot's temporaries would otherwise widen the stack frame of every later
// poll of the serving task.
#[embassy_executor::task]
async fn sidecar() {
    let spawner = board::priority::current_spawner().await;
    peripheral::verified::<FeatherRp2040Rfm95, Peripherals>();
    let output = Auxiliary::PushPull {
        initial: AuxGpioMode::HighImpedance,
        drive: Drive::Ma12,
        pull: Pull::Up,
    };
    let hardware = Hardware::new().wing(Wing::Oled(Oled::standard())).auxiliary(AuxGpioId(1), output).auxiliary(AuxGpioId(2), output);
    let hardware = defmt::unwrap!(hardware.validate());
    let mut board = board::Board::start(spawner, Sidecar::METADATA.identifier, hardware).await;
    let node_id = board.identity.node;
    let mut boot = Boot::new();
    let radio = defmt::unwrap!(boot.initialize::<Optional<LoraRadio>>(board.radio.take()).await);
    let display = defmt::unwrap!(boot.initialize::<Optional<OledFeatherWing>>(board.take_oled()).await).map(board::Display::Oled);
    let boot = boot.seal();
    defmt::assert!(boot.declares::<Peripherals>());
    let sidecar = Sidecar::initialize(&mut board);
    let runtime = NODE
        .init_with(|| node::Runtime::compose(board.identity, node::storage::FlashStorage::new(board.flash), board.platform, boot, sidecar));

    info!("sidecar ready id={}", node_id.0);

    let (usb_reader, usb_writer) = board.usb;
    let firmware = Firmware::new(runtime, LINKS.init_with(|| LinkManager::new(UsbLink::new(usb_reader, usb_writer), radio)));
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
