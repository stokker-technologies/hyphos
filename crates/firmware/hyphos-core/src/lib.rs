/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Node chassis shared by every Hyphos firmware binary.

#![cfg_attr(not(feature = "std"), no_std)]

/* === Modules === */

pub mod boot;
pub mod diagnostics;
pub mod error;
pub mod firmware;
pub mod identity;
pub mod journal;
pub mod link;
pub mod node;
pub mod peripheral;
pub mod platform;
#[cfg(all(feature = "simulator", unix))]
pub mod simulator;
pub mod ui;

/* === Re-Exports === */

pub use error::{Error, Result};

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

#[cfg(test)]
mod testing {
    use hyphos_protocol::{
        contract::{OPERATION_BASE, Operation, OperationCall},
        testing::motion,
        wire::Request,
    };

    /// A motion operation addressed in rotator order.
    pub(crate) fn motion_request<O: Operation>(request: &O::Request) -> Request {
        let index = motion::OPERATIONS.iter().position(|definition| definition.key == O::DEFINITION.key).unwrap();
        Request::Operation(OperationCall::new::<O>(OPERATION_BASE + u8::try_from(index).unwrap(), request).unwrap())
    }
}

/* === Tests === */
