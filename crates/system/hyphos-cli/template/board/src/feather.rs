/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The Feather RP2040 RFM95 itself: its header pin map, and on the RP2040 the board start that quiesces every pad,
// brings up USB, flash, the status pixel, the buses and the radio, hands wings their pins, and parks the pads on restart.

/* === Modules === */

/* === Re-Exports === */

#[cfg(target_arch = "arm")]
pub use rp2040::{Board, Flash, I2cBus, Platform, RedLed, SecondaryCore, SpiBus, Storage};

#[cfg(target_arch = "arm")]
pub(crate) use rp2040::{Header, Requests};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use hyphos_core::peripheral::{self, Board as _, Capabilities, PinDefinition, Role};
use hyphos_protocol::contract::Metadata;

/* === Constants === */

/// The GPIO of the onboard red LED, D13 on the header.
pub const RED_LED: u8 = 13;

const DIGITAL: Capabilities = Capabilities::DIGITAL.with(Capabilities::PWM);
const ANALOG: Capabilities = DIGITAL.with(Capabilities::ANALOG);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The Adafruit Feather RP2040 RFM95. The radio's select, reset and interrupt lines are not on the header.
pub struct FeatherRp2040Rfm95;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl peripheral::Board for FeatherRp2040Rfm95 {
    const METADATA: Metadata = Metadata::new("adafruit.feather_rp2040_rfm95", "Feather RP2040 RFM95");

    const PINS: &'static [PinDefinition] = &[
        PinDefinition {
            role: Role::Tx,
            gpio: 0,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Rx,
            gpio: 1,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Sda,
            gpio: 2,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Scl,
            gpio: 3,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D5,
            gpio: 5,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D6,
            gpio: 6,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Miso,
            gpio: 8,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D9,
            gpio: 9,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D10,
            gpio: 10,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D11,
            gpio: 11,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D12,
            gpio: 12,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D13,
            gpio: 13,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Sck,
            gpio: 14,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::Mosi,
            gpio: 15,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D24,
            gpio: 24,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::D25,
            gpio: 25,
            capabilities: DIGITAL,
            reserved: false,
        },
        PinDefinition {
            role: Role::A0,
            gpio: 26,
            capabilities: ANALOG,
            reserved: false,
        },
        PinDefinition {
            role: Role::A1,
            gpio: 27,
            capabilities: ANALOG,
            reserved: false,
        },
        PinDefinition {
            role: Role::A2,
            gpio: 28,
            capabilities: ANALOG,
            reserved: false,
        },
        PinDefinition {
            role: Role::A3,
            gpio: 29,
            capabilities: ANALOG,
            reserved: false,
        },
    ];

    const IO_VOLTAGE_MV: u16 = 3_300;

    /// The 600 mA regulator, less the RP2040, flash and status pixel.
    const CURRENT_BUDGET_MA: u16 = 500;
}

