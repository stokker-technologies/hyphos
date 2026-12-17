/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The 2.4" TFT FeatherWing V2 (Adafruit 3315): its wiring and peripheral declaration, its ILI9341 panel and TSC2007
// touch driver, and on the RP2040 the pads and bus devices it runs on.

/* === Modules === */

/* === Re-Exports === */

#[cfg(target_arch = "arm")]
pub use rp2040::{TftPanel, TftResources};

/* === Imports === */

// Standard Library Imports
use core::convert::Infallible;

// Third Party Imports
use embassy_futures::yield_now;
use embassy_time::{Delay, Duration, Timer};
use embedded_graphics::{
    Pixel,
    geometry::{OriginDimensions, Size},
    pixelcolor::{Rgb565, raw::RawU16},
    prelude::{DrawTarget, RawData},
};
use embedded_hal::digital::{ErrorType, OutputPin};
use embedded_hal_async::{i2c::I2c, spi::SpiDevice};
use sky_ili9341::{AsyncBuilder, AsyncDisplay, AsyncSpiInterface, ColorOrder, Orientation};

// Local Imports
use crate::display::{self, Controls, Layout, Metrics, Panel, Screen, Theme};
use crate::hardware::{HardwareError, Idle, Reservation};
use hyphos_core::peripheral::{Capabilities, Claim, Electrical, Level, Role};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// Adafruit product 3315, standard jumpers.
pub const METADATA: Metadata = Metadata::new("adafruit.tft_featherwing_v2", "2.4\" TFT FeatherWing V2");

/// TFT select (D9) and SD select (D5) stay deasserted by pull-ups; the touch IRQ (D6) is pulled up; data/command (D10)
/// floats until the panel drives it. The TSC2007 touch controller answers on `0x48`.
pub const CLAIMS: &[Claim] = &[
    Claim::Spi,
    Claim::Pin {
        role: Role::D9,
        safe: Level::PullUp,
        needs: Capabilities::DIGITAL,
    },
    Claim::Pin {
        role: Role::D10,
        safe: Level::HighImpedance,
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
    Claim::I2c { address: 0x48 },
];

pub const ELECTRICAL: Electrical = Electrical::LOGIC_3V3.drawing(100);

pub const TOUCH_ADDRESS: u8 = 0x48;
pub const MAXIMUM_TOUCH_I2C_FREQUENCY_HZ: u32 = 400_000;
pub const MAXIMUM_SPI_FREQUENCY_HZ: u32 = 32_000_000;
const WIDTH: usize = 320;
const HEIGHT: usize = 240;
const BAND_HEIGHT: usize = 10;
/// One band of pixels in the panel's wire order (big-endian RGB565).
pub const BAND_BYTES: usize = WIDTH * BAND_HEIGHT * 2;
const TOUCH_PRESSURE_MIN: u16 = 100;
const TOUCH_HORIZONTAL_MIDPOINT: u16 = 2_000;
// The Stokker dark theme Dokime and Harmos share, in RGB565.
const THEME: Theme<Rgb565> = Theme {
    background: rgb(0x11, 0x11, 0x11),
    surface: rgb(0x1A, 0x1A, 0x1A),
    border: rgb(0x3B, 0x3A, 0x37),
    foreground: rgb(0xDD, 0xD9, 0xC8),
    muted: rgb(0xA0, 0x9D, 0x91),
    pending: rgb(0xD0, 0xAA, 0x63),
    positive: rgb(0xA7, 0xB1, 0x78),
    negative: rgb(0xDC, 0x77, 0x70),
};

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The wing as a peripheral.
pub struct TftFeatherWing;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TftV2 {
    pub cs: u8,

    pub dc: u8,

    pub touch_irq: u8,

    pub sd_cs: u8,
}

/// A band of the screen drawn straight into a borrowed buffer in the panel's wire order, so it is sent as drawn and
/// never copied. On the device the buffer is a static, kept out of the screen task's stack and future.
pub struct Band<'a> {
    y: i32,
    pixels: &'a mut [u8; BAND_BYTES],
}

pub struct Ili9341<SPI, DC, I2C> {
    spi: SPI,
    dc: DC,
    i2c: I2C,
    band: &'static mut [u8; BAND_BYTES],
}

