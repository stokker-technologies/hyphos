/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Adafruit DC Motor + Stepper `FeatherWing` owner and its stepper ports.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, with_timeout};
use embedded_hal_async::i2c::I2c;
use pwm_pca9685::{Address, ChannelOnOffControl, Error, Pca9685};

// Local Imports
use super::Microsteps;
use super::{
    plan::Direction,
    stepper::{Duty, StepTiming, StepperDriver, micros},
};
use crate::bus::I2cBatch;

/* === Constants === */

pub const ADDRESS: u8 = 0x60;
pub const MAXIMUM_I2C_FREQUENCY_HZ: u32 = 400_000;
pub const STEPPER_PORTS: usize = 2;
const PWM_PRESCALE_1_526_HZ: u8 = 3;
const MAXIMUM_DUTY: u16 = 4095;
const PWM_CHANNELS: [usize; 4] = [2, 7, 8, 13];
const DIRECTION_CHANNELS: [usize; 8] = [3, 4, 5, 6, 9, 10, 11, 12];
const FIRST_CHANNEL_REGISTER: u8 = 0x06;
const BYTES_PER_CHANNEL: usize = 4;
const FULL_ON_OFF: u8 = 0b0001_0000;
const TRANSACTION_TIMEOUT: Duration = Duration::from_millis(250);
const MICROSTEP_CURVE_4: [u16; 5] = [0, 1567, 2896, 3784, 4095];
const MICROSTEP_CURVE_8: [u16; 9] = [0, 799, 1567, 2275, 2896, 3405, 3784, 4016, 4095];

/* === Macros === */

/* === Type Aliases === */

type Commits = Channel<CriticalSectionRawMutex, Commit, STEPPER_PORTS>;
type Acks = [Signal<CriticalSectionRawMutex, Result<StepTiming, OutputUnavailable>>; STEPPER_PORTS];

/* === Structs === */

pub struct Wing<I2C> {
    shared: Shared,
    boundary: Boundary<I2C>,
}

pub struct WingRunner<I2C: 'static> {
    shared: &'static Shared,
    boundary: &'static mut Boundary<I2C>,
}

pub struct StepperPort {
    shared: &'static Shared,
    port: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("motor output is unavailable")]
pub struct OutputUnavailable;

struct Shared {
    commits: Commits,
    acks: Acks,
}

#[derive(Clone, Copy)]
struct Commit {
    port: usize,
    action: StepperAction,

    enqueued: Instant,
}

struct Boundary<I2C> {
    i2c: I2C,
    state: Option<WingState<I2C>>,
    timeout: Duration,
}

struct WingState<I2C> {
    i2c: I2C,
    steppers: [StepperState; STEPPER_PORTS],
    outputs: [ChannelOnOffControl; 16],
}

#[derive(Clone, Copy)]
struct StepperState {
    phase: u8,
    microsteps: Microsteps,
    duty_percent: u8,
}

#[derive(Clone, Copy)]
struct Run {
    data: [u8; 1 + BYTES_PER_CHANNEL * 16],
    length: usize,
}

struct WindingPins {
    pwm: usize,
    positive: usize,
    negative: usize,
}

/* === Enums === */

/// A failed motor wing transaction, keeping the bus error `E`.
#[derive(Debug, thiserror::Error)]
pub enum WingError<E> {
    // The Device Error Retains E; The HAL Does Not Require core::error::Error.
    #[error("motor device transaction failed: {0:?}")]
    Device(pwm_pca9685::Error<E>),

    #[error("motor device transaction timed out")]
    Timeout,
}

#[derive(Clone, Copy)]
enum StepperAction {
    SetMode(Microsteps),
    Step(Direction),
    Hold(Duty),
    Release,
}

/* === Traits === */

/* === Implementations === */

impl Shared {
    const fn new() -> Self {
        Self {
            commits: Channel::new(),
            acks: [Signal::new(), Signal::new()],
        }
    }
}

impl<I2C, E> Wing<I2C>
where
    I2C: I2c<Error = E> + I2cBatch<Error = E> + Clone,
{
    pub async fn connect(i2c: I2C) -> Result<Self, WingError<E>> {
        let boundary = Boundary::connect(i2c, TRANSACTION_TIMEOUT).await?;
        Ok(Self { shared: Shared::new(), boundary })
    }

    pub fn into_steppers(&'static mut self) -> (WingRunner<I2C>, [StepperPort; STEPPER_PORTS]) {
        let Self { shared, boundary } = self;
        let shared: &'static Shared = shared;
        (WingRunner { shared, boundary }, [StepperPort { shared, port: 0 }, StepperPort { shared, port: 1 }])
    }
}