impl FeatherRp2040Rfm95 {
    /// The GPIO behind `role`, if the header has it.
    #[must_use]
    pub const fn gpio(role: Role) -> Option<u8> {
        let mut index = 0;
        while index < Self::PINS.len() {
            if Self::PINS[index].role as u8 == role as u8 {
                return Some(Self::PINS[index].gpio);
            }
            index += 1;
        }
        None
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
    use core::{convert::Infallible, mem::ManuallyDrop};

    // Third Party Imports
    use embassy_executor::{Executor, Spawner};
    use embassy_rp::{
        Peri, bind_interrupts,
        clocks::RoscRng,
        flash::{self, Blocking},
        gpio::{Flex, Input, Level, Output, Pin, Pull},
        i2c::{self, Async as I2cAsync, I2c, InterruptHandler as I2cInterruptHandler},
        multicore::{Stack, spawn_core1},
        peripherals::{
            CORE1, DMA_CH0, DMA_CH1, DMA_CH2, FLASH, I2C1, PIN_0, PIN_1, PIN_2, PIN_3, PIN_5, PIN_6, PIN_8, PIN_9, PIN_10, PIN_11, PIN_12,
            PIN_13, PIN_14, PIN_15, PIN_24, PIN_25, PIN_26, PIN_27, PIN_28, PIN_29, PIO0, SPI1, USB, WATCHDOG,
        },
        pio::{InterruptHandler as PioInterruptHandler, Pio},
        pio_programs::ws2812::{PioWs2812, PioWs2812Program},
        spi::{Async as SpiAsync, Config as SpiConfig, Spi},
        usb::{Driver, InterruptHandler as UsbInterruptHandler},
        watchdog::Watchdog,
    };
    use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
    use embassy_time::Timer;
    use embedded_hal::digital::{ErrorType, OutputPin};
    use static_cell::StaticCell;

    // Local Imports
    use crate::{
        auxiliary::{AuxiliaryGpio, AuxiliaryPin, State as AuxiliaryState},
        bus::{HybridAsyncSpi, SharedI2c, SharedSpi},
        hardware::{Idle, ValidatedHardware},
        radio::{self, RFM_SPI_FREQUENCY_HZ, Radio},
        status_led,
        usb::{self, UsbReader, UsbWriter},
        wings::{MotorResources, OledResources, TftResources},
    };
    use hyphos_core::{
        identity::{self, Identity},
        platform::led,
    };
    use hyphos_protocol::{
        error::Error as ProtocolError,
        node::{AUX_GPIO_COUNT, AuxGpioAccess, AuxGpioId, AuxGpioMode, Bootloader, SessionId},
    };

    /* === Constants === */

    const FLASH_SIZE: usize = 8 * 1024 * 1024;
    const FLASH_UNIQUE_ID_SIZE: usize = 16;
    const SPI_DMA_MINIMUM_BYTES: usize = 512;
    const SECONDARY_STACK_BYTES: usize = 8192;
    static AUXILIARY: StaticCell<AuxiliaryState> = StaticCell::new();
    static LED_SIGNALS: led::Signals = led::Signals::new();
    static RESTART_REQUESTS: Requests = Requests::new();
    static I2C_BUS: StaticCell<I2cBus> = StaticCell::new();
    static SPI_BUS: StaticCell<SpiBus> = StaticCell::new();
    static SECONDARY_EXECUTOR: StaticCell<Executor> = StaticCell::new();
    static SECONDARY_STACK: StaticCell<Stack<SECONDARY_STACK_BYTES>> = StaticCell::new();

    /// Every header pad, buses included.
    const HEADER_PINS: [u8; 20] = [0, 1, 2, 3, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 24, 25, 26, 27, 28, 29];

    /// The IO bank function that hands a pad to SIO, whose output enable was just cleared.
    const SIO_FUNCTION: u8 = 5;

    const RESPONSE_GRACE_MS: u64 = 100;

    /* === Macros === */

    bind_interrupts!(struct Irqs {
        USBCTRL_IRQ => UsbInterruptHandler<USB>;
        PIO0_IRQ_0 => PioInterruptHandler<PIO0>;
        I2C1_IRQ => I2cInterruptHandler<I2C1>;
        DMA_IRQ_0 => embassy_rp::dma::InterruptHandler<DMA_CH0>, embassy_rp::dma::InterruptHandler<DMA_CH1>, embassy_rp::dma::InterruptHandler<DMA_CH2>;
    });

    /* === Type Aliases === */

    pub type I2cBus = SharedI2c<CriticalSectionRawMutex, I2c<'static, I2C1, I2cAsync>>;
    pub type SpiBus = SharedSpi<CriticalSectionRawMutex, HybridAsyncSpi<Spi<'static, SPI1, SpiAsync>>>;
    pub type Flash = flash::Flash<'static, FLASH, Blocking, FLASH_SIZE>;
    pub type Storage = hyphos_core::node::storage::FlashStorage<Flash>;

    /* === Structs === */

    pub struct Board {
        pub identity: Identity,

        pub flash: Flash,

        pub usb: (UsbReader, UsbWriter),

        pub radio: Option<Radio>,

        pub platform: Platform,

        pub secondary_core: SecondaryCore,

        auxiliary: &'static AuxiliaryState,
        motor: Option<MotorResources>,
        tft: Option<TftResources>,
        oled: Option<OledResources>,
        red_led: Option<RedLed>,
    }

    /// The onboard red LED as an `embedded-hal` output; high is lit.
    pub struct RedLed(ManuallyDrop<Flex<'static>>);

    pub struct SecondaryCore {
        core: Peri<'static, CORE1>,
    }

    pub(crate) struct SpiPads {
        sck: Peri<'static, PIN_14>,
        mosi: Peri<'static, PIN_15>,
        miso: Peri<'static, PIN_8>,
    }

    pub(crate) struct I2cPads {
        sda: Peri<'static, PIN_2>,
        scl: Peri<'static, PIN_3>,
    }

    pub(crate) struct Header {
        pins: [Option<ManuallyDrop<Flex<'static>>>; 30],
    }

    pub(crate) struct PadPlan;

    pub(crate) struct Requests {
        requested: Signal<CriticalSectionRawMutex, Option<Bootloader>>,
    }

    pub struct Platform {
        auxiliary: &'static AuxiliaryState,
        restart: &'static Requests,
        led: led::Handle,
    }

    /* === Enums === */

    /* === Traits === */

    /* === Implementations === */

    impl Board {
        #[expect(clippy::unused_async, reason = "construction is part of the async composition root contract")]
        #[allow(clippy::too_many_lines, reason = "explicit physical construction order is safety-critical")]
        #[expect(
            clippy::unused_async_trait_impl,
            reason = "Keep hardware initialization lazy within the asynchronous board boot sequence."
        )]
        pub async fn start(spawner: Spawner, product: &'static str, hardware: ValidatedHardware) -> Self {
            usb::check_double_reset();
            // The stack grows down towards the statics. The guard turns an overflow into a fault at its edge instead
            // of silent corruption of whatever static lies below, which shows up later as an unrelated crash.
            if embassy_rp::install_core0_stack_guard().is_err() {
                defmt::warn!("stack guard not installed: the MPU is already configured");
            }
            let peripherals = embassy_rp::init(embassy_rp::config::Config::default());

            let (spi_pads, i2c_pads, mut header) = PadPlan::quiesce(
                &hardware,
                peripherals.PIN_0,
                peripherals.PIN_1,
                peripherals.PIN_2,
                peripherals.PIN_3,
                peripherals.PIN_5,
                peripherals.PIN_6,
                peripherals.PIN_8,
                peripherals.PIN_9,
                peripherals.PIN_10,
                peripherals.PIN_11,
                peripherals.PIN_12,
                peripherals.PIN_13,
                peripherals.PIN_14,
                peripherals.PIN_15,
                peripherals.PIN_24,
                peripherals.PIN_25,
                peripherals.PIN_26,
                peripherals.PIN_27,
                peripherals.PIN_28,
                peripherals.PIN_29,
            );

            let mut flash = flash::Flash::<_, Blocking, FLASH_SIZE>::new_blocking(peripherals.FLASH);
            let mut unique_id = [0; FLASH_UNIQUE_ID_SIZE];
            defmt::unwrap!(flash.blocking_unique_id(&mut unique_id));
            let identity = Identity {
                node: identity::from_hardware_unique_id(&unique_id),
                session: session_id(),
            };

            let (led, led_listener) = LED_SIGNALS.split();
            let Pio { mut common, sm0, .. } = Pio::new(peripherals.PIO0, Irqs);
            let program = PioWs2812Program::new(&mut common);
            let pixel = PioWs2812::new(&mut common, sm0, peripherals.DMA_CH0, Irqs, peripherals.PIN_4, &program);
            spawner.spawn(defmt::unwrap!(status_led::run(pixel, led_listener)));
            spawner.spawn(defmt::unwrap!(restart(peripherals.WATCHDOG, &RESTART_REQUESTS, hardware)));
            spawner.spawn(defmt::unwrap!(usb::disarm_double_reset()));

            let driver = Driver::new(peripherals.USB, Irqs);
            let (device, usb) = usb::build(driver, identity.node, product, &RESTART_REQUESTS);
            spawner.spawn(defmt::unwrap!(usb::device_task(device)));

            let mut radio_config = SpiConfig::default();
            radio_config.frequency = RFM_SPI_FREQUENCY_HZ;
            let radio_pins = hardware.buses_enabled().then(|| {
                (
                    Output::new(peripherals.PIN_16, Level::High),
                    Output::new(peripherals.PIN_17, Level::High),
                    Input::new(peripherals.PIN_21, Pull::None),
                    Input::new(peripherals.PIN_22, Pull::None),
                )
            });
            let spi =
                spi_pads.map(|pads| start_spi(peripherals.SPI1, pads, peripherals.DMA_CH1, peripherals.DMA_CH2, radio_config.clone()));
            let radio = spi.zip(radio_pins).map(|(spi, (cs, reset, dio0, dio1))| radio::build(spi, radio_config, cs, reset, dio0, dio1));
            let i2c = i2c_pads.map(|pads| start_i2c(peripherals.I2C1, pads));
            let tft = hardware
                .tft()
                .map(|wiring| TftResources::new(&mut header, wiring, spi.expect("validated SPI"), i2c.expect("validated I2C")));
            let oled = hardware.oled().map(|wiring| OledResources::new(&mut header, wiring, i2c.expect("validated I2C")));
            let motor = hardware.motor().then(|| MotorResources::new(i2c.expect("declared motor I2C")));
            let red_led = hardware.red_led().then(|| RedLed::new(header.take(super::RED_LED)));
            let auxiliary = AUXILIARY.init(AuxiliaryState::new(AuxiliaryGpio::new(hardware, |pin| header.take(pin))));

            let platform = Platform::new(auxiliary, &RESTART_REQUESTS, led);

            Self {
                identity,
                flash,
                usb,
                radio,
                platform,
                secondary_core: SecondaryCore { core: peripherals.CORE1 },
                auxiliary,
                motor,
                tft,
                oled,
                red_led,
            }
        }

        pub fn take_auxiliary(&mut self, id: AuxGpioId) -> Result<AuxiliaryPin, ProtocolError> {
            self.auxiliary.take(id)
        }

        pub fn take_motor(&mut self) -> Option<MotorResources> {
            self.motor.take()
        }
        pub fn take_tft(&mut self) -> Option<TftResources> {
            self.tft.take()
        }
        pub fn take_oled(&mut self) -> Option<OledResources> {
            self.oled.take()
        }
        /// The red LED, if the declaration claimed it with [`Hardware::red_led`](crate::Hardware::red_led).
        pub fn take_red_led(&mut self) -> Option<RedLed> {
            self.red_led.take()
        }
    }

    impl RedLed {
        fn new(mut pin: ManuallyDrop<Flex<'static>>) -> Self {
            pin.set_low();
            pin.set_as_output();
            Self(pin)
        }
    }

    impl ErrorType for RedLed {
        type Error = Infallible;
    }

    impl OutputPin for RedLed {
        fn set_high(&mut self) -> Result<(), Self::Error> {
            self.0.set_high();
            Ok(())
        }
        fn set_low(&mut self) -> Result<(), Self::Error> {
            self.0.set_low();
            Ok(())
        }
    }

    impl SecondaryCore {
        pub fn start<F>(self, spawn: F)
        where
            F: FnOnce(Spawner) + Send + 'static,
        {
            spawn_core1(self.core, SECONDARY_STACK.init(Stack::new()), move || SECONDARY_EXECUTOR.init(Executor::new()).run(spawn));
        }
    }

    impl Header {
        pub(crate) fn take(&mut self, pin: u8) -> ManuallyDrop<Flex<'static>> {
            self.pins[usize::from(pin)].take().expect("validated exclusive pad")
        }
    }

