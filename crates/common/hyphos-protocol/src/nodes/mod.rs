/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Node identifiers: the dotted metadata identifier a firmware binary reports. What a node can do comes from its catalog.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/// The longest node identifier.
pub const MAX_NODE_IDENTIFIER: usize = 24;

/// The gateway binary: a USB coordinator that forwards operations to mesh nodes.
pub const GATEWAY: &str = "hyphos.gateway";

/* === Macros === */

/* === Type Aliases === */

pub type NodeIdentifier = heapless::String<MAX_NODE_IDENTIFIER>;

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/// Whether `identifier` is a dotted node identifier such as `acme.greenhouse`, of at most [`MAX_NODE_IDENTIFIER`] bytes.
#[must_use]
pub const fn is_node_identifier(identifier: &str) -> bool {
    crate::contract::is_dotted_id(identifier, MAX_NODE_IDENTIFIER)
}

/// A node identifier; `None` unless [`is_node_identifier`] accepts it.
#[must_use]
pub fn node_identifier(identifier: &str) -> Option<NodeIdentifier> {
    if is_node_identifier(identifier) { NodeIdentifier::try_from(identifier).ok() } else { None }
}

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_identifiers_dotted() {
        for identifier in [GATEWAY, "hyphos.rotator", "acme.greenhouse"] {
            assert_eq!(node_identifier(identifier).as_deref(), Some(identifier));
        }
        assert_eq!(node_identifier("Rotator"), None);
        assert_eq!(node_identifier("rotator"), None);
        assert_eq!(node_identifier("acme.a_very_long_node_kind"), None);
    }
}