struct Ili9341Panel<SPI, DC, I2C> {
    display: AsyncDisplay<AsyncSpiInterface<SPI, DC>>,
    touch: I2C,
    band: Band<'static>,
}

struct NoReset;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl TftV2 {
    #[must_use]
    pub const fn standard() -> Self {
        Self { cs: 9, dc: 10, touch_irq: 6, sd_cs: 5 }
    }
}

impl TftV2 {
    pub(crate) fn reserve(self, reservation: &mut Reservation) -> Result<(), HardwareError> {
        reservation.pin(self.cs, Idle::PullUp)?;
        reservation.pin(self.dc, Idle::HighImpedance)?;
        reservation.pin(self.touch_irq, Idle::PullUp)?;
        reservation.pin(self.sd_cs, Idle::PullUp)?;
        reservation.i2c_address(0x48)
    }
}

impl<'a> Band<'a> {
    fn new(pixels: &'a mut [u8; BAND_BYTES], y: usize) -> Self {
        let mut band = Self { y: 0, pixels };
        band.start(y);
        band
    }

    /// Moves the band to `y` and clears it to the background.
    fn start(&mut self, y: usize) {
        self.y = i32::try_from(y).unwrap_or_default();
        fill(self.pixels, wire(THEME.background));
    }
}

impl OriginDimensions for Band<'_> {
    fn size(&self) -> Size {
        Size::new(320, 240)
    }
}

impl DrawTarget for Band<'_> {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            if point.x < 0 || point.x >= 320 || point.y < self.y || point.y >= self.y + 10 {
                continue;
            }
            let row = usize::try_from(point.y - self.y).unwrap_or_default();
            let column = usize::try_from(point.x).unwrap_or_default();
            let offset = (row * WIDTH + column) * 2;
            self.pixels[offset..offset + 2].copy_from_slice(&wire(color));
        }
        Ok(())
    }

    fn clear(&mut self, color: Self::Color) -> Result<(), Self::Error> {
        fill(self.pixels, wire(color));
        Ok(())
    }
}

impl ErrorType for NoReset {
    type Error = Infallible;
}

impl OutputPin for NoReset {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl<SPI, DC, I2C> Ili9341<SPI, DC, I2C>
where
    SPI: SpiDevice<u8>,
    DC: OutputPin,
    I2C: I2c,
{
    /// `band` holds one band while it is drawn and sent; pass a static so it stays off the stack.
    pub const fn new(spi: SPI, dc: DC, i2c: I2C, band: &'static mut [u8; BAND_BYTES]) -> Self {
        Self { spi, dc, i2c, band }
    }

    pub async fn run(self, screen: &'static Screen) -> ! {
        let interface = AsyncSpiInterface::new(self.spi, self.dc);
        let mut reset = NoReset;
        let mut delay = Delay;
        let Ok(display) = AsyncBuilder::new(interface)
            .orientation(Orientation::Landscape)
            .color_order(ColorOrder::Bgr)
            .init(&mut reset, &mut delay)
            .await
        else {
            defmt::error!("TFT initialization failed; display engine parked");
            core::future::pending().await
        };
        let panel = Ili9341Panel {
            display,
            touch: self.i2c,
            band: Band::new(self.band, 0),
        };
        display::run(panel, screen).await
    }
}

impl<SPI, DC, I2C> Panel for Ili9341Panel<SPI, DC, I2C>
where
    SPI: SpiDevice<u8>,
    DC: OutputPin,
    I2C: I2c,
{
    type Color = Rgb565;
    type Band = Band<'static>;
    type Error = sky_ili9341::Error<SPI::Error>;

    fn metrics(&self) -> Metrics<Rgb565> {
        metrics()
    }

    fn begin_band(&mut self, y: usize) -> &mut Band<'static> {
        self.band.start(y);
        &mut self.band
    }

    async fn present_band(&mut self, y: usize) -> Result<(), Self::Error> {
        let start_y = u16::try_from(y).unwrap_or_default();
        let end_y = u16::try_from(y + BAND_HEIGHT - 1).unwrap_or_default();
        self.display.set_address_window(0, start_y, u16::try_from(WIDTH - 1).unwrap_or_default(), end_y).await?;
        self.display.write_pixels_raw(self.band.pixels).await?;
        // Give latency-critical radio work an opportunity to acquire the
        // shared SPI bus between bounded display bands.
        yield_now().await;
        Ok(())
    }