    impl PadPlan {
        #[allow(clippy::too_many_arguments)]
        pub(crate) fn quiesce(
            plan: &ValidatedHardware, p0: Peri<'static, PIN_0>, p1: Peri<'static, PIN_1>, p2: Peri<'static, PIN_2>,
            p3: Peri<'static, PIN_3>, p5: Peri<'static, PIN_5>, p6: Peri<'static, PIN_6>, p8: Peri<'static, PIN_8>,
            p9: Peri<'static, PIN_9>, p10: Peri<'static, PIN_10>, p11: Peri<'static, PIN_11>, p12: Peri<'static, PIN_12>,
            p13: Peri<'static, PIN_13>, p14: Peri<'static, PIN_14>, p15: Peri<'static, PIN_15>, p24: Peri<'static, PIN_24>,
            p25: Peri<'static, PIN_25>, p26: Peri<'static, PIN_26>, p27: Peri<'static, PIN_27>, p28: Peri<'static, PIN_28>,
            p29: Peri<'static, PIN_29>,
        ) -> (Option<SpiPads>, Option<I2cPads>, Header) {
            let mut header = Header { pins: core::array::from_fn(|_| None) };
            header.pins[0] = Some(idle(p0, 0, plan));
            header.pins[1] = Some(idle(p1, 1, plan));
            header.pins[5] = Some(idle(p5, 5, plan));
            header.pins[6] = Some(idle(p6, 6, plan));
            header.pins[9] = Some(idle(p9, 9, plan));
            header.pins[10] = Some(idle(p10, 10, plan));
            header.pins[11] = Some(idle(p11, 11, plan));
            header.pins[12] = Some(idle(p12, 12, plan));
            header.pins[13] = Some(idle(p13, 13, plan));
            header.pins[24] = Some(idle(p24, 24, plan));
            header.pins[25] = Some(idle(p25, 25, plan));
            header.pins[26] = Some(idle(p26, 26, plan));
            header.pins[27] = Some(idle(p27, 27, plan));
            header.pins[28] = Some(idle(p28, 28, plan));
            header.pins[29] = Some(idle(p29, 29, plan));

            if !plan.buses_enabled() {
                header.pins[2] = Some(idle(p2, 2, plan));
                header.pins[3] = Some(idle(p3, 3, plan));
                header.pins[8] = Some(idle(p8, 8, plan));
                header.pins[14] = Some(idle(p14, 14, plan));
                header.pins[15] = Some(idle(p15, 15, plan));

                return (None, None, header);
            }
            // All header pads, not only chip selects, are parked before bus tokens
            // leave this owner. The typed tokens remain owned while PAC sets idle.
            for pin in [2, 3, 8, 14, 15] {
                idle_bus_pin(pin);
            }
            let i2c = if plan.i2c_enabled() {
                Some(I2cPads { sda: p2, scl: p3 })
            } else {
                header.pins[2] = Some(idle(p2, 2, plan));
                header.pins[3] = Some(idle(p3, 3, plan));
                None
            };
            (Some(SpiPads { sck: p14, mosi: p15, miso: p8 }), i2c, header)
        }
    }

