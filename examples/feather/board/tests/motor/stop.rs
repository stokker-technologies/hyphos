/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Verify A Stop Interrupts A Move Whose Steps Run Late.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::cell::Cell;
use core::convert::Infallible;
use std::boxed::Box;
use std::rc::Rc;
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

// Third Party Imports
use embassy_futures::select::{Either, select};
use embassy_time::{Duration, Instant, MockDriver};

// Local Imports
use hyphos_board_feather_rp2040::wings::motor::*;
use hyphos_protocol::node::InvocationId;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A driver whose every step outlasts the step period, and whose second step coincides with a stop request.
struct LateDriver {
    handle: Handle,
    steps: Rc<Cell<u32>>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl StepperDriver for LateDriver {
    type Error = Infallible;

    fn set_mode(&mut self, _microsteps: Microsteps) -> impl core::future::Future<Output = Result<(), Self::Error>> {
        core::future::ready(Ok(()))
    }

    fn step(&mut self, _direction: Direction) -> impl core::future::Future<Output = Result<StepTiming, Self::Error>> {
        self.steps.set(self.steps.get() + 1);
        MockDriver::get().advance(Duration::from_millis(50));
        if self.steps.get() == 2 {
            self.handle.try_stop(InvocationId(9)).unwrap();
        }
        core::future::ready(Ok(StepTiming::default()))
    }

    fn hold(&mut self, _duty: Duty) -> impl core::future::Future<Output = Result<(), Self::Error>> {
        core::future::ready(Ok(()))
    }

    fn release(&mut self) -> impl core::future::Future<Output = Result<(), Self::Error>> {
        core::future::ready(Ok(()))
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[test]
fn stop_interrupts_late_steps() {
    let _clock = super::clock();
    let commands: &'static Commands = Box::leak(Box::new(Commands::new()));
    let completions: &'static Completions = Box::leak(Box::new(Completions::new()));
    let handle = Handle::new(commands);
    let steps = Rc::new(Cell::new(0));
    let config = Config {
        mechanics: Mechanics {
            full_steps: 8,
            microsteps: Microsteps::Four,
            reversed: false,
        },
        power: Power { moving: 80, holding: 20 },
    };
    let driver = LateDriver { handle, steps: steps.clone() };
    let mut stepper = Stepper::new(driver, config, commands.receiver(), completions.sender());
    let script = async {
        handle
            .try_move(Move {
                invocation: InvocationId(2),
                target_microdegrees: 270_000_000,
                maximum_microdegrees_per_second: 3_600_000_000,
                acceleration_microdegrees_per_second_squared: 3_600_000_000,
                start: Instant::now(),
            })
            .unwrap();
        completions.receive().await
    };
    let mut running = pin!(select(stepper.run(), script));
    let stopped = loop {
        match running.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(Either::Second(completion)) => break completion,
            Poll::Ready(Either::First(never)) => match never {},
            Poll::Pending => MockDriver::get().advance(Duration::from_micros(20)),
        }
    };
    // Every step runs late, yet the stop lands on the very next step instead of after the move's 24.
    assert_eq!(stopped.invocation, InvocationId(9));
    assert_eq!(stopped.outcome, Outcome::Stopped { interrupted: Some(InvocationId(2)) });
    assert_eq!(steps.get(), 2);
}
