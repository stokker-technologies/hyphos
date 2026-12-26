/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The blink image: the Feather board, its onboard red LED, its optional LoRa radio, and the node runtime.

#![no_std]
#![no_main]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use defmt_rtt as _;
use embassy_executor::Spawner;
use panic_probe as _;
use static_cell::StaticCell;

// Local Imports
use hyphos_board_feather_rp2040::{self as board, Hardware, RedLed, radio::LoraRadio};
use hyphos_core::{
    boot::Boot,
    firmware::Firmware,
    link::{LinkManager, usb::UsbLink},
    node::{self, Node as _},
    peripheral::Optional,
};
use hyphos_node_blink::Blink;

/* === Constants === */

static NODE: StaticCell<node::Runtime<Blink<RedLed>, board::Storage, board::Platform>> = StaticCell::new();
static LINKS: StaticCell<Links> = StaticCell::new();

/// What the image attaches to the board. A conflict between its peripherals, or with the pins claimed here, fails the
/// build.
const HARDWARE: Hardware = Hardware::new::<Peripherals>().red_led();

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<board::UsbReader, board::UsbWriter, board::RadioLink>;

type NodeFirmware = Firmware<Blink<RedLed>, board::Storage, board::Platform, board::UsbReader, board::UsbWriter, board::RadioLink>;

/// Every peripheral this image may use, checked against the board's pins at compile time.
type Peripherals = (Optional<LoraRadio>,);

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

// Boot and serving are separate tasks: the boot's temporaries would otherwise widen the stack frame of every later
// poll of the serving task.
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let mut board = board::Board::start(spawner, Blink::<RedLed>::METADATA.identifier, &HARDWARE).await;
    let mut boot = Boot::new();
    let radio = defmt::unwrap!(boot.initialize::<Optional<LoraRadio>>(board.radio.take()).await);
    let boot = boot.seal();
    defmt::assert!(boot.declares::<Peripherals>());
    let node = Blink::new(board.take_red_led());
    let runtime = NODE
        .init_with(|| node::Runtime::compose(board.identity, node::storage::FlashStorage::new(board.flash), board.platform, boot, node));
    defmt::info!("blink ready id={}", board.identity.node.0);
    let (usb_reader, usb_writer) = board.usb;
    let firmware = Firmware::new(runtime, LINKS.init_with(|| LinkManager::new(UsbLink::new(usb_reader, usb_writer), radio)));
    spawner.spawn(defmt::unwrap!(serve(firmware)));
}

#[embassy_executor::task]
async fn serve(firmware: NodeFirmware) -> ! {
    firmware.run().await
}

/* === Private Functions === */

/* === Tests === */
