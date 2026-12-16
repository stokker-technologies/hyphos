/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Main Rust facade for discovering and controlling Hyphos nodes.

#![cfg_attr(not(feature = "host"), no_std)]

/* === Modules === */

pub mod prelude;

#[cfg(all(feature = "host", any(test, feature = "testing")))]
pub mod testing;

#[cfg(feature = "host")]
mod error;

#[cfg(feature = "host")]
pub mod gateway;

#[cfg(feature = "host")]
pub mod journal;

#[cfg(feature = "host")]
pub mod node;

#[cfg(feature = "host")]
pub mod operations;

#[cfg(feature = "host")]
mod transport;

#[cfg(feature = "host")]
pub mod nodes;

/* === Re-Exports === */

pub use hyphos_protocol::contract;
pub use hyphos_protocol::contract::{
    Admission, Catalog, CatalogEntry, CatalogPage, Event, EventDefinition, Events, Fingerprint, Key, Lane, Metadata, Operation,
    OperationDefinition,
};
pub use hyphos_protocol::error::Error as RequestError;
pub use hyphos_protocol::gpio;
pub use hyphos_protocol::node::{AuxGpioId, AuxGpioMode};
pub use hyphos_protocol::nodes::{self as kinds, MAX_NODE_IDENTIFIER, NodeIdentifier};
pub use hyphos_protocol::wire::operation::{OperationRequest, OperationSet, RuntimeOperation};
pub use hyphos_protocol::wire::{Request, Response};

#[cfg(feature = "host")]
pub use error::{Candidate, Error, Result};

#[cfg(feature = "host")]
pub use gateway::{GatewayNode, NODE_PAGE_SIZE, NodePage, NodeTarget};

#[cfg(feature = "host")]
pub use node::{DeviceSelector, Invocation, NodeHandle, touch_bootloader};

#[cfg(feature = "host")]
pub use transport::{UsbDevice, usb_devices};

#[cfg(feature = "host")]
pub use nodes::{ConnectedNode, DiscoveredNode, discover, discover_identifier};

#[cfg(feature = "firmware")]
pub use hyphos_core::node::{Context, Handle, MAX_QUEUED, MAX_RECORDS, Node, Operations, WORKERS};

#[cfg(not(feature = "host"))]
pub use hyphos_protocol::error::Error;

pub use hyphos_protocol::node::Response as NodeResponse;
pub use hyphos_protocol::node::{
    AuxGpioAccess, AuxGpioError, Bootloader, FirmwareVersion, LeaseHolder, LeaseStatus, NodeDescription, NodeId, NodeInfo, NodeStatus,
    NodeSummary, RUNTIME_VERSION,
};
pub use hyphos_protocol::node::{InvocationId, InvocationSnapshot, InvocationState, LaneId, LaneSet};

#[cfg(feature = "firmware")]
pub use hyphos_core::{boot::BootReport, diagnostics::Diagnostics, firmware::Firmware, link, peripheral};

pub use hyphos_protocol::diagnostics::JournalEvent;

#[cfg(feature = "host")]
pub use hyphos_protocol::call::{Call, CallError};

#[cfg(feature = "firmware")]
pub use hyphos_core::node::Origin;

pub use hyphos_protocol::diagnostics::{JOURNAL_PAGE_SIZE, JournalEntry, JournalPage, JournalSummary, NodeDiagnostics, RequestDiagnostics};

pub use hyphos_protocol::node::{
    AUX_GPIO_COUNT, CancelInvocation, Describe, Identify, InvocationStatus, MAX_LANES, MAX_NODE_LABEL, NodeLabel, Poll, ReadDiagnostics,
    ReadJournal, RequestId, Restart, SessionId, Status,
};
pub use hyphos_protocol::peripheral::{MAX_PERIPHERALS, PeripheralReport, PeripheralState, PeripheralStatus};

#[cfg(feature = "host")]
pub use journal::{
    Cursor as JournalCursor, Header as JournalHeader, Kind as JournalKind, Metadata as JournalMetadata, RECORD_VERSION,
    Record as JournalRecord, SCHEMA_VERSION, event_name, now_us,
};

#[cfg(feature = "firmware")]
pub use hyphos_core::node::{StatusRow, StatusRows, StatusValue};

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

#[cfg(not(feature = "host"))]
pub type Result<T> = core::result::Result<T, Error>;

/* === Structs === */

/* === Enums === */

/* === Traits === */

/* === Implementations === */

/* === Public Functions === */

/* === Private Functions === */