    async fn sample(&mut self) -> Controls {
        // In the TFT's landscape orientation, the panel's raw Y axis runs
        // from the left arrow to the right arrow. Treat the full left and
        // right halves as generous touch targets for the visible controls.
        match read_touch(&mut self.touch).await {
            Some(horizontal) if horizontal < TOUCH_HORIZONTAL_MIDPOINT => Controls { previous: true, next: false },
            Some(_) => Controls { previous: false, next: true },
            None => Controls::default(),
        }
    }
}

/* === Public Functions === */

pub async fn detect<I: I2c>(i2c: &mut I) -> bool {
    tsc_command(i2c, 0, 0).await.is_some()
}

/* === Private Functions === */

fn metrics() -> Metrics<Rgb565> {
    Metrics {
        width: WIDTH,
        height: HEIGHT,
        band_height: BAND_HEIGHT,
        layout: Layout::Detailed,
        theme: THEME,
        refresh_interval: Duration::from_secs(1),
    }
}

const fn rgb(red: u8, green: u8, blue: u8) -> Rgb565 {
    Rgb565::new(red >> 3, green >> 2, blue >> 3)
}

fn wire(color: Rgb565) -> [u8; 2] {
    RawU16::from(color).into_inner().to_be_bytes()
}

fn fill(pixels: &mut [u8; BAND_BYTES], color: [u8; 2]) {
    for pixel in pixels.as_chunks_mut::<2>().0 {
        *pixel = color;
    }
}

async fn read_touch<I: I2c>(i2c: &mut I) -> Option<u16> {
    let x = tsc_command(i2c, 12, 1).await?;
    let y = tsc_command(i2c, 13, 1).await?;
    let pressure = tsc_command(i2c, 14, 1).await?;
    let _ = tsc_command(i2c, 0, 0).await;

    if pressure <= TOUCH_PRESSURE_MIN || x == 4_095 || y == 4_095 {
        return None;
    }
    Some(y)
}

async fn tsc_command<I: I2c>(i2c: &mut I, function: u8, power: u8) -> Option<u16> {
    let command = (function << 4) | (power << 2);
    i2c.write(TOUCH_ADDRESS, &[command]).await.ok()?;
    Timer::after_micros(500).await;
    let mut reply = [0; 2];
    i2c.read(TOUCH_ADDRESS, &mut reply).await.ok()?;
    Some((u16::from(reply[0]) << 4) | (u16::from(reply[1]) >> 4))
}