impl<I2C, E> WingRunner<I2C>
where
    I2C: I2c<Error = E> + I2cBatch<Error = E> + Clone,
{
    pub async fn run(&mut self) -> ! {
        loop {
            self.service().await;
        }
    }

    async fn service(&mut self) {
        let first = self.shared.commits.receive().await;
        let dequeued = Instant::now();
        let mut pending: [Option<StepperAction>; STEPPER_PORTS] = [None; STEPPER_PORTS];
        let mut queued_us: [u32; STEPPER_PORTS] = [0; STEPPER_PORTS];
        pending[first.port] = Some(first.action);
        queued_us[first.port] = micros(dequeued.duration_since(first.enqueued));
        while let Ok(commit) = self.shared.commits.try_receive() {
            pending[commit.port] = Some(commit.action);
            queued_us[commit.port] = micros(dequeued.duration_since(commit.enqueued));
        }
        let transaction_started = Instant::now();
        let result = self.boundary.commit(pending).await;
        let transaction_us = micros(Instant::now().duration_since(transaction_started));
        for (port, action) in pending.iter().enumerate() {
            if action.is_some() {
                let outcome = result.map(|()| StepTiming {
                    queued_us: queued_us[port],
                    transaction_us,
                });
                self.shared.acks[port].signal(outcome);
            }
        }
    }
}

impl StepperPort {
    async fn commit(&mut self, action: StepperAction) -> Result<StepTiming, OutputUnavailable> {
        let ack = &self.shared.acks[self.port];
        ack.reset();
        self.shared
            .commits
            .send(Commit {
                port: self.port,
                action,
                enqueued: Instant::now(),
            })
            .await;
        ack.wait().await
    }
}

impl StepperDriver for StepperPort {
    type Error = OutputUnavailable;

    async fn set_mode(&mut self, microsteps: Microsteps) -> Result<(), Self::Error> {
        self.commit(StepperAction::SetMode(microsteps)).await.map(|_| ())
    }

    async fn step(&mut self, direction: Direction) -> Result<StepTiming, Self::Error> {
        self.commit(StepperAction::Step(direction)).await
    }

    async fn hold(&mut self, duty: Duty) -> Result<(), Self::Error> {
        self.commit(StepperAction::Hold(duty)).await.map(|_| ())
    }

    async fn release(&mut self) -> Result<(), Self::Error> {
        self.commit(StepperAction::Release).await.map(|_| ())
    }
}

impl<I2C, E> Boundary<I2C>
where
    I2C: I2c<Error = E> + I2cBatch<Error = E> + Clone,
{
    async fn connect(i2c: I2C, timeout: Duration) -> Result<Self, WingError<E>> {
        let state = with_timeout(timeout, WingState::new(i2c.clone())).await.map_err(|_| WingError::Timeout)?.map_err(WingError::Device)?;
        Ok(Self { i2c, state: Some(state), timeout })
    }

    async fn commit(&mut self, actions: [Option<StepperAction>; STEPPER_PORTS]) -> Result<(), OutputUnavailable> {
        self.reconnect().await;
        let result = {
            let Some(state) = self.state.as_mut() else {
                return Err(OutputUnavailable);
            };
            with_timeout(self.timeout, state.commit(actions)).await
        };
        if matches!(result, Ok(Ok(()))) {
            return Ok(());
        }
        self.state = None;
        Err(OutputUnavailable)
    }

    async fn reconnect(&mut self) {
        if self.state.is_some() {
            return;
        }
        self.state = match with_timeout(self.timeout, WingState::new(self.i2c.clone())).await {
            Ok(Ok(state)) => Some(state),
            Ok(Err(_)) | Err(_) => None,
        };
    }
}