    impl SpiPads {
        pub(crate) fn into_parts(self) -> (Peri<'static, PIN_14>, Peri<'static, PIN_15>, Peri<'static, PIN_8>) {
            (self.sck, self.mosi, self.miso)
        }
    }

    impl I2cPads {
        pub(crate) fn into_parts(self) -> (Peri<'static, PIN_3>, Peri<'static, PIN_2>) {
            (self.scl, self.sda)
        }
    }

    impl Requests {
        pub(crate) const fn new() -> Self {
            Self { requested: Signal::new() }
        }

        pub(crate) fn schedule(&self, bootloader: Option<Bootloader>) {
            self.requested.signal(bootloader);
        }
    }

    impl Platform {
        pub(crate) fn new(auxiliary: &'static AuxiliaryState, restart: &'static Requests, led: led::Handle) -> Self {
            Self { auxiliary, restart, led }
        }
    }

    impl hyphos_core::platform::Platform for Platform {
        fn auxiliary_gpio_modes(&self) -> [AuxGpioMode; AUX_GPIO_COUNT] {
            self.auxiliary.with(|gpio_state| gpio_state.modes())
        }
        fn auxiliary_gpio_access(&self) -> [AuxGpioAccess; AUX_GPIO_COUNT] {
            self.auxiliary.with(|gpio_state| gpio_state.access())
        }
        fn restart(&mut self, bootloader: Option<Bootloader>) {
            self.restart.schedule(bootloader);
        }
        fn led(&self) -> led::Handle {
            self.led
        }
    }

