/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Two stepper axes on a motor wing, one lane each; every motion call is one invocation that runs until its motor settles.

#![no_std]

/* === Modules === */

pub mod contract;
mod operations;

/* === Re-Exports === */

pub use contract::{
    Configure, Limits, Mechanics, Microsteps, MoveRelative, MoveTo, MoveTogether, Power, Reached, ReadTiming, SetHome, Settings,
    StepperConfiguration, Stop, Timing,
};

/* === Imports === */

// Standard Library Imports
use core::cell::Cell;

// Third Party Imports
use embassy_futures::join::join;
use embassy_sync::{
    blocking_mutex::{Mutex as BlockingMutex, raw::NoopRawMutex},
    mutex::{Mutex, MutexGuard},
};
use embassy_time::{Duration, Instant, with_timeout};

#[cfg(target_arch = "arm")]
use hyphos::BootReport;

// Local Imports
use hyphos::{Context, FirmwareVersion, InvocationId, Lane, LaneId, LaneSet, Metadata, Node, RequestError as Error};
use hyphos_board_feather_rp2040::wings::motor;

/* === Constants === */

/// The rotator's lanes, one per axis; its operations address axes by these lane identifiers.
pub const LANES: [LaneId; 2] = [LaneId(0), LaneId(1)];

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// One axis: its motor and what the node knows of it.
pub struct Axis {
    motor: motor::Handle,
    completions: &'static motor::Completions,
    configuration: Option<StepperConfiguration>,
    homed: bool,
    position: i32,
    faulted: bool,
    // The invocation whose motor command is in flight, so its cleanup knows to stop the motor.
    active: Option<InvocationId>,
}

pub struct Rotator {
    axes: [Mutex<NoopRawMutex, Axis>; 2],
    // How punctually each axis's last completed move ran; kept outside the axis lock so a read never waits on a move.
    timings: [BlockingMutex<NoopRawMutex, Cell<Option<Timing>>>; 2],
    ready: bool,
}

/* === Enums === */

#[derive(Clone, Copy)]
pub(crate) enum Requested {
    Absolute(i32),
    Relative(i32),
}

/* === Traits === */

/* === Implementations === */

impl Axis {
    #[cfg(any(target_arch = "arm", test))]
    fn new(motor: motor::Handle, completions: &'static motor::Completions) -> Self {
        Self {
            motor,
            completions,
            configuration: None,
            homed: false,
            position: 0,
            faulted: false,
            active: None,
        }
    }

    /// Waits for the motor to settle `invocation`; a reached target answers the move's timing.
    async fn completion(&mut self, invocation: InvocationId, timeout: Duration) -> Result<Option<Timing>, Error> {
        let completion = with_timeout(timeout, async {
            loop {
                let completion = self.completions.receive().await;
                if completion.invocation == invocation {
                    break completion;
                }
            }
        })
        .await
        .map_err(|_| Error::Unavailable)?;
        self.position = completion.position_microdegrees;
        match completion.outcome {
            motor::Outcome::Homed => self.homed = true,
            motor::Outcome::Reached { .. } => return Ok(Some(completion.timing)),
            motor::Outcome::Stopped { .. } => self.homed = false,
            motor::Outcome::Failed => {
                self.homed = false;
                return Err(Error::Unavailable);
            }
        }
        Ok(None)
    }

    /// Runs one motor command as `invocation` until the motor reports it settled.
    async fn run(
        &mut self, invocation: InvocationId, timeout: Duration, command: impl FnOnce(&motor::Handle) -> Result<(), ()>,
    ) -> Result<(), Error> {
        command(&self.motor).map_err(|()| Error::Busy)?;
        self.active = Some(invocation);
        self.completion(invocation, timeout).await?;
        self.active = None;
        Ok(())
    }

    /// Stops a motor whose command was abandoned; the axis stays faulted if the stop itself fails.
    async fn settle_after_cancel(&mut self) -> Result<(), Error> {
        self.active = None;
        let already_faulted = self.faulted;
        self.faulted = true;
        let stop = InvocationId(0);
        self.motor.try_stop(stop).map_err(|_| Error::Busy)?;
        self.completion(stop, Duration::from_secs(30)).await?;
        self.faulted = already_faulted;
        Ok(())
    }

