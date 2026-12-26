/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The gateway role: mesh brokerage with no role-owned request handling.

#![no_std]

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use hyphos::{FirmwareVersion, Metadata, Node};

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

pub struct Gateway;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Node for Gateway {
    type Config = ();

    type Operations = ();

    type Events = ();

    const METADATA: Metadata =
        Metadata::new(hyphos::kinds::GATEWAY, "Gateway").description("Brokers mesh traffic for a USB host.").tags(&["mesh", "usb"]);

    const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
