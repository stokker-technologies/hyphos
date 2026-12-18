/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Shared I2C and SPI buses: one owner per bus, logical devices with their own configuration, and the RP2040 I2C1 baud fix.

/* === Modules === */

/* === Re-Exports === */

#[cfg(all(target_arch = "arm", target_os = "none"))]
pub use rp2040::PolledI2cDevice;

pub use embassy_embedded_hal::shared_bus::asynch::spi::SpiDeviceWithConfig;

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_embedded_hal::SetConfig;
use embassy_sync::{blocking_mutex::raw::RawMutex, mutex::Mutex};
use embedded_hal::digital::OutputPin;
use embedded_hal::spi::{ErrorType, SpiBus as BlockingSpiBus};
use embedded_hal_async::i2c::I2c;
use embedded_hal_async::spi::SpiBus as AsyncSpiBus;

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[cfg(target_arch = "arm")]
pub struct SharedI2c<M: RawMutex, BUS> {
    bus: Mutex<M, BUS>,
}

pub struct SharedSpi<M: RawMutex, BUS> {
    bus: Mutex<M, BUS>,
}

pub struct HybridAsyncSpi<T> {
    inner: T,
    dma_minimum_bytes: usize,
}

/* === Enums === */

/* === Traits === */

#[allow(async_fn_in_trait)]
pub trait I2cBatch: I2c {
    async fn write_batch(&mut self, address: u8, writes: &[&[u8]]) -> Result<(), Self::Error>;
}

/* === Implementations === */

#[cfg(target_arch = "arm")]
impl<M: RawMutex, BUS> SharedI2c<M, BUS> {
    pub const fn new(bus: BUS) -> Self {
        Self { bus: Mutex::new(bus) }
    }
}

impl<M: RawMutex, BUS> SharedSpi<M, BUS> {
    pub const fn new(bus: BUS) -> Self {
        Self { bus: Mutex::new(bus) }
    }
}

impl<M: RawMutex, BUS: SetConfig> SharedSpi<M, BUS> {
    pub fn configured_device<CS: OutputPin>(&self, chip_select: CS, config: BUS::Config) -> SpiDeviceWithConfig<'_, M, BUS, CS> {
        SpiDeviceWithConfig::new(&self.bus, chip_select, config)
    }
}

impl<T> HybridAsyncSpi<T> {
    pub const fn new(inner: T, dma_minimum_bytes: usize) -> Self {
        Self { inner, dma_minimum_bytes }
    }

    const fn use_dma(&self, bytes: usize) -> bool {
        bytes >= self.dma_minimum_bytes
    }
}

impl<T: ErrorType> ErrorType for HybridAsyncSpi<T> {
    type Error = T::Error;
}

impl<T> AsyncSpiBus<u8> for HybridAsyncSpi<T>
where
    T: BlockingSpiBus<u8> + AsyncSpiBus<u8>,
{
    async fn read(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        if self.use_dma(words.len()) {
            AsyncSpiBus::read(&mut self.inner, words).await
        } else {
            BlockingSpiBus::read(&mut self.inner, words)
        }
    }

    async fn write(&mut self, words: &[u8]) -> Result<(), Self::Error> {
        if self.use_dma(words.len()) {
            AsyncSpiBus::write(&mut self.inner, words).await
        } else {
            BlockingSpiBus::write(&mut self.inner, words)
        }
    }

    async fn transfer(&mut self, read: &mut [u8], write: &[u8]) -> Result<(), Self::Error> {
        if self.use_dma(read.len().max(write.len())) {
            AsyncSpiBus::transfer(&mut self.inner, read, write).await
        } else {
            BlockingSpiBus::transfer(&mut self.inner, read, write)
        }
    }

    async fn transfer_in_place(&mut self, words: &mut [u8]) -> Result<(), Self::Error> {
        if self.use_dma(words.len()) {
            AsyncSpiBus::transfer_in_place(&mut self.inner, words).await
        } else {
            BlockingSpiBus::transfer_in_place(&mut self.inner, words)
        }
    }

    fn flush(&mut self) -> impl core::future::Future<Output = Result<(), Self::Error>> {
        core::future::poll_fn(|_| core::task::Poll::Ready(BlockingSpiBus::flush(&mut self.inner)))
    }
}

impl<T: SetConfig> SetConfig for HybridAsyncSpi<T> {
    type Config = T::Config;
    type ConfigError = T::ConfigError;

    fn set_config(&mut self, config: &Self::Config) -> Result<(), Self::ConfigError> {
        self.inner.set_config(config)
    }
}

/* === Public Functions === */