    fn validate(&self, requested: Requested, settings: Settings) -> Result<i32, Error> {
        if self.faulted {
            return Err(Error::Unavailable);
        }
        let config = self.configuration.ok_or(Error::Conflict)?;
        if !self.homed {
            return Err(Error::Conflict);
        }
        if !settings.is_valid_for(config.limits) {
            return Err(Error::InvalidInput);
        }
        match requested {
            Requested::Absolute(value) if (0..=contract::MAXIMUM_HEADING).contains(&value) => {
                Ok(motor::nearest_heading_target(self.position, value))
            }
            Requested::Absolute(_) => Err(Error::InvalidInput),
            Requested::Relative(delta) => self.position.checked_add(delta).ok_or(Error::InvalidInput),
        }
    }

    /// Starts a turn to `target` at `start` without waiting for it.
    fn start_turn(&self, invocation: InvocationId, target: i32, settings: Settings, start: Instant) -> Result<Duration, Error> {
        let config = self.configuration.ok_or(Error::Conflict)?;
        let speed = u32::from(settings.speed(config.limits)).saturating_mul(1_000_000);
        let acceleration = u32::from(settings.acceleration(config.limits)).saturating_mul(1_000_000);
        let distance = (i64::from(target) - i64::from(self.position)).unsigned_abs();
        self.motor
            .try_move(motor::Move {
                invocation,
                target_microdegrees: target,
                maximum_microdegrees_per_second: speed,
                acceleration_microdegrees_per_second_squared: acceleration,
                start,
            })
            .map_err(|_| Error::Busy)?;
        Ok(Duration::from_millis(distance * 2_000 / u64::from(speed) + 30_000))
    }
}

impl Rotator {
    #[cfg(target_arch = "arm")]
    #[must_use]
    pub fn initialize(boot: &BootReport, motors: [motor::Handle; 2], completions: [&'static motor::Completions; 2]) -> Self {
        Self::new(boot.is_ready(hyphos_board_feather_rp2040::wings::motor::METADATA.identifier), motors, completions)
    }

    #[cfg(any(target_arch = "arm", test))]
    fn new(ready: bool, motors: [motor::Handle; 2], completions: [&'static motor::Completions; 2]) -> Self {
        Self {
            axes: [Mutex::new(Axis::new(motors[0], completions[0])), Mutex::new(Axis::new(motors[1], completions[1]))],
            timings: [BlockingMutex::new(Cell::new(None)), BlockingMutex::new(Cell::new(None))],
            ready,
        }
    }

    /// The axis on `lane`; `Unavailable` without a ready motor wing.
    fn axis(&self, lane: LaneId) -> Result<&Mutex<NoopRawMutex, Axis>, Error> {
        if !self.ready {
            return Err(Error::Unavailable);
        }
        self.axes.get(usize::from(lane.0)).ok_or(Error::NotFound)
    }

    fn lane(&self, lane: LaneId) -> Result<LaneSet, Error> {
        self.axis(lane).map(|_| LaneSet::one(lane))
    }

    /// Turns one axis to an absolute or relative target, as the invocation `cx` runs.
    async fn turn(&self, cx: &Context<'_, Self>, lane: LaneId, requested: Requested, settings: Settings) -> Result<Reached, Error> {
        let mut axis = self.axis(lane)?.lock().await;
        let target = axis.validate(requested, settings)?;
        let timeout = axis.start_turn(cx.invocation(), target, settings, Instant::now())?;
        axis.active = Some(cx.invocation());
        let timing = axis.completion(cx.invocation(), timeout).await?;
        axis.active = None;
        self.record_timing(lane, timing);
        Ok(Reached { microdegrees: axis.position })
    }

    /// Returns every axis this invocation left moving to a stopped, known state.
    /// Both axes stop at once, so a slow stop on one never delays the other.
    async fn cleanup_axes(&self, cx: &Context<'_, Self>) -> Result<(), Error> {
        // The axis an abandoned command ran on is free: its call has been dropped, and its lane is still held.
        let [first, second] = self.axes.each_ref().map(|axis| axis.try_lock().ok().filter(|axis| axis.active == Some(cx.invocation())));
        let (first, second) = join(settle(first), settle(second)).await;
        first.and(second)
    }

    /// Keeps a reached move's timing for `hyphos.rotator.timing`.
    fn record_timing(&self, lane: LaneId, timing: Option<Timing>) {
        if let (Some(timing), Some(cell)) = (timing, self.timings.get(usize::from(lane.0))) {
            cell.lock(|cell| cell.set(Some(timing)));
        }
    }

    /// How punctually the axis on `lane` last reached a target.
    fn timing(&self, lane: LaneId) -> Result<Option<Timing>, Error> {
        self.axis(lane)?;
        Ok(self.timings[usize::from(lane.0)].lock(Cell::get))
    }

    async fn lock_all(&self) -> Result<[MutexGuard<'_, NoopRawMutex, Axis>; 2], Error> {
        self.axis(LANES[0])?;
        Ok([self.axes[0].lock().await, self.axes[1].lock().await])
    }
}

impl Node for Rotator {
    type Config = ();

    type Operations = (MoveTo, MoveRelative, MoveTogether, Stop, SetHome, Configure, ReadTiming);

    type Events = ();

    const METADATA: Metadata =
        Metadata::new("hyphos.rotator", "Rotator").description("Two rotational stepper axes on a motor wing.").tags(&["motion", "stepper"]);

    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));

