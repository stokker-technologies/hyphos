/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The 128x64 OLED FeatherWing (Adafruit 4650): its wiring and peripheral declaration, its SH1107 panel driver, and
// on the RP2040 the pads and bus device it runs on.

/* === Modules === */

/* === Re-Exports === */

#[cfg(target_arch = "arm")]
pub use rp2040::{OledPanel, OledResources};

/* === Imports === */

// Standard Library Imports
use core::convert::Infallible;

// Third Party Imports
use embassy_time::{Duration, Timer};
use embedded_graphics::{
    Pixel,
    geometry::{OriginDimensions, Size},
    mono_font::ascii::FONT_5X7,
    pixelcolor::BinaryColor,
    prelude::DrawTarget,
};
use embedded_hal::digital::InputPin;
use embedded_hal_async::i2c::I2c;

// Local Imports
use crate::display::{self, Controls, Metrics, Palette, Panel, SnapshotReceiver};
use crate::hardware::{HardwareError, Idle, Reservation};
use hyphos_core::peripheral::{Capabilities, Claim, Electrical, Level, Role};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// Adafruit product 4650, standard jumpers.
pub const METADATA: Metadata = Metadata::new("adafruit.oled_featherwing", "128x64 OLED FeatherWing");

/// Buttons A, B and C on D9, D6 and D5, pulled up; the SH1107 panel on `0x3C`.
pub const CLAIMS: &[Claim] = &[
    Claim::Pin {
        role: Role::D9,
        safe: Level::PullUp,
        needs: Capabilities::DIGITAL,
    },
    Claim::Pin {
        role: Role::D6,
        safe: Level::PullUp,
        needs: Capabilities::DIGITAL,
    },
    Claim::Pin {
        role: Role::D5,
        safe: Level::PullUp,
        needs: Capabilities::DIGITAL,
    },
    Claim::I2c { address: 0x3C },
];

pub const ELECTRICAL: Electrical = Electrical::LOGIC_3V3.drawing(20);

pub const ADDRESS: u8 = 0x3C;
pub const MAXIMUM_I2C_FREQUENCY_HZ: u32 = 400_000;
const WIDTH: usize = 128;
const HEIGHT: usize = 64;
const PHYSICAL_WIDTH: usize = 64;
const PAGES: usize = 16;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The wing as a peripheral.
pub struct OledFeatherWing;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Oled {
    pub button_a: u8,

    pub button_b: u8,

    pub button_c: u8,
}

pub struct Frame {
    buffer: [u8; PHYSICAL_WIDTH * PAGES],
}

pub struct Sh1107<I2C, A, C> {
    i2c: I2C,
    button_a: A,
    button_c: C,
    frame: Frame,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Oled {
    #[must_use]
    pub const fn standard() -> Self {
        Self { button_a: 9, button_b: 6, button_c: 5 }
    }
}

impl Oled {
    pub(crate) fn reserve(self, reservation: &mut Reservation) -> Result<(), HardwareError> {
        for pin in [self.button_a, self.button_b, self.button_c] {
            reservation.pin(pin, Idle::PullUp)?;
        }
        reservation.i2c_address(0x3c)
    }
}

impl Frame {
    const fn new() -> Self {
        Self { buffer: [0; PHYSICAL_WIDTH * PAGES] }
    }
}

impl OriginDimensions for Frame {
    fn size(&self) -> Size {
        Size::new(128, 64)
    }
}

impl DrawTarget for Frame {
    type Color = BinaryColor;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            if point.x < 0 || point.x >= 128 || point.y < 0 || point.y >= 64 {
                continue;
            }
            let logical_x = usize::try_from(point.x).unwrap_or_default();
            let logical_y = usize::try_from(point.y).unwrap_or_default();
            let physical_x = 63 - logical_y;
            let physical_y = logical_x;
            let offset = (physical_y / 8) * PHYSICAL_WIDTH + physical_x;
            let bit = 1 << (physical_y % 8);
            match color {
                BinaryColor::On => self.buffer[offset] |= bit,
                BinaryColor::Off => self.buffer[offset] &= !bit,
            }
        }
        Ok(())
    }

    fn clear(&mut self, color: Self::Color) -> Result<(), Self::Error> {
        self.buffer.fill(if color == BinaryColor::On { 0xFF } else { 0x00 });
        Ok(())
    }
}

impl<I2C, A, C> Sh1107<I2C, A, C>
where
    I2C: I2c,
    A: InputPin,
    C: InputPin,
{
    pub const fn new(i2c: I2C, button_a: A, button_c: C) -> Self {
        Self {
            i2c,
            button_a,
            button_c,
            frame: Frame::new(),
        }
    }

    pub async fn run(mut self, snapshots: SnapshotReceiver) -> ! {
        if initialize(&mut self.i2c).await.is_err() {
            defmt::error!("OLED initialization failed; display engine parked");
            core::future::pending::<()>().await;
        }
        display::run(self, snapshots).await
    }
}