    /* === Public Functions === */

    /// Returns every header pad to its declared safe level before a restart: outputs off, bus functions released, and
    /// each claimed pin's pull applied, so nothing stays driven while the chip resets and boots again.
    pub(crate) fn park(plan: &ValidatedHardware) {
        for pin in HEADER_PINS {
            let bit = 1_u32 << pin;
            rp_pac::SIO.gpio_oe(0).value_clr().write_value(bit);
            rp_pac::IO_BANK0.gpio(usize::from(pin)).ctrl().modify(|value| value.set_funcsel(SIO_FUNCTION));
            let idle = plan.idle(pin);
            rp_pac::PADS_BANK0.gpio(usize::from(pin)).modify(|value| {
                value.set_ie(true);
                value.set_pue(idle == Idle::PullUp);
                value.set_pde(idle == Idle::PullDown);
            });
        }
    }

    #[embassy_executor::task]
    pub(crate) async fn restart(watchdog: Peri<'static, WATCHDOG>, requests: &'static Requests, plan: ValidatedHardware) -> ! {
        let bootloader = requests.requested.wait().await;
        Timer::after_millis(RESPONSE_GRACE_MS).await;
        // The node's lease already finalized; every pad now returns to its declared safe level before the reset.
        park(&plan);

        match bootloader {
            Some(Bootloader::Usb) => embassy_rp::rom_data::reset_to_usb_boot(0, 0),
            None => Watchdog::new(watchdog).trigger_reset(),
        }

        loop {
            core::hint::spin_loop();
        }
    }

