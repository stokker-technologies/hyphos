/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `gpio-pulse`: run a pulse on the node's local timer and wait for it to end.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::time::Duration;

// Third Party Imports
use clap::Args as ClapArgs;

// Local Imports
use crate::error::Result;
use hyphos::{NodeHandle, node::AuxGpioId};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    #[arg(value_parser = clap::value_parser!(u8).range(1..=4))]
    gpio: u8,

    #[arg(value_parser = clap::value_parser!(u32).range(1..=60_000))]
    duration_ms: u32,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) async fn run(node: &NodeHandle, args: Args) -> Result<()> {
    let invocation = node.pulse_aux_gpio(AuxGpioId(args.gpio), Duration::from_millis(u64::from(args.duration_ms))).await?;
    // Exiting releases this host's lease, which cancels running work, so wait for the pulse to end.
    let snapshot = invocation.completed().await?;
    println!("pulsed node {:06} gpio={} pulse_ms={} state={:?}", node.id().0, args.gpio, args.duration_ms, snapshot.state);
    Ok(())
}

/* === Private Functions === */

/* === Tests === */
