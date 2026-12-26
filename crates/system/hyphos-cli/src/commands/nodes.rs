/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// `nodes`: list nodes reachable through the addressed gateway.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::{boot::Target, error::Result, node_action};
use hyphos::GatewayNode;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

pub(crate) async fn run(target: &Target) -> Result<()> {
    if target.addresses_remote() {
        return Err(hyphos::Error::InvalidArgument("nodes lists the attached gateway's nodes; --node is not supported").into());
    }
    let nodes = GatewayNode::connect(target.selector()).await?.scan().await?;
    if nodes.is_empty() {
        println!("no reachable nodes");
        return Ok(());
    }
    for summary in &nodes {
        node_action::print_info(&summary.info);
        println!("  {}", last_seen_line(summary.silent_for_s));
    }
    Ok(())
}

/* === Private Functions === */

fn last_seen_line(silent_for_s: u16) -> String {
    format!("last_seen={silent_for_s}s ago")
}

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_seen_ago() {
        assert_eq!(last_seen_line(0), "last_seen=0s ago");
        assert_eq!(last_seen_line(14), "last_seen=14s ago");
    }
}
