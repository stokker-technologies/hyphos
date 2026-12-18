/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The LoRa `Link` adapter: an SX127x radio through `lora-phy`, one single-receive window at a time.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_time::{Duration, Instant};
use lora_phy::{
    DelayNs, LoRa, RxMode,
    mod_params::{Bandwidth, CodingRate, ModulationParams, PacketParams, RadioError, SpreadingFactor},
    mod_traits::RadioKind,
};

// Local Imports
use super::{HALF_DUPLEX_TURNAROUND, Link, LinkError, SendTiming, airtime::DutyCycle, elapsed_ms, turnaround};
use hyphos_protocol::mesh::MAX_PACKET_SIZE;

/* === Constants === */

/// The highest output power the RFM95's `PA_BOOST` stage sustains at a 10% duty cycle; +20 dBm is rated for 1% only.
pub const MAX_POWER_DBM: i8 = 17;

const PREAMBLE_SYMBOLS: u16 = 8;
const SPREADING_FACTOR: SpreadingFactor = SpreadingFactor::_7;
const SPREADING_FACTOR_BITS: u64 = 7;
const BANDWIDTH: Bandwidth = Bandwidth::_250KHz;
const BANDWIDTH_HZ: u32 = 250_000;
const IMPLICIT_HEADER: bool = false;
const SYMBOL_DURATION_US: u64 = (1 << SPREADING_FACTOR_BITS) * 1_000_000 / BANDWIDTH_HZ as u64;
const MIN_RECEIVE_SYMBOLS: u16 = 4;
const MAX_RECEIVE_SYMBOLS: u16 = 1_023;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A regulated sub-band a `LoRa` link transmits in: its centre frequency, the widest channel that fits, and its limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Band {
    pub center_hz: u32,

    pub width_hz: u32,

    /// The most effective radiated power the band allows, in dBm.
    pub max_erp_dbm: i8,

    /// The share of each hour the transmitter may be on, in thousandths.
    pub duty_cycle_permille: u16,
}

/// How a `LoRa` link uses its band.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LoraConfig {
    pub band: Band,

    /// Conducted output power, in dBm, at most [`MAX_POWER_DBM`].
    pub power_dbm: i8,
}