impl<I2C, E> WingState<I2C>
where
    I2C: I2c<Error = E> + I2cBatch<Error = E>,
{
    async fn new(i2c: I2C) -> Result<Self, Error<E>> {
        let mut pwm = Pca9685::new(i2c, Address::from(ADDRESS))?;
        let outputs = [ChannelOnOffControl::default(); 16];
        pwm.set_prescale(PWM_PRESCALE_1_526_HZ).await?;
        pwm.enable().await?;
        pwm.set_all_channels(&outputs).await?;
        Ok(Self {
            i2c: pwm.destroy(),
            steppers: [StepperState {
                phase: 0,
                microsteps: Microsteps::Four,
                duty_percent: 0,
            }; STEPPER_PORTS],
            outputs,
        })
    }

    /// Writes what `actions` change. A failed write leaves the channels unknown, so the boundary then drops this state.
    async fn commit(&mut self, actions: [Option<StepperAction>; STEPPER_PORTS]) -> Result<(), Error<E>> {
        for (state, action) in self.steppers.iter_mut().zip(actions) {
            match action {
                Some(StepperAction::SetMode(microsteps)) => select_microsteps(state, microsteps),
                Some(StepperAction::Step(direction)) => {
                    let phase_count = microstep_count(state.microsteps) * 4;
                    state.phase = match direction {
                        Direction::Positive => state.phase.wrapping_add(1) % phase_count,
                        Direction::Negative => state.phase.wrapping_add(phase_count - 1) % phase_count,
                    };
                }
                Some(StepperAction::Hold(duty)) => state.duty_percent = duty.as_percent(),
                Some(StepperAction::Release) => state.duty_percent = 0,
                None => {}
            }
        }
        let mut desired = [ChannelOnOffControl::default(); 16];
        for (index, state) in self.steppers.into_iter().enumerate() {
            apply_stepper(&mut desired, index, state);
        }
        self.write_changed_channels(&desired).await?;
        self.outputs = desired;
        Ok(())
    }

    async fn write_changed_channels(&mut self, desired: &[ChannelOnOffControl; 16]) -> Result<(), Error<E>> {
        let mut pwm_runs = [Run::new(); 4];
        let pwm_count = self.diff_runs(&PWM_CHANNELS, desired, &mut pwm_runs);
        let mut direction_runs = [Run::new(); 4];
        let direction_count = self.diff_runs(&DIRECTION_CHANNELS, desired, &mut direction_runs);

        let mut writes: heapless::Vec<&[u8], 8> = heapless::Vec::new();
        for run in &pwm_runs[..pwm_count] {
            let _ = writes.push(run.bytes());
        }
        for run in &direction_runs[..direction_count] {
            let _ = writes.push(run.bytes());
        }
        if writes.is_empty() {
            return Ok(());
        }
        self.i2c.write_batch(ADDRESS, &writes).await.map_err(Error::I2C)
    }

    fn diff_runs(&self, candidates: &[usize], desired: &[ChannelOnOffControl; 16], runs: &mut [Run; 4]) -> usize {
        let mut count = 0;
        let mut cursor = 0;
        while cursor < candidates.len() {
            while cursor < candidates.len() && self.outputs[candidates[cursor]] == desired[candidates[cursor]] {
                cursor += 1;
            }
            if cursor == candidates.len() {
                break;
            }
            let start = candidates[cursor];
            let mut end = start;
            cursor += 1;
            while cursor < candidates.len()
                && candidates[cursor] == end + 1
                && self.outputs[candidates[cursor]] != desired[candidates[cursor]]
            {
                end = candidates[cursor];
                cursor += 1;
            }
            runs[count].encode(start, end, desired);
            count += 1;
        }
        count
    }
}

impl Run {
    const fn new() -> Self {
        Self {
            data: [0; 1 + BYTES_PER_CHANNEL * 16],
            length: 0,
        }
    }

    fn encode(&mut self, start: usize, end: usize, desired: &[ChannelOnOffControl; 16]) {
        self.data[0] = FIRST_CHANNEL_REGISTER + u8::try_from(start * BYTES_PER_CHANNEL).unwrap_or(0);
        for (offset, value) in desired[start..=end].iter().enumerate() {
            let base = 1 + offset * BYTES_PER_CHANNEL;
            encode_channel(&mut self.data[base..base + BYTES_PER_CHANNEL], *value);
        }
        self.length = 1 + (end - start + 1) * BYTES_PER_CHANNEL;
    }

    fn bytes(&self) -> &[u8] {
        &self.data[..self.length]
    }
}

/* === Public Functions === */

/* === Private Functions === */

const fn microstep_count(microsteps: Microsteps) -> u8 {
    match microsteps {
        Microsteps::Four => 4,
        Microsteps::Eight => 8,
    }
}

const fn microstep_curve(microsteps: Microsteps) -> &'static [u16] {
    match microsteps {
        Microsteps::Four => &MICROSTEP_CURVE_4,
        Microsteps::Eight => &MICROSTEP_CURVE_8,
    }
}

fn select_microsteps(state: &mut StepperState, microsteps: Microsteps) {
    if state.microsteps == microsteps {
        return;
    }
    state.phase = state.phase * microstep_count(microsteps) / microstep_count(state.microsteps);
    state.microsteps = microsteps;
}