#[cfg(target_arch = "arm")]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports
    use core::mem::ManuallyDrop;

    // Third Party Imports
    use embassy_rp::{gpio::Flex, peripherals::SPI1, spi};
    use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
    use static_cell::ConstStaticCell;

    // Local Imports
    use super::{BAND_BYTES, CLAIMS, ELECTRICAL, Ili9341, MAXIMUM_SPI_FREQUENCY_HZ, METADATA, TftFeatherWing, TftV2};
    use crate::{
        I2cBus, SpiBus,
        bus::{HybridAsyncSpi, PolledI2cDevice, SpiDeviceWithConfig},
        display::{DisplayOutput, i2c_config},
        feather::Header,
    };
    use hyphos_core::{
        boot::Outcome,
        peripheral::{Claim, Electrical, Peripheral},
    };
    use hyphos_protocol::contract::Metadata;

    /* === Constants === */

    // Reserved at link time, so the band never passes through the stack.
    static BAND: ConstStaticCell<[u8; BAND_BYTES]> = ConstStaticCell::new([0; BAND_BYTES]);

    /* === Macros === */

    /* === Type Aliases === */

    type I2cDevice = PolledI2cDevice<'static, CriticalSectionRawMutex>;
    type SpiDevice =
        SpiDeviceWithConfig<'static, CriticalSectionRawMutex, HybridAsyncSpi<spi::Spi<'static, SPI1, spi::Async>>, DisplayOutput>;
    pub type TftPanel = Ili9341<SpiDevice, DisplayOutput, I2cDevice>;

    /* === Structs === */

    pub struct TftResources {
        cs: ManuallyDrop<Flex<'static>>,
        dc: ManuallyDrop<Flex<'static>>,
        i2c: &'static I2cBus,
        spi: &'static SpiBus,
    }

    /* === Enums === */

    /* === Traits === */

    /* === Implementations === */

    impl TftResources {
        pub(crate) fn new(header: &mut Header, wiring: TftV2, spi: &'static SpiBus, i2c: &'static I2cBus) -> Self {
            // SD CS and touch IRQ remain permanently idled in the header owner.
            Self {
                cs: header.take(wiring.cs),
                dc: header.take(wiring.dc),
                i2c,
                spi,
            }
        }
        pub async fn detect(&mut self) -> bool {
            embassy_time::Timer::after_millis(50).await;
            super::detect(&mut self.i2c.polled_device(i2c_config())).await
        }
        /// Builds the panel; an image has one TFT, so call it once.
        #[must_use]
        pub fn into_panel(mut self) -> TftPanel {
            self.cs.set_high();
            self.cs.set_as_output();
            self.dc.set_low();
            self.dc.set_as_output();
            let mut config = spi::Config::default();
            config.frequency = MAXIMUM_SPI_FREQUENCY_HZ;
            Ili9341::new(
                self.spi.configured_device(DisplayOutput(self.cs), config),
                DisplayOutput(self.dc),
                self.i2c.polled_device(i2c_config()),
                BAND.take(),
            )
        }
    }

    impl Peripheral for TftFeatherWing {
        const METADATA: Metadata = METADATA;
        const CLAIMS: &'static [Claim] = CLAIMS;
        const ELECTRICAL: Electrical = ELECTRICAL;

        type Resources = TftResources;
        type Ready = TftResources;
        type Fault = ();

        async fn initialize(mut resources: TftResources) -> Outcome<TftResources, ()> {
            // Dropping an absent wing's bundle keeps its pins at their safe levels.
            if resources.detect().await { Outcome::Ready(resources) } else { Outcome::Absent }
        }
    }

    /* === Public Functions === */

    /* === Private Functions === */

    /* === Tests === */
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;
    use embedded_graphics::prelude::RgbColor;

    #[test]
    fn band_encoding_order() {
        let mut pixels = [0_u8; BAND_BYTES];
        let mut band = Band::new(&mut pixels, 0);

        let _ = band.clear(Rgb565::RED);

        assert!(pixels.as_chunks::<2>().0.iter().all(|pixel| *pixel == [0xf8, 0x00]));
    }

    #[test]
    fn band_pixel_offset() {
        let mut pixels = [0_u8; BAND_BYTES];
        let mut band = Band::new(&mut pixels, 20);

        let _ = band.draw_iter([Pixel(embedded_graphics::prelude::Point::new(3, 21), Rgb565::RED)]);
        let _ = band.draw_iter([Pixel(embedded_graphics::prelude::Point::new(3, 30), Rgb565::RED)]);

        let offset = (WIDTH + 3) * 2;
        assert_eq!(&pixels[offset..offset + 2], &[0xf8, 0x00]);
        assert_eq!(pixels.as_chunks::<2>().0.iter().filter(|pixel| **pixel != wire(THEME.background)).count(), 1);
    }

    #[test]
    fn band_accepts_render() {
        let mut snapshot = crate::display::Snapshot::default();
        snapshot.local.identity = crate::display::Identity::new(273_282, "Gateway");
        let order = crate::display::PageOrder::new(&snapshot);
        let metrics = metrics();
        let rendered = crate::display::compose(&snapshot, &order, crate::display::Page::Local, 0, &metrics);
        let mut pixels = [0_u8; BAND_BYTES];
        let mut drawn = 0;
        for y in (0..HEIGHT).step_by(BAND_HEIGHT) {
            let mut band = Band::new(&mut pixels, y);
            crate::display::draw_page(&mut band, &metrics, &rendered);
            drawn += pixels.as_chunks::<2>().0.iter().filter(|pixel| **pixel != wire(THEME.background)).count();
        }
        assert!(drawn > 0);
    }
}