/* === Private Functions === */

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports
    use core::sync::atomic::{AtomicU32, Ordering};

    // Third Party Imports
    use embassy_embedded_hal::SetConfig;
    use embassy_embedded_hal::shared_bus::I2cDeviceError;
    use embassy_rp::i2c::{Async, Config, ConfigError, Error, I2c};
    use embassy_rp::pac;
    use embassy_rp::peripherals::I2C1;
    use embassy_sync::blocking_mutex::raw::RawMutex;
    use embassy_sync::mutex::Mutex;
    use embedded_hal::i2c::I2c as BlockingI2c;
    use embedded_hal_async::i2c::{self as async_i2c, I2c as AsyncI2c};

    // Local Imports
    use super::{I2cBatch, SharedI2c};

    /* === Constants === */

    /// The frequency I2C1 runs at; zero until the first device configures it.
    static APPLIED_FREQUENCY_HZ: AtomicU32 = AtomicU32::new(0);

    /* === Macros === */

    /* === Type Aliases === */

    /* === Structs === */

    pub struct PolledI2cDevice<'a, M: RawMutex> {
        bus: &'a Mutex<M, I2c<'static, I2C1, Async>>,
        config: Config,
    }

    /* === Enums === */

    /* === Traits === */

    /* === Implementations === */

    impl<M: RawMutex> SharedI2c<M, I2c<'static, I2C1, Async>> {
        pub fn polled_device(&self, config: Config) -> PolledI2cDevice<'_, M> {
            PolledI2cDevice { bus: &self.bus, config }
        }
    }

    impl<M: RawMutex> Clone for PolledI2cDevice<'_, M> {
        fn clone(&self) -> Self {
            Self { bus: self.bus, config: self.config }
        }
    }

    impl<M: RawMutex> async_i2c::ErrorType for PolledI2cDevice<'_, M> {
        type Error = I2cDeviceError<Error>;
    }

    impl<M: RawMutex> AsyncI2c for PolledI2cDevice<'_, M> {
        async fn read(&mut self, address: u8, buffer: &mut [u8]) -> Result<(), Self::Error> {
            let mut bus = self.bus.lock().await;
            apply(&mut bus, &self.config).map_err(|_| I2cDeviceError::Config)?;
            AsyncI2c::read(&mut *bus, address, buffer).await.map_err(I2cDeviceError::I2c)
        }

        async fn write(&mut self, address: u8, bytes: &[u8]) -> Result<(), Self::Error> {
            let mut bus = self.bus.lock().await;
            apply(&mut bus, &self.config).map_err(|_| I2cDeviceError::Config)?;
            AsyncI2c::write(&mut *bus, address, bytes).await.map_err(I2cDeviceError::I2c)
        }

        async fn write_read(&mut self, address: u8, write: &[u8], read: &mut [u8]) -> Result<(), Self::Error> {
            let mut bus = self.bus.lock().await;
            apply(&mut bus, &self.config).map_err(|_| I2cDeviceError::Config)?;
            AsyncI2c::write_read(&mut *bus, address, write, read).await.map_err(I2cDeviceError::I2c)
        }

        async fn transaction(&mut self, address: u8, operations: &mut [async_i2c::Operation<'_>]) -> Result<(), Self::Error> {
            let mut bus = self.bus.lock().await;
            apply(&mut bus, &self.config).map_err(|_| I2cDeviceError::Config)?;
            AsyncI2c::transaction(&mut *bus, address, operations).await.map_err(I2cDeviceError::I2c)
        }
    }

    impl<M: RawMutex> I2cBatch for PolledI2cDevice<'_, M> {
        async fn write_batch(&mut self, address: u8, writes: &[&[u8]]) -> Result<(), Self::Error> {
            let mut bus = self.bus.lock().await;
            apply(&mut bus, &self.config).map_err(|_| I2cDeviceError::Config)?;
            for write in writes {
                BlockingI2c::write(&mut *bus, address, write).map_err(I2cDeviceError::I2c)?;
            }
            Ok(())
        }
    }

    /* === Public Functions === */

    /* === Private Functions === */

    fn apply(bus: &mut I2c<'static, I2C1, Async>, config: &Config) -> Result<(), ConfigError> {
        if APPLIED_FREQUENCY_HZ.load(Ordering::Acquire) == config.frequency {
            return Ok(());
        }
        let i2c1 = pac::I2C1;
        i2c1.ic_enable().write(|w| w.set_enable(false));
        // Unbounded, matching every other blocking wait in this driver stack
        // (`write_blocking_internal`'s `tx_empty`/`stop_det` polls): a disable
        // that never completes reflects a stuck bus those waits couldn't have
        // recovered from either.
        while i2c1.ic_enable_status().read().ic_en() {}
        bus.set_config(config).inspect_err(|_| {
            // embassy-rp 0.10.0's `set_config_inner` can return `Err`
            // (`ClockTooFast`/`ClockTooSlow`) after its own disable and
            // before its own re-enable (`embassy-rp-0.10.0/src/i2c.rs:
            // 431-462`) -- a third upstream gap of the same shape as the
            // unset `TX_EMPTY_CTRL` bit (`i2c1_handshake`) and the missing
            // disable-poll this module works around, worth its own defect
            // report. Unreachable today: every frequency this board ever
            // requests (400kHz, `wings::motor::pca9685::MAXIMUM_I2C_FREQUENCY_HZ`;
            // 400kHz/1MHz, the displays) is comfortably in range. Re-asserting
            // the enable here means a future config this driver hasn't
            // anticipated can never leave the peripheral silently disabled
            // for whatever runs next on the bus.
            i2c1.ic_enable().write(|w| w.set_enable(true));
        })?;
        APPLIED_FREQUENCY_HZ.store(config.frequency, Ordering::Release);
        Ok(())
    }

    /* === Tests === */
}

/* === Tests === */
