/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `call`: invoke any operation a node serves by its dotted identifier, with a JSON request.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use clap::Args as ClapArgs;

// Local Imports
use crate::error::Result;
use hyphos::NodeHandle;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Debug, ClapArgs)]
pub(crate) struct Args {
    /// The operation's dotted identifier, such as `acme.lamp.blink`; `descriptor` lists them.
    operation: String,

    /// The request as JSON, shaped by the operation's request schema; `null` when omitted.
    // `Value` also converts from a plain string, which clap would pick over parsing it.
    #[arg(default_value = "null", value_parser = parse_json)]
    request: serde_json::Value,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/// Waits for the invocation to complete and prints its response as JSON.
pub(crate) async fn run(node: &NodeHandle, args: Args) -> Result<()> {
    let response = node.operation(&args.operation, &args.request).await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

/* === Private Functions === */

fn parse_json(text: &str) -> serde_json::Result<serde_json::Value> {
    serde_json::from_str(text)
}

/* === Tests === */
