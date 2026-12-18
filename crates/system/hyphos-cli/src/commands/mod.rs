/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// One command tree with global target-resolution flags.

/* === Modules === */

mod bench;
mod build;
mod call;
mod descriptor;
mod flash;
mod gpio;
mod gpio_pulse;
mod new;
mod nodes;
mod record;
mod restart;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use clap::{Parser, Subcommand};

// Local Imports
use crate::{boot::Target, error::Result, node_action};
use hyphos::node::NodeId;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, Parser)]
#[command(name = "hyphos", version, about = "Control a Hyphos")]
pub(crate) struct Cli {
    /// Loads environment variables from this file instead of `.env`.
    #[arg(long, global = true)]
    pub(crate) env_file: Option<std::path::PathBuf>,

    /// The attached board with this six-digit node id; the only attached board by default.
    #[arg(long, global = true, conflicts_with = "port", value_parser = parse_node_id)]
    device: Option<NodeId>,

    /// The attached board on this serial port.
    #[arg(long, global = true, conflicts_with = "device")]
    port: Option<String>,

    /// The mesh node with this six-digit id, reached through the attached gateway.
    #[arg(long, global = true, value_parser = parse_node_id)]
    node: Option<NodeId>,

    #[command(subcommand)]
    command: Command,
}

/* === Enums === */

#[derive(Debug, Subcommand)]
enum Command {
    /// Prints the node's identity, firmware version and auxiliary GPIO state.
    Status,
    /// Prints the node's identity, label and peripherals.
    Describe,
    /// Exports the node's descriptor (operations, events, schemas) as JSON.
    Descriptor(descriptor::Args),
    /// Calls an operation by its dotted identifier with a JSON request and prints the JSON response.
    Call(call::Args),
    /// Creates a firmware workspace for custom nodes, pinned to this Hyphos release.
    New(new::Args),
    /// Prints the node's uptime, request counters and journal summary.
    Diagnostics,
    /// Prints the entries the node's journal still holds.
    Events,
    /// Follows the node's journal into a new JSONL file until Ctrl-C.
    Record(record::Args),
    /// Makes the node show which board it is.
    Identify,
    /// Sets an auxiliary GPIO.
    Gpio(gpio::Args),
    /// Pulses an auxiliary GPIO and waits for the pulse to end.
    GpioPulse(gpio_pulse::Args),
    /// Restarts the node.
    Restart(restart::Args),
    /// Builds a firmware package's node binaries into UF2 images under `target/hyphos/`.
    Build(build::Args),
    /// Writes a UF2 image to an attached board over USB.
    Flash(flash::Args),
    /// Lists the nodes the attached gateway reaches over the mesh.
    Nodes,
    /// Measures an attached or mesh node.
    Bench(bench::Args),
}

/* === Traits === */

/* === Implementations === */

impl Cli {
    pub(crate) async fn run(self) -> Result<()> {
        let target = Target::new(self.device, self.port, self.node);
        match self.command {
            Command::Status => node_action::status(&target.connect().await?).await,
            Command::Describe => node_action::describe(&target.connect().await?).await,
            Command::Descriptor(args) => descriptor::run(&target.connect().await?, args).await,
            Command::Call(args) => call::run(&target.connect().await?, args).await,
            Command::New(args) => new::run(&args),
            Command::Diagnostics => node_action::diagnostics(&target.connect().await?).await,
            Command::Events => node_action::events(&target.connect().await?).await,
            Command::Record(args) => record::run(&target.connect().await?, args).await,
            Command::Identify => node_action::identify(&target.connect().await?).await,
            Command::Gpio(args) => gpio::run(&target.connect().await?, args).await,
            Command::GpioPulse(args) => gpio_pulse::run(&target.connect().await?, args).await,
            Command::Restart(args) => restart::run(&target.connect().await?, args).await,
            Command::Build(args) => build::run(&args),
            Command::Flash(args) => flash::run(&target, args).await,
            Command::Nodes => nodes::run(&target).await,
            Command::Bench(args) => bench::run(&target, args).await,
        }
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn parse_node_id(value: &str) -> std::result::Result<NodeId, &'static str> {
    match value.parse().map(NodeId) {
        Ok(id) if value.len() == 6 && id.is_device() => Ok(id),
        _ => Err("a node id has six digits, such as 273282"),
    }
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_ids_identifiers() {
        assert_eq!(parse_node_id("273282").unwrap(), NodeId(273_282));
        assert!(parse_node_id("27328").is_err());
        assert!(parse_node_id("099999").is_err());
        assert!(parse_node_id("27328x").is_err());
    }
}
