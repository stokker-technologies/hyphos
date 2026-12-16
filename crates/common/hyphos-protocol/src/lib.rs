/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Versioned wire contract shared by Hyphos firmware and hosts.

#![cfg_attr(not(feature = "std"), no_std)]

/* === Modules === */

// Defines the request conversion macro before the modules that use it.
#[macro_use]
mod conversion;

#[cfg(feature = "std")]
pub mod call;
pub mod codec;
pub mod contract;
pub mod descriptor;
pub mod diagnostics;
pub mod error;
pub mod gateway;
pub mod gpio;
pub mod mesh;
pub mod node;
pub mod nodes;
pub mod operation;
pub mod peripheral;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod usb;
pub mod wire;

/* === Re-Exports === */

pub use error::{Error, Result};
pub use postcard_schema as schema;

#[doc(hidden)]
pub mod __private {
    pub use postcard_schema::Schema;
}

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use crate::{
        node::{AuxGpioId, RUNTIME_VERSION},
        wire::PROTOCOL_VERSION,
    };

    #[test]
    fn versions_match() {
        assert_eq!(PROTOCOL_VERSION, 23);
        let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u8>().unwrap();
        let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u8>().unwrap();
        let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u8>().unwrap();
        assert_eq!((RUNTIME_VERSION.major, RUNTIME_VERSION.minor, RUNTIME_VERSION.patch), (major, minor, patch));
    }

    #[test]
    fn firmware_versions_parse() {
        extern crate std;
        use crate::node::FirmwareVersion;
        assert_eq!(FirmwareVersion::parse("1.2.3"), FirmwareVersion::new(1, 2, 3));
        assert_eq!(FirmwareVersion::parse("0.10.255-rc.1+build"), FirmwareVersion::new(0, 10, 255));
        for bad in ["", "1", "1.2", "1.2.3.4", "1..3", "1.2.x", "256.0.0"] {
            assert!(std::panic::catch_unwind(|| FirmwareVersion::parse(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn auxiliary_gpio_bounded() {
        assert!(!AuxGpioId(0).is_valid());
        assert!(AuxGpioId(1).is_valid());
        assert!(AuxGpioId(4).is_valid());
        assert!(!AuxGpioId(5).is_valid());
    }
}
