/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Feather RP2040 USB: the CDC device, its raw packet halves, and bootloader entry (1200 baud touch, double reset).

#![expect(unsafe_code, reason = "the double-reset marker must live in RAM that boot does not initialize")]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::{mem::MaybeUninit, ptr::addr_of_mut};

// Third Party Imports
use embassy_rp::{peripherals::USB, usb::Driver};
use embassy_time::Timer;
use embassy_usb::{
    Builder, Config, Handler, UsbDevice,
    class::cdc_acm::{CdcAcmClass, Receiver, Sender, State},
    control::{OutResponse, Recipient, Request, RequestType},
    driver::EndpointError,
};
use static_cell::StaticCell;

// Local Imports
use crate::feather::Requests;
use hyphos_core::{
    identity,
    link::usb::{FrameRead, FrameWrite},
};
use hyphos_protocol::{
    node::{Bootloader, NodeId},
    usb::{CONTROL_BUFFER, MANUFACTURER, MAX_PRODUCT, PRODUCT_ID, VENDOR_ID, product, requests_bootloader},
};

/* === Constants === */

const PACKET_SIZE: usize = 64;
const CDC_PACKET_SIZE: u16 = 64;
const CONTROL_PACKET_SIZE: u8 = 64;
static PRODUCT: StaticCell<heapless::String<MAX_PRODUCT>> = StaticCell::new();
static SERIAL: StaticCell<[u8; 6]> = StaticCell::new();
static CONFIG_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
static BOS_DESCRIPTOR: StaticCell<[u8; 256]> = StaticCell::new();
static CONTROL: StaticCell<[u8; CONTROL_BUFFER]> = StaticCell::new();
static CDC_STATE: StaticCell<State<'static>> = StaticCell::new();
static BOOTLOADER_TOUCH: StaticCell<BootloaderTouch> = StaticCell::new();

const SET_LINE_CODING: u8 = 0x20;

// A Second Reset Within This Window Of Boot Enters The USB Bootloader.
const DOUBLE_RESET_WINDOW_MS: u64 = 500;

// "HELI" And Its Complement; Random Power-On RAM Matching Both Words Is Negligible.
const ARMED: [u32; 2] = [0x4845_4C49, !0x4845_4C49];
const DISARMED: [u32; 2] = [0; 2];

// Uninitialized RAM Survives A RUN-Pin Reset, So The Marker Carries Across The First Tap.
#[unsafe(link_section = ".uninit.hyphos_double_reset")]
static mut DOUBLE_RESET: MaybeUninit<[u32; 2]> = MaybeUninit::uninit();

/* === Macros === */

/* === Type Aliases === */

type UsbDriver = Driver<'static, USB>;

/* === Structs === */

pub struct UsbReader {
    receiver: Receiver<'static, UsbDriver>,
}

pub struct UsbWriter {
    sender: Sender<'static, UsbDriver>,
}

/// Observes CDC line coding ahead of the CDC class and requests the bootloader on the 1200 baud touch.
pub(crate) struct BootloaderTouch {
    requests: &'static Requests,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl FrameRead for UsbReader {
    type Error = EndpointError;

    async fn wait_connected(&mut self) {
        self.receiver.wait_connection().await;
    }

    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Self::Error> {
        self.receiver.read_packet(buffer).await
    }
}

impl FrameWrite for UsbWriter {
    type Error = EndpointError;

    async fn wait_connected(&mut self) {
        self.sender.wait_connection().await;
    }

    async fn write(&mut self, frame: &[u8]) -> Result<(), Self::Error> {
        for packet in frame.chunks(PACKET_SIZE) {
            self.sender.write_packet(packet).await?;
        }
        Ok(())
    }
}

impl BootloaderTouch {
    pub(crate) const fn new(requests: &'static Requests) -> Self {
        Self { requests }
    }
}

impl Handler for BootloaderTouch {
    fn control_out(&mut self, request: Request, data: &[u8]) -> Option<OutResponse> {
        if request.request_type == RequestType::Class
            && request.recipient == Recipient::Interface
            && request.request == SET_LINE_CODING
            && requests_bootloader(data)
        {
            // The Restart Resident Waits Long Enough For The CDC Class To Acknowledge This Transfer.
            self.requests.schedule(Some(Bootloader::Usb));
        }
        // Never Claim The Request: The CDC Class Still Records The Line Coding.
        None
    }
}

/* === Public Functions === */

pub(crate) fn build(
    driver: UsbDriver, node_id: NodeId, product_name: &str, restart: &'static Requests,
) -> (UsbDevice<'static, UsbDriver>, (UsbReader, UsbWriter)) {
    let mut config = Config::new(VENDOR_ID, PRODUCT_ID);
    config.manufacturer = Some(MANUFACTURER);
    config.product = Some(PRODUCT.init(product(product_name)).as_str());
    let serial = core::str::from_utf8(SERIAL.init(identity::decimal_digits(node_id))).expect("device ID contains only ASCII digits");
    config.serial_number = Some(serial);
    config.max_power = 100;
    config.max_packet_size_0 = CONTROL_PACKET_SIZE;

    let mut builder = Builder::new(
        driver,
        config,
        CONFIG_DESCRIPTOR.init([0; 256]),
        BOS_DESCRIPTOR.init([0; 256]),
        &mut [],
        CONTROL.init([0; CONTROL_BUFFER]),
    );
    // Registered Before The CDC Class So It Sees Every Line Coding Change First.
    builder.handler(BOOTLOADER_TOUCH.init(BootloaderTouch::new(restart)));
    let class = CdcAcmClass::new(&mut builder, CDC_STATE.init(State::new()), CDC_PACKET_SIZE);
    let device = builder.build();
    let (sender, receiver) = class.split();
    (device, (UsbReader { receiver }, UsbWriter { sender }))
}

#[embassy_executor::task]
pub(crate) async fn device_task(mut device: UsbDevice<'static, UsbDriver>) -> ! {
    device.run().await
}

/// Enters the USB bootloader when the previous boot was reset again inside the window, then arms the marker.
pub(crate) fn check_double_reset() {
    let marker = marker();
    // SAFETY: Runs Once Before Any Task Starts; Volatile Access Keeps The Uninitialized Read Explicit.
    let armed = unsafe { marker.read_volatile() } == ARMED;
    // SAFETY: Same Single-Threaded Boot Context As Above.
    unsafe { marker.write_volatile(if armed { DISARMED } else { ARMED }) };
    if armed {
        embassy_rp::rom_data::reset_to_usb_boot(0, 0);
    }
}

#[embassy_executor::task]
pub(crate) async fn disarm_double_reset() {
    Timer::after_millis(DOUBLE_RESET_WINDOW_MS).await;
    // SAFETY: Only This Task Writes The Marker After Boot, And A Word Write Is Atomic On Cortex-M0+.
    unsafe { marker().write_volatile(DISARMED) };
}

/* === Private Functions === */

fn marker() -> *mut [u32; 2] {
    addr_of_mut!(DOUBLE_RESET).cast()
}

/* === Tests === */
