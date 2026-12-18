/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Command-line adapter for Hyphos.

/* === Modules === */

mod boot;
mod commands;
mod node_action;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::process::ExitCode;

// Third Party Imports
use clap::Parser;

// Local Imports
use crate::commands::Cli;
use hyphos_cli::{bootsel, error};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            if matches!(error, error::Error::Hyphos(hyphos::Error::AmbiguousDevices(_))) {
                eprintln!("hint: choose a board with --device <node id> or --port <port>");
            }
            ExitCode::from(error.exit_code())
        }
    }
}

fn run(cli: Cli) -> error::Result<()> {
    // Host warnings go to stderr; stdout carries only command output.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .with_target(false)
        .without_time()
        .init();
    boot::initialize(cli.env_file.as_deref())?;

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    runtime.block_on(cli.run())
}

/* === Tests === */
