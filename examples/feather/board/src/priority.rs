/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Two task priorities on core 0. The node runtime (radio, USB and routing) runs on an interrupt executor that preempts
// thread mode, and the status screen runs in thread mode below it. A band redraw is long synchronous work: at the low
// priority it only runs while the node is idle, and a radio or USB wake-up interrupts it mid-draw.
//
// Only the screen's snapshot watch and the shared buses cross the two executors, and both use critical-section
// mutexes. The node runtime's own state stays on the interrupt executor.

#![expect(unsafe_code, reason = "an interrupt executor is driven from its interrupt handler")]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_executor::{InterruptExecutor, SendSpawner, Spawner};
use embassy_rp::interrupt;
use embassy_rp::interrupt::{InterruptExt, Priority};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};

// Local Imports
use crate::Display;
use hyphos_core::ui::Receiver;

/* === Constants === */

static NODE_EXECUTOR: InterruptExecutor = InterruptExecutor::new();
static SCREEN: Signal<CriticalSectionRawMutex, (Display, Receiver)> = Signal::new();

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Display {
    /// Hands the screen to the thread-mode executor, where `serve_screen` runs it below the node.
    pub fn hand_over(self, snapshots: Receiver) {
        SCREEN.signal((self, snapshots));
    }
}

/* === Public Functions === */

/// Starts the node's interrupt executor above thread mode and returns its spawner. Call it once, from `main`.
pub fn start_node_executor() -> SendSpawner {
    interrupt::SWI_IRQ_1.set_priority(Priority::P2);
    NODE_EXECUTOR.start(interrupt::SWI_IRQ_1)
}

/// The spawner of the executor running the calling task, so a task on the node executor can start the board's tasks
/// there. Await it only from an Embassy task.
pub async fn current_spawner() -> Spawner {
    // SAFETY: the future is awaited inside an Embassy task, so its context comes from an Embassy executor.
    unsafe { Spawner::for_current_executor() }.await
}

/// Runs the screen the node hands over in thread mode. A node without a screen never hands one over.
pub async fn serve_screen(spawner: Spawner) {
    let (display, snapshots) = SCREEN.wait().await;
    display.spawn(spawner, snapshots);
}

/* === Private Functions === */

#[interrupt]
unsafe fn SWI_IRQ_1() {
    // SAFETY: this interrupt is reserved for the node executor, which `start_node_executor` bound to it.
    unsafe { NODE_EXECUTOR.on_interrupt() }
}

/* === Tests === */
