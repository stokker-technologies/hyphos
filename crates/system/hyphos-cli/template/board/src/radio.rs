/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The onboard RFM95 LoRa radio: its peripheral declaration, the reset and interrupt lines behind the published driver
// interface, and on the RP2040 its SPI device and link.

/* === Modules === */

/* === Re-Exports === */

#[cfg(target_arch = "arm")]
pub use rp2040::{Radio, RadioDelay, RadioKind, RadioLink, RadioUnavailable};

#[cfg(target_arch = "arm")]
pub(crate) use rp2040::{RFM_SPI_FREQUENCY_HZ, build};

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_futures::select::{Either, select};
use embedded_hal::digital::OutputPin;
use embedded_hal_async::{delay::DelayNs, digital::Wait};
use lora_phy::{mod_params::RadioError, mod_traits::InterfaceVariant};

// Local Imports
use hyphos_core::peripheral::{Claim, Electrical};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// The onboard RFM95 radio; it shares the header SPI bus behind its own internal chip select.
pub const METADATA: Metadata = Metadata::new("adafruit.rfm95", "RFM95 LoRa radio");

pub const CLAIMS: &[Claim] = &[Claim::Spi];

pub const ELECTRICAL: Electrical = Electrical::LOGIC_3V3.drawing(120);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The onboard radio as a peripheral.
pub struct LoraRadio;

pub struct Interface<RESET, IRQ> {
    reset: RESET,
    dio0: IRQ,
    dio1: IRQ,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<RESET, IRQ> Interface<RESET, IRQ> {
    pub const fn new(reset: RESET, dio0: IRQ, dio1: IRQ) -> Self {
        Self { reset, dio0, dio1 }
    }
}

impl<RESET: OutputPin, IRQ: Wait> InterfaceVariant for Interface<RESET, IRQ> {
    async fn reset(&mut self, delay: &mut impl DelayNs) -> Result<(), RadioError> {
        delay.delay_ms(10).await;
        self.reset.set_low().map_err(|_| RadioError::Reset)?;
        delay.delay_ms(10).await;
        self.reset.set_high().map_err(|_| RadioError::Reset)?;
        delay.delay_ms(10).await;
        Ok(())
    }

    fn wait_on_busy(&mut self) -> impl core::future::Future<Output = Result<(), RadioError>> {
        core::future::ready(Ok(()))
    }

    async fn await_irq(&mut self) -> Result<(), RadioError> {
        let event = select(self.dio0.wait_for_high(), self.dio1.wait_for_high()).await;
        let result = match event {
            Either::First(result) | Either::Second(result) => result,
        };
        result.map_err(|_| RadioError::Irq)
    }

    fn enable_rf_switch_rx(&mut self) -> impl core::future::Future<Output = Result<(), RadioError>> {
        core::future::ready(Ok(()))
    }

    fn enable_rf_switch_tx(&mut self) -> impl core::future::Future<Output = Result<(), RadioError>> {
        core::future::ready(Ok(()))
    }

    fn disable_rf_switch(&mut self) -> impl core::future::Future<Output = Result<(), RadioError>> {
        core::future::ready(Ok(()))
    }
}

/* === Public Functions === */

/* === Private Functions === */

#[cfg(target_arch = "arm")]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports

    // Third Party Imports
    use embassy_rp::{
        gpio::{Input, Output},
        peripherals::SPI1,
        spi::{Async as SpiAsync, Config as SpiConfig, Spi},
    };
    use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
    use embassy_time::Delay;
    use lora_phy::{
        LoRa,
        sx127x::{self, Sx127x, Sx1276},
    };

    // Local Imports
    use super::{CLAIMS, ELECTRICAL, Interface, LoraRadio, METADATA};
    use crate::{
        SpiBus,
        bus::{HybridAsyncSpi, SpiDeviceWithConfig},
    };
    use hyphos_core::{
        boot::Outcome,
        link::LoraLink,
        peripheral::{Claim, Electrical, Peripheral},
    };
    use hyphos_protocol::contract::Metadata;

    /* === Constants === */

    pub(crate) const RFM_SPI_FREQUENCY_HZ: u32 = 8_000_000;

    /* === Macros === */

    /* === Type Aliases === */

    pub type RadioLink = LoraLink<RadioKind, Delay>;
    pub type RadioDelay = Delay;
    pub type RadioKind = Sx127x<RadioSpi, Interface<Output<'static>, Input<'static>>, Sx1276>;
    type RadioSpi = SpiDeviceWithConfig<'static, CriticalSectionRawMutex, HybridAsyncSpi<Spi<'static, SPI1, SpiAsync>>, Output<'static>>;

    /* === Structs === */

    pub struct Radio {
        inner: RadioKind,
    }

    /* === Enums === */

    #[derive(Debug, thiserror::Error)]
    pub enum RadioUnavailable {
        #[error("radio initialization failed: {0:?}")]
        Driver(lora_phy::mod_params::RadioError),

        #[error("radio link configuration failed: {0:?}")]
        Link(lora_phy::mod_params::RadioError),
    }

    /* === Traits === */

    /* === Implementations === */

    impl Radio {
        pub(crate) async fn link(self) -> crate::Result<RadioLink> {
            let lora = LoRa::new(self.inner, false, Delay).await.map_err(RadioUnavailable::Driver)?;
            LoraLink::new(lora).map_err(|error| RadioUnavailable::Link(error).into())
        }
    }

    impl Peripheral for LoraRadio {
        const METADATA: Metadata = METADATA;
        const CLAIMS: &'static [Claim] = CLAIMS;
        const ELECTRICAL: Electrical = ELECTRICAL;

        type Resources = Radio;
        type Ready = RadioLink;
        type Fault = crate::Error;

        async fn initialize(radio: Radio) -> Outcome<RadioLink, crate::Error> {
            match radio.link().await {
                Ok(link) => Outcome::Ready(link),
                Err(error) => Outcome::Faulted(error),
            }
        }
    }

    /* === Public Functions === */

    pub(crate) fn build(
        spi: &'static SpiBus, config: SpiConfig, chip_select: Output<'static>, reset: Output<'static>, dio0: Input<'static>,
        dio1: Input<'static>,
    ) -> Radio {
        let interface = Interface::new(reset, dio0, dio1);
        Radio {
            inner: Sx127x::new(
                spi.configured_device(chip_select, config),
                interface,
                sx127x::Config {
                    chip: Sx1276,
                    tcxo_used: false,
                    tx_boost: true,
                    rx_boost: false,
                },
            ),
        }
    }

    /* === Private Functions === */

    /* === Tests === */
}

/* === Tests === */