    /* === Private Functions === */

    fn start_spi(
        peripheral: Peri<'static, SPI1>, pads: SpiPads, transmit_dma: Peri<'static, DMA_CH1>, receive_dma: Peri<'static, DMA_CH2>,
        config: SpiConfig,
    ) -> &'static SpiBus {
        let (sck, mosi, miso) = pads.into_parts();
        let spi = Spi::new(peripheral, sck, mosi, miso, transmit_dma, receive_dma, Irqs, config);
        &*SPI_BUS.init(SharedSpi::new(HybridAsyncSpi::new(spi, SPI_DMA_MINIMUM_BYTES)))
    }

    fn start_i2c(peripheral: Peri<'static, I2C1>, pads: I2cPads) -> &'static I2cBus {
        let (scl, sda) = pads.into_parts();
        let i2c = I2c::new_async(peripheral, scl, sda, Irqs, i2c::Config::default());
        // Embassy 0.10 omits IC_CON.TX_EMPTY_CTRL initialization. Enable the
        // shift-register-empty handshake before publishing the idle bus.
        let registers = rp_pac::I2C1;
        registers.ic_enable().write(|w| w.set_enable(false));
        registers.ic_con().modify(|w| w.set_tx_empty_ctrl(true));
        registers.ic_enable().write(|w| w.set_enable(true));
        &*I2C_BUS.init(SharedI2c::new(i2c))
    }

    fn session_id() -> SessionId {
        let mut rng = RoscRng;
        loop {
            let mut bytes = [0; 2];
            rng.fill_bytes(&mut bytes);
            let session = SessionId(u16::from_le_bytes(bytes));
            if session != SessionId::UNKNOWN {
                return session;
            }
        }
    }

    fn idle(pin: Peri<'static, impl Pin>, number: u8, plan: &ValidatedHardware) -> ManuallyDrop<Flex<'static>> {
        let mut pin = Flex::new(pin);
        pin.set_as_input();
        pin.set_drive_strength(embassy_rp::gpio::Drive::_2mA);
        pin.set_pull(Pull::None);
        match plan.idle(number) {
            Idle::PullUp => {
                pin.set_high();
                pin.set_pull(Pull::Up);
            }
            Idle::PullDown => pin.set_pull(Pull::Down),
            Idle::HighImpedance => {}
        }
        ManuallyDrop::new(pin)
    }

    fn idle_bus_pin(index: u8) {
        let bit = 1_u32 << index;
        rp_pac::SIO.gpio_out(0).value_clr().write_value(bit);
        rp_pac::SIO.gpio_oe(0).value_clr().write_value(bit);
        rp_pac::PADS_BANK0.gpio(usize::from(index)).modify(|value| {
            value.set_ie(true);
            value.set_pue(false);
            value.set_pde(false);
        });
    }

    /* === Tests === */
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_map_to_gpio() {
        assert_eq!(FeatherRp2040Rfm95::gpio(Role::D9), Some(9));
        assert_eq!(FeatherRp2040Rfm95::gpio(Role::A0), Some(26));
        assert_eq!(FeatherRp2040Rfm95::gpio(Role::D4), None);
    }
}
