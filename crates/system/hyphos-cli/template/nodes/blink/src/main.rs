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
use hyphos_board_feather_rp2040::{self as board, FeatherRp2040Rfm95, Hardware, RedLed, radio::LoraRadio};
use hyphos_core::{
    boot::Boot,
    firmware::Firmware,
    link::{LinkManager, usb::UsbLink},
    node::{self, Node as _},
    peripheral::{self, Optional},
};
use {{crate}}_node_blink::Blink;

/* === Constants === */

static NODE: StaticCell<node::Runtime<Blink<RedLed>, board::Storage, board::Platform>> = StaticCell::new();
static LINKS: StaticCell<Links> = StaticCell::new();

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<board::UsbReader, board::UsbWriter, board::RadioLink>;

/// Every peripheral this image may use, checked against the board's pins at compile time.
type Peripherals = (Optional<LoraRadio>,);

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    peripheral::verified::<FeatherRp2040Rfm95, Peripherals>();
    let hardware = defmt::unwrap!(Hardware::new().red_led().validate());
    let mut board = board::Board::start(spawner, Blink::<RedLed>::METADATA.identifier, hardware).await;
    let mut boot = Boot::new();
    let radio = defmt::unwrap!(boot.initialize::<Optional<LoraRadio>>(board.radio.take()).await);
    let boot = boot.seal();
    defmt::assert!(boot.declares::<Peripherals>());
    let node = Blink::new(board.take_red_led());
    let runtime =
        NODE.init(node::Runtime::compose(board.identity, node::storage::FlashStorage::new(board.flash), board.platform, boot, node));
    defmt::info!("blink ready id={}", board.identity.node.0);
    let (usb_reader, usb_writer) = board.usb;
    let firmware = Firmware::new(runtime, LINKS.init(LinkManager::new(UsbLink::new(usb_reader, usb_writer), radio)));
    firmware.run().await
}

/* === Private Functions === */

/* === Tests === */