    const LANES: &'static [Lane] = &[Lane::new("hyphos.rotator.axis_1", "Axis 1"), Lane::new("hyphos.rotator.axis_2", "Axis 2")];
}

/* === Public Functions === */

/* === Private Functions === */

/// Stops an axis an abandoned command left moving; `None` is an axis the command never touched.
async fn settle(axis: Option<MutexGuard<'_, NoopRawMutex, Axis>>) -> Result<(), Error> {
    match axis {
        Some(mut axis) => axis.settle_after_cancel().await,
        None => Ok(()),
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use hyphos::InvocationState;
    use hyphos_core::node::testing::Harness;

    struct Bench {
        harness: Harness<Rotator>,
        commands: [&'static motor::Commands; 2],
        completions: [&'static motor::Completions; 2],
    }

    fn configuration() -> StepperConfiguration {
        StepperConfiguration {
            mechanics: Mechanics {
                full_steps: 200,
                microsteps: Microsteps::Four,
                reversed: false,
            },
            limits: Limits { speed: 90, acceleration: 180 },
            power: Power { moving: 20, holding: 5 },
        }
    }

    fn bench_with(ready: bool) -> Bench {
        let commands = [(); 2].map(|()| &*std::boxed::Box::leak(std::boxed::Box::new(motor::Commands::new())));
        let completions = [(); 2].map(|()| &*std::boxed::Box::leak(std::boxed::Box::new(motor::Completions::new())));
        let rotator = Rotator::new(ready, [motor::Handle::new(commands[0]), motor::Handle::new(commands[1])], completions);
        Bench {
            harness: Harness::new(rotator),
            commands,
            completions,
        }
    }

    fn homed(bench: &Bench) {
        for axis in &bench.harness.node().axes {
            let mut axis = axis.try_lock().unwrap();
            axis.configuration = Some(configuration());
            axis.homed = true;
        }
    }

    fn complete(bench: &Bench, axis: usize, invocation: InvocationId, outcome: motor::Outcome, position: i32) {
        bench.completions[axis]
            .try_send(motor::Completion {
                invocation,
                outcome,
                position_microdegrees: position,
                timing: Timing::default(),
            })
            .unwrap();
    }

    fn move_to(lane: LaneId, microdegrees: i32) -> MoveTo {
        MoveTo {
            lane,
            microdegrees,
            settings: Settings::default(),
        }
    }

    #[test]
    fn catalog_lists_operations() {
        // Hosts address the rotator's operations by these dotted names.
        assert_eq!(Rotator::METADATA.identifier, "hyphos.rotator");
        let names: [&str; 7] = core::array::from_fn(|index| Rotator::CATALOG.operations[index].metadata.identifier);
        assert_eq!(
            names,
            [
                "hyphos.rotator.move_to",
                "hyphos.rotator.move_relative",
                "hyphos.rotator.move_together",
                "hyphos.rotator.stop",
                "hyphos.rotator.set_home",
                "hyphos.rotator.configure",
                "hyphos.rotator.timing",
            ]
        );
        assert_eq!(Rotator::CATALOG.events, &[]);
        assert_eq!(Rotator::LANES.len(), LANES.len());
    }

    #[test]
    fn move_runs_until_settled() {
        let mut bench = bench_with(true);
        homed(&bench);
        let id = bench.harness.call::<MoveTo>(&move_to(LANES[0], 90_000_000)).unwrap();
        assert!(matches!(bench.commands[0].try_receive(), Ok(motor::Command::Move(_))));
        assert_eq!(bench.harness.status(id).state, InvocationState::Active);
        // A second move on the same axis waits for the lane; the other axis moves at once.
        let queued = bench.harness.call::<MoveTo>(&move_to(LANES[0], 0)).unwrap();
        let other = bench.harness.call::<MoveTo>(&move_to(LANES[1], 0)).unwrap();
        assert!(bench.commands[0].try_receive().is_err());
        assert!(matches!(bench.commands[1].try_receive(), Ok(motor::Command::Move(_))));

        complete(&bench, 0, id, motor::Outcome::Reached { requested_microdegrees: 90_000_000 }, 90_000_000);
        bench.harness.spin();
        // The move answers where the axis settled, and the axis keeps the move's timing for `hyphos.rotator.timing`.
        let status = bench.harness.status(id);
        assert_eq!(status.state, InvocationState::Completed);
        assert_eq!(hyphos::contract::decode_payload::<Reached>(&status.response.unwrap()), Ok(Reached { microdegrees: 90_000_000 }));
        let timing = bench.harness.call::<ReadTiming>(&ReadTiming { lane: LANES[0] }).unwrap();
        let timing = bench.harness.status(timing).response.unwrap();
        assert_eq!(hyphos::contract::decode_payload::<Option<Timing>>(&timing), Ok(Some(Timing::default())));
        assert!(matches!(bench.commands[0].try_receive(), Ok(motor::Command::Move(_))));
        assert_eq!(bench.harness.status(queued).state, InvocationState::Active);
        assert_eq!(bench.harness.status(other).state, InvocationState::Active);
    }

    #[test]
    fn cancellation_stops_motor() {
        for failed_stop in [false, true] {
            let mut bench = bench_with(true);
            homed(&bench);
            let id = bench.harness.call::<MoveTo>(&move_to(LANES[0], 90_000_000)).unwrap();
            assert!(matches!(bench.commands[0].try_receive(), Ok(motor::Command::Move(_))));
            // Cancelling drops the move and stops the motor; the invocation settles once the motor confirms.
            assert_eq!(bench.harness.cancel(id).unwrap().state, InvocationState::Active);
            assert!(matches!(bench.commands[0].try_receive(), Ok(motor::Command::Stop { invocation: InvocationId(0) })));
            complete(
                &bench,
                0,
                InvocationId(0),
                if failed_stop { motor::Outcome::Failed } else { motor::Outcome::Stopped { interrupted: Some(id) } },
                45_000_000,
            );
            bench.harness.spin();
            let status = bench.harness.status(id);
            assert_eq!(status.state, InvocationState::Stopped);
            assert_eq!(status.cleanup_error, failed_stop.then_some(Error::Unavailable));
            let axis = bench.harness.node().axes[0].try_lock().unwrap();
            assert!(!axis.homed);
            assert_eq!(axis.faulted, failed_stop);
            assert_eq!(axis.active, None);
        }
    }

    #[test]
    fn cancellation_stops_both_axes_at_once() {
        let mut bench = bench_with(true);
        homed(&bench);
        let moves = [move_to(LANES[0], 90_000_000), move_to(LANES[1], 180_000_000)].into_iter().collect();
        let id = bench.harness.call::<MoveTogether>(&MoveTogether { moves }).unwrap();
        for commands in bench.commands {
            assert!(matches!(commands.try_receive(), Ok(motor::Command::Move(_))));
        }
        // Both motors are told to stop before either confirms, so one slow stop never holds up the other.
        assert_eq!(bench.harness.cancel(id).unwrap().state, InvocationState::Active);
        for commands in bench.commands {
            assert!(matches!(commands.try_receive(), Ok(motor::Command::Stop { invocation: InvocationId(0) })));
        }
        complete(&bench, 1, InvocationId(0), motor::Outcome::Stopped { interrupted: Some(id) }, 0);
        bench.harness.spin();
        assert_eq!(bench.harness.status(id).state, InvocationState::Active);
        complete(&bench, 0, InvocationId(0), motor::Outcome::Stopped { interrupted: Some(id) }, 0);
        bench.harness.spin();
        assert_eq!(bench.harness.status(id).state, InvocationState::Stopped);
    }

    #[test]
    fn together_moves_both_axes() {
        let mut bench = bench_with(true);
        homed(&bench);
        let moves = [move_to(LANES[0], 90_000_000), move_to(LANES[1], 180_000_000)].into_iter().collect();
        let id = bench.harness.call::<MoveTogether>(&MoveTogether { moves }).unwrap();
        // One invocation drives both motors from one start instant and completes once both settle.
        let starts = bench.commands.map(|commands| match commands.try_receive() {
            Ok(motor::Command::Move(movement)) => movement.start,
            _ => panic!("both axes move"),
        });
        assert_eq!(starts[0], starts[1]);
        complete(&bench, 0, id, motor::Outcome::Reached { requested_microdegrees: 90_000_000 }, 90_000_000);
        bench.harness.spin();
        assert_eq!(bench.harness.status(id).state, InvocationState::Active);
        complete(&bench, 1, id, motor::Outcome::Reached { requested_microdegrees: 180_000_000 }, 180_000_000);
        bench.harness.spin();
        assert_eq!(bench.harness.status(id).state, InvocationState::Completed);
        let same = [move_to(LANES[0], 0), move_to(LANES[0], 0)].into_iter().collect();
        assert_eq!(bench.harness.call::<MoveTogether>(&MoveTogether { moves: same }), Err(Error::InvalidInput));
    }

    #[test]
    fn stop_cancels_lane() {
        let mut bench = bench_with(true);
        homed(&bench);
        let id = bench.harness.call::<MoveTo>(&move_to(LANES[1], 90_000_000)).unwrap();
        assert!(matches!(bench.commands[1].try_receive(), Ok(motor::Command::Move(_))));
        let stop = bench.harness.call::<Stop>(&Stop { lane: LANES[1] }).unwrap();
        assert!(matches!(bench.commands[1].try_receive(), Ok(motor::Command::Stop { invocation: InvocationId(0) })));
        complete(&bench, 1, InvocationId(0), motor::Outcome::Stopped { interrupted: Some(id) }, 0);
        bench.harness.spin();
        assert_eq!(bench.harness.status(id).state, InvocationState::Stopped);
        // With the lane idle, the stop commands the motor itself and completes when it confirms.
        assert!(matches!(bench.commands[1].try_receive(), Ok(motor::Command::Stop { invocation }) if invocation == stop));
        complete(&bench, 1, stop, motor::Outcome::Stopped { interrupted: None }, 0);
        bench.harness.spin();
        assert_eq!(bench.harness.status(stop).state, InvocationState::Completed);
    }

    #[test]
    fn refuses_invalid_moves() {
        let mut bench = bench_with(true);
        // Unconfigured, then unhomed, then out-of-range targets all fail on the first poll without commanding the motor.
        let id = bench.harness.call::<MoveTo>(&move_to(LANES[0], 0)).unwrap();
        assert_eq!(bench.harness.status(id).error, Some(Error::Conflict));
        homed(&bench);
        let id = bench.harness.call::<MoveTo>(&move_to(LANES[0], 360_000_000)).unwrap();
        assert_eq!(bench.harness.status(id).error, Some(Error::InvalidInput));
        assert!(bench.commands[0].try_receive().is_err());
        assert_eq!(bench.harness.call::<MoveTo>(&move_to(LaneId(2), 0)), Err(Error::NotFound));
        let mut unready = bench_with(false);
        assert_eq!(unready.harness.call::<Stop>(&Stop { lane: LANES[0] }), Err(Error::Unavailable));
    }
}