fn encode_channel(bytes: &mut [u8], value: ChannelOnOffControl) {
    let [on_low, on_high] = value.on.to_le_bytes();
    let [off_low, off_high] = value.off.to_le_bytes();
    bytes[0] = on_low;
    bytes[1] = on_high | (FULL_ON_OFF * u8::from(value.full_on));
    bytes[2] = off_low;
    bytes[3] = off_high | (FULL_ON_OFF * u8::from(value.full_off));
}

fn apply_stepper(outputs: &mut [ChannelOnOffControl; 16], index: usize, state: StepperState) {
    if state.duty_percent == 0 {
        return;
    }
    let (first, second) = if index == 0 { (0, 1) } else { (2, 3) };
    let count = microstep_count(state.microsteps);
    let curve = microstep_curve(state.microsteps);
    let phase = state.phase % (count * 4);
    let offset = usize::from(phase % count);
    let complement = usize::from(count) - offset;
    let (a_duty, b_duty, a_positive, b_positive) = match phase / count {
        0 => (curve[complement], curve[offset], true, true),
        1 => (curve[offset], curve[complement], false, true),
        2 => (curve[complement], curve[offset], false, false),
        _ => (curve[offset], curve[complement], true, false),
    };
    apply_winding(outputs, first, a_duty, state.duty_percent, a_positive);
    apply_winding(outputs, second, b_duty, state.duty_percent, b_positive);
}

fn apply_winding(outputs: &mut [ChannelOnOffControl; 16], winding: usize, duty: u16, percent: u8, positive: bool) {
    let pins = winding_pins(winding);
    set_pwm(outputs, pins.pwm, scale_duty(duty, percent));
    set_high(outputs, if positive { pins.positive } else { pins.negative });
}

const fn winding_pins(winding: usize) -> WindingPins {
    match winding {
        0 => WindingPins { pwm: 8, positive: 10, negative: 9 },
        1 => WindingPins { pwm: 13, positive: 11, negative: 12 },
        2 => WindingPins { pwm: 2, positive: 4, negative: 3 },
        _ => WindingPins { pwm: 7, positive: 5, negative: 6 },
    }
}

fn scale_duty(duty: u16, percent: u8) -> u16 {
    let scaled = u32::from(duty) * u32::from(percent.min(100)) / 100;
    u16::try_from(scaled).unwrap_or(MAXIMUM_DUTY)
}

fn set_high(outputs: &mut [ChannelOnOffControl; 16], channel: usize) {
    outputs[channel].full_on = true;
}