pub struct LoraLink<RK, DLY>
where
    RK: RadioKind,
    DLY: DelayNs,
{
    lora: LoRa<RK, DLY>,
    modulation: ModulationParams,
    tx: PacketParams,
    rx: PacketParams,
    power_dbm: i32,
    duty: DutyCycle,
    send_timing: SendTiming,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Band {
    /// EU868 sub-band h1.6 of ERC Recommendation 70-03 Annex 1, 869.40-869.65 MHz: 500 mW e.r.p. (27 dBm) and a 10%
    /// duty cycle.
    pub const EU868_869_4: Self = Self {
        center_hz: 869_525_000,
        width_hz: 250_000,
        max_erp_dbm: 27,
        duty_cycle_permille: 100,
    };
}

impl LoraConfig {
    /// 10 dBm in the EU868 869.4 MHz sub-band: well inside its limits, and quiet enough for nodes on one bench.
    pub const DEFAULT: Self = Self { band: Band::EU868_869_4, power_dbm: 10 };

    /// Checks the configuration against the radio and the band; a bad one fails the build where it is a constant.
    #[must_use]
    pub const fn validated(self) -> Self {
        assert!(self.band.width_hz >= BANDWIDTH_HZ, "the band is narrower than the link's 250 kHz channel");
        assert!(self.power_dbm >= -4 && self.power_dbm <= MAX_POWER_DBM, "RFM95 output power is -4 to +17 dBm");
        assert!(self.power_dbm <= self.band.max_erp_dbm, "the output power exceeds the band's e.r.p. limit");
        assert!(self.band.duty_cycle_permille > 0 && self.band.duty_cycle_permille <= 1_000, "a duty cycle is 1 to 1000 permille");
        self
    }
}

impl Default for LoraConfig {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl<RK, DLY> LoraLink<RK, DLY>
where
    RK: RadioKind,
    DLY: DelayNs,
{
    /// A link in the default band and power, [`LoraConfig::DEFAULT`].
    pub fn new(lora: LoRa<RK, DLY>) -> Result<Self, RadioError> {
        Self::with_config(lora, LoraConfig::DEFAULT)
    }

    pub fn with_config(mut lora: LoRa<RK, DLY>, config: LoraConfig) -> Result<Self, RadioError> {
        let config = config.validated();
        let modulation = lora.create_modulation_params(SPREADING_FACTOR, BANDWIDTH, CodingRate::_4_5, config.band.center_hz)?;
        let tx = lora.create_tx_packet_params(PREAMBLE_SYMBOLS, IMPLICIT_HEADER, true, false, &modulation)?;
        let max_packet_size = u8::try_from(MAX_PACKET_SIZE).map_err(|_| RadioError::PayloadSizeMismatch(MAX_PACKET_SIZE, 255))?;
        let rx = lora.create_rx_packet_params(PREAMBLE_SYMBOLS, IMPLICIT_HEADER, max_packet_size, true, false, &modulation)?;
        Ok(Self {
            lora,
            modulation,
            tx,
            rx,
            power_dbm: i32::from(config.power_dbm),
            duty: DutyCycle::new(config.band.duty_cycle_permille),
            send_timing: SendTiming::default(),
        })
    }
}

impl<RK, DLY> Link for LoraLink<RK, DLY>
where
    RK: RadioKind,
    DLY: DelayNs,
{
    // One SX127x packet at most.
    const MTU: usize = 255;

    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        let airtime = time_on_air(frame.len());
        embassy_time::Timer::after(self.duty.ready_in(Instant::now(), airtime)).await;
        let turnaround_ms = turnaround().await;
        let prepared_at = Instant::now();
        self.lora.prepare_for_tx(&self.modulation, &mut self.tx, self.power_dbm, frame).await.map_err(|error| failed(&error))?;
        let transmitted_at = Instant::now();
        // Airtime counts as spent once the radio keys up, even when the transmission then fails.
        let result = self.lora.tx().await;
        let done = Instant::now();
        self.duty.spend(done, airtime.max(done.duration_since(transmitted_at)));
        result.map_err(|error| failed(&error))?;
        self.send_timing = SendTiming {
            turnaround_ms,
            preparation_ms: elapsed_ms(prepared_at, transmitted_at),
            transmit_ms: elapsed_ms(transmitted_at, done),
        };
        Ok(())
    }

    fn ready_in(&self, length: usize) -> Duration {
        self.duty.ready_in(Instant::now(), time_on_air(length))
    }

    fn longest_send(&self, length: usize) -> Duration {
        let airtime = time_on_air(length);
        self.duty.longest_wait(airtime) + HALF_DUPLEX_TURNAROUND + airtime
    }

    async fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LinkError> {
        self.lora.prepare_for_rx(receive_mode(timeout), &self.modulation, &self.rx).await.map_err(|error| failed(&error))?;
        match self.lora.rx(&self.rx, buffer).await {
            Ok((length, _)) => Ok(usize::from(length)),
            Err(RadioError::ReceiveTimeout) => Err(LinkError::Timeout),
            Err(error) => Err(failed(&error)),
        }
    }

    fn send_timing(&self) -> SendTiming {
        self.send_timing
    }
}

/* === Public Functions === */

/// How long a frame of `length` bytes keeps the radio on: Semtech's `LoRa` time-on-air formula for this link's SF7,
/// 250 kHz, 4/5 coding, explicit header and CRC.
#[must_use]
pub const fn time_on_air(length: usize) -> Duration {
    const CODING_RATE: u64 = 1;
    let preamble_quarter_symbols = (PREAMBLE_SYMBOLS as u64) * 4 + 17;
    let bits = 8 * length as u64 + 16 - 4 * SPREADING_FACTOR_BITS + 28;
    let payload_symbols = 8 + bits.div_ceil(4 * SPREADING_FACTOR_BITS) * (CODING_RATE + 4);
    Duration::from_micros((preamble_quarter_symbols * SYMBOL_DURATION_US).div_ceil(4) + payload_symbols * SYMBOL_DURATION_US)
}

/* === Private Functions === */

fn failed(error: &RadioError) -> LinkError {
    defmt::warn!("radio failed: {}", error);
    LinkError::Failed
}

/// A single window misses a frame that starts as it ends or before the next one opens, so a link with no deadline
/// listens continuously.
fn receive_mode(timeout: Duration) -> RxMode {
    if timeout == Duration::MAX { RxMode::Continuous } else { RxMode::Single(receive_symbols(timeout)) }
}

fn receive_symbols(duration: Duration) -> u16 {
    let symbols = duration.as_micros().saturating_add(SYMBOL_DURATION_US - 1) / SYMBOL_DURATION_US;
    u16::try_from(symbols).unwrap_or(u16::MAX).clamp(MIN_RECEIVE_SYMBOLS, MAX_RECEIVE_SYMBOLS)
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receive_window_minimum() {
        assert_eq!(receive_symbols(Duration::from_micros(1)), 4);
    }

    #[test]
    fn receive_window_symbol() {
        assert_eq!(receive_symbols(Duration::from_millis(250)), 489);
        assert_eq!(receive_symbols(Duration::from_millis(600)), 1_023);
    }

    #[test]
    fn receive_window_limit() {
        assert_eq!(receive_symbols(Duration::from_secs(2)), 1_023);
    }

    #[test]
    fn endless_receive_continuous() {
        assert!(receive_mode(Duration::MAX) == RxMode::Continuous);
        assert!(receive_mode(Duration::from_millis(250)) == RxMode::Single(489));
    }

    #[test]
    fn airtime_matches_semtech() {
        // SF7, 250 kHz, CR 4/5, explicit header, CRC, 8-symbol preamble: 6.272 ms of preamble, then 8 + 5 * ceil(...)
        // payload symbols of 512 us.
        assert_eq!(SYMBOL_DURATION_US, 512);
        assert_eq!(time_on_air(10), Duration::from_micros(6_272 + 28 * 512));
        assert_eq!(time_on_air(MAX_PACKET_SIZE), Duration::from_micros(6_272 + 148 * 512));
    }

    #[test]
    fn default_config_legal() {
        let config = LoraConfig::DEFAULT.validated();
        // The 250 kHz channel spans the whole 869.40-869.65 MHz sub-band.
        assert_eq!(config.band.center_hz - BANDWIDTH_HZ / 2, 869_400_000);
        assert_eq!(config.band.center_hz + BANDWIDTH_HZ / 2, 869_650_000);
        assert!(config.power_dbm <= MAX_POWER_DBM);
    }

    #[test]
    fn variable_length_sf6() {
        assert!(SPREADING_FACTOR != SpreadingFactor::_6 || IMPLICIT_HEADER);
    }
}