impl<I2C, A, C> Panel for Sh1107<I2C, A, C>
where
    I2C: I2c,
    A: InputPin,
    C: InputPin,
{
    type Color = BinaryColor;
    type Band = Frame;
    type Error = I2C::Error;

    fn metrics(&self) -> Metrics<BinaryColor> {
        Metrics {
            width: WIDTH,
            height: HEIGHT,
            band_height: HEIGHT,
            title_font: &FONT_5X7,
            body_font: &FONT_5X7,
            palette: Palette {
                background: BinaryColor::Off,
                foreground: BinaryColor::On,
                muted: BinaryColor::On,
                accent: BinaryColor::On,
            },
            margin: 1,
            header_height: 8,
            rows_start: 8,
            row_pitch: 8,
            footer_height: 8,
            separators: false,
            refresh_interval: Duration::from_millis(0),
        }
    }

    fn begin_band(&mut self, _y: usize) -> &mut Frame {
        let _ = self.frame.clear(BinaryColor::Off);
        &mut self.frame
    }

    async fn present_band(&mut self, _y: usize) -> Result<(), Self::Error> {
        upload(&mut self.i2c, &self.frame).await
    }

    fn sample(&mut self) -> impl core::future::Future<Output = Controls> {
        core::future::poll_fn(|_| {
            core::task::Poll::Ready(Controls {
                previous: self.button_a.is_low().unwrap_or(false),
                next: self.button_c.is_low().unwrap_or(false),
            })
        })
    }
}

/* === Public Functions === */

pub async fn detect<I: I2c>(i2c: &mut I) -> bool {
    i2c.write(ADDRESS, &[0x00, 0xAE]).await.is_ok()
}

/* === Private Functions === */

async fn initialize<I: I2c>(i2c: &mut I) -> Result<(), I::Error> {
    i2c.write(
        ADDRESS,
        &[
            0x00, 0xAE, 0xD5, 0x51, 0x20, 0x81, 0x4F, 0xAD, 0x8A, 0xA0, 0xC0, 0xDC, 0x00, 0xD3, 0x60, 0xD9, 0x22, 0xDB, 0x35, 0xA8, 0x3F,
            0xA4, 0xA6,
        ],
    )
    .await?;
    Timer::after_millis(100).await;
    i2c.write(ADDRESS, &[0x00, 0xAF]).await
}

async fn upload<I: I2c>(i2c: &mut I, frame: &Frame) -> Result<(), I::Error> {
    for page in 0..PAGES {
        i2c.write(ADDRESS, &[0x00, 0xB0 + u8::try_from(page).unwrap_or_default(), 0x10, 0x00]).await?;
        let mut data = [0; PHYSICAL_WIDTH + 1];
        data[0] = 0x40;
        let start = page * PHYSICAL_WIDTH;
        data[1..].copy_from_slice(&frame.buffer[start..start + PHYSICAL_WIDTH]);
        i2c.write(ADDRESS, &data).await?;
    }
    Ok(())
}

#[cfg(target_arch = "arm")]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports

    // Third Party Imports
    use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;

    // Local Imports
    use super::{CLAIMS, ELECTRICAL, METADATA, Oled, OledFeatherWing, Sh1107};
    use crate::{
        I2cBus,
        bus::PolledI2cDevice,
        display::{DisplayInput, i2c_config},
        feather::Header,
    };
    use hyphos_core::{
        boot::Outcome,
        peripheral::{Claim, Electrical, Peripheral},
    };
    use hyphos_protocol::contract::Metadata;

    /* === Constants === */

    /* === Macros === */

    /* === Type Aliases === */

    type I2cDevice = PolledI2cDevice<'static, CriticalSectionRawMutex>;
    pub type OledPanel = Sh1107<I2cDevice, DisplayInput, DisplayInput>;

    /* === Structs === */

    pub struct OledResources {
        a: DisplayInput,
        c: DisplayInput,
        i2c: &'static I2cBus,
    }

    /* === Enums === */

    /* === Traits === */

    /* === Implementations === */

    impl OledResources {
        pub(crate) fn new(header: &mut Header, wiring: Oled, i2c: &'static I2cBus) -> Self {
            Self {
                a: DisplayInput(header.take(wiring.button_a)),
                c: DisplayInput(header.take(wiring.button_c)),
                i2c,
            }
        }
        pub async fn detect(&mut self) -> bool {
            embassy_time::Timer::after_millis(50).await;
            super::detect(&mut self.i2c.polled_device(i2c_config())).await
        }
        #[must_use]
        pub fn into_panel(self) -> OledPanel {
            Sh1107::new(self.i2c.polled_device(i2c_config()), self.a, self.c)
        }
    }

    impl Peripheral for OledFeatherWing {
        const METADATA: Metadata = METADATA;
        const CLAIMS: &'static [Claim] = CLAIMS;
        const ELECTRICAL: Electrical = ELECTRICAL;

        type Resources = OledResources;
        type Ready = OledResources;
        type Fault = ();

        async fn initialize(mut resources: OledResources) -> Outcome<OledResources, ()> {
            if resources.detect().await { Outcome::Ready(resources) } else { Outcome::Absent }
        }
    }

    /* === Public Functions === */

    /* === Private Functions === */

    /* === Tests === */
}

/* === Tests === */
