/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Generic chassis services no role reimplements, and the event manager that owns the per-peer ones.

/* === Modules === */

pub mod events;
pub mod peers;
pub mod replay;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The runtime's event manager: per-caller event queues with their acknowledgements, and the nearby-peer table.
pub(crate) struct EventManager {
    pub(crate) queues: events::Events,
    pub(crate) peers: peers::Peers,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