fn set_pwm(outputs: &mut [ChannelOnOffControl; 16], channel: usize, duty: u16) {
    outputs[channel].off = duty;
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::RefCell;
    use core::convert::Infallible;

    use embassy_futures::block_on;
    use embassy_futures::join::{join, join3};
    use embedded_hal::i2c::{ErrorType, Operation};
    use std::boxed::Box;
    use std::rc::Rc;
    use std::vec::Vec;

    use super::*;

    #[derive(Clone)]
    struct RecordingI2c(Rc<RefCell<Vec<Vec<u8>>>>);

    impl ErrorType for RecordingI2c {
        type Error = Infallible;
    }

    impl I2c for RecordingI2c {
        fn transaction(
            &mut self, _address: u8, operations: &mut [Operation<'_>],
        ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
            for operation in operations.iter_mut() {
                if let Operation::Write(bytes) = operation {
                    self.0.borrow_mut().push(bytes.to_vec());
                }
            }
            core::future::ready(Ok(()))
        }
    }

    impl I2cBatch for RecordingI2c {
        async fn write_batch(&mut self, address: u8, writes: &[&[u8]]) -> Result<(), Self::Error> {
            for write in writes {
                self.write(address, write).await?;
            }
            Ok(())
        }
    }

    #[test]
    fn microstep_midpoint_equally() {
        let mut outputs = [ChannelOnOffControl::default(); 16];
        apply_stepper(
            &mut outputs,
            0,
            StepperState {
                phase: 4,
                microsteps: Microsteps::Eight,
                duty_percent: 100,
            },
        );
        assert_eq!(outputs[8].off, 2896);
        assert_eq!(outputs[13].off, 2896);
    }

    #[test]
    fn pending_port_commit() {
        // Two commits pending at drain time produce the exact write sequence
        // of one combined batch, and each port is acknowledged individually.
        let writes = Rc::new(RefCell::new(Vec::new()));
        let wing = Box::leak(Box::new(block_on(Wing::connect(RecordingI2c(writes.clone()))).unwrap()));
        let (mut runner, [mut port_a, mut port_b]) = wing.into_steppers();
        let prefix = writes.borrow().len();
        let (first_ack, second_ack, ()) =
            block_on(join3(port_a.hold(Duty::percent(100)), port_b.hold(Duty::percent(100)), runner.service()));
        assert_eq!(first_ack, Ok(()));
        assert_eq!(second_ack, Ok(()));
        let coalesced: Vec<Vec<u8>> = writes.borrow()[prefix..].to_vec();
        assert_ne!(coalesced, Vec::<Vec<u8>>::new());

        let expected = Rc::new(RefCell::new(Vec::new()));
        let mut boundary = block_on(Boundary::connect(RecordingI2c(expected.clone()), TRANSACTION_TIMEOUT)).unwrap();
        let expected_prefix = expected.borrow().len();
        let hold = Some(StepperAction::Hold(Duty::percent(100)));
        block_on(boundary.commit([hold, hold])).unwrap();
        assert_eq!(coalesced, expected.borrow()[expected_prefix..].to_vec());
    }

    #[test]
    fn single_port_transactions() {
        let writes = Rc::new(RefCell::new(Vec::new()));
        let wing = Box::leak(Box::new(block_on(Wing::connect(RecordingI2c(writes.clone()))).unwrap()));
        let (mut runner, [mut port_a, _port_b]) = wing.into_steppers();
        let (mode_ack, ()) = block_on(join(port_a.set_mode(Microsteps::Four), runner.service()));
        mode_ack.unwrap();
        let (hold_ack, ()) = block_on(join(port_a.hold(Duty::percent(80)), runner.service()));
        hold_ack.unwrap();

        // One full electrical cycle at Microsteps::Four is 16 microsteps.
        let transactions_per_step: Vec<usize> = (0..16u32)
            .map(|_| {
                let before = writes.borrow().len();
                let (step_ack, ()) = block_on(join(port_a.step(Direction::Positive), runner.service()));
                step_ack.unwrap();
                writes.borrow().len() - before
            })
            .collect();

        assert_eq!(transactions_per_step, [2, 2, 2, 3, 2, 2, 2, 3, 2, 2, 2, 3, 2, 2, 2, 3]);
    }

    #[derive(Clone)]
    struct LockCountingI2c {
        writes: Rc<RefCell<Vec<Vec<u8>>>>,
        acquisitions: Rc<RefCell<usize>>,
    }

    impl ErrorType for LockCountingI2c {
        type Error = Infallible;
    }

    impl I2c for LockCountingI2c {
        fn transaction(
            &mut self, _address: u8, operations: &mut [Operation<'_>],
        ) -> impl core::future::Future<Output = Result<(), Self::Error>> {
            *self.acquisitions.borrow_mut() += 1;
            for operation in operations.iter_mut() {
                if let Operation::Write(bytes) = operation {
                    self.writes.borrow_mut().push(bytes.to_vec());
                }
            }
            core::future::ready(Ok(()))
        }
    }

    impl I2cBatch for LockCountingI2c {
        fn write_batch(&mut self, _address: u8, writes: &[&[u8]]) -> impl core::future::Future<Output = Result<(), Self::Error>> {
            *self.acquisitions.borrow_mut() += 1;
            for write in writes {
                self.writes.borrow_mut().push(write.to_vec());
            }
            core::future::ready(Ok(()))
        }
    }

    #[test]
    fn steps_commit_acquisition() {
        let writes = Rc::new(RefCell::new(Vec::new()));
        let acquisitions = Rc::new(RefCell::new(0));
        let i2c = LockCountingI2c {
            writes: writes.clone(),
            acquisitions: acquisitions.clone(),
        };
        let wing = Box::leak(Box::new(block_on(Wing::connect(i2c)).unwrap()));
        let (mut runner, [mut port_a, _port_b]) = wing.into_steppers();
        let (mode_ack, ()) = block_on(join(port_a.set_mode(Microsteps::Four), runner.service()));
        mode_ack.unwrap();
        let (hold_ack, ()) = block_on(join(port_a.hold(Duty::percent(80)), runner.service()));
        hold_ack.unwrap();

        // Measure one step in isolation, past the mode/hold setup above.
        acquisitions.replace(0);
        let write_count_before = writes.borrow().len();
        let (step_ack, ()) = block_on(join(port_a.step(Direction::Positive), runner.service()));
        step_ack.unwrap();

        assert_eq!(*acquisitions.borrow(), 1);
        assert!(writes.borrow().len() - write_count_before >= 2);
    }
}
