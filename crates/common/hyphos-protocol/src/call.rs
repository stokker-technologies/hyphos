/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Typed host-side request dispatch.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt;

// Third Party Imports

// Local Imports
use crate::{
    contract::CatalogPage,
    diagnostics::{JournalPage, NodeDiagnostics},
    error::Error,
    gateway::{self, NodePage},
    node::{self, InvocationSnapshot, LeaseStatus, NodeDescription, NodeStatus},
    wire,
};

/* === Constants === */

/* === Macros === */

macro_rules! call {
    ($request:ty => $output:ty, $pattern:pat => $extract:expr) => {
        impl Call for $request {
            type Output = $output;

            fn decode(response: wire::Response) -> Result<Self::Output, CallError> {
                match response {
                    $pattern => Ok($extract),
                    wire::Response::Error(error) => Err(CallError::Rejected(error)),
                    _ => Err(CallError::UnexpectedResponse),
                }
            }
        }
    };
}

call!(node::Describe => NodeDescription,
    wire::Response::Node(node::Response::Description(description)) => description);

call!(node::Status => NodeStatus,
    wire::Response::Node(node::Response::Status(status)) => status);

call!(node::Identify => (),
    wire::Response::Node(node::Response::Identified) => ());

call!(node::ReadDiagnostics => NodeDiagnostics,
    wire::Response::Node(node::Response::Diagnostics(diagnostics)) => diagnostics);

call!(node::ReadJournal => JournalPage,
    wire::Response::Node(node::Response::Journal(page)) => page);

call!(node::CancelInvocation => InvocationSnapshot,
    wire::Response::Node(node::Response::InvocationCancelled(snapshot)) => snapshot);

call!(node::InvocationStatus => InvocationSnapshot,
    wire::Response::Node(node::Response::InvocationStatus(snapshot)) => snapshot);

call!(node::Restart => (),
    wire::Response::Node(node::Response::RestartScheduled { .. }) => ());

call!(node::Poll => (),
    wire::Response::Node(node::Response::Polled) => ());

call!(gateway::Nodes => NodePage,
    wire::Response::Gateway(gateway::Response::Nodes(page)) => page);

call!(node::Catalog => CatalogPage,
    wire::Response::Node(node::Response::Catalog(page)) => page);

call!(node::ReadLease => LeaseStatus,
    wire::Response::Node(node::Response::Lease(status)) => status);

call!(node::AcquireLease => LeaseStatus,
    wire::Response::Node(node::Response::Lease(status)) => status);

call!(node::ReleaseLease => (),
    wire::Response::Node(node::Response::LeaseReleased) => ());

call!(node::ReadPeripheral => crate::peripheral::PeripheralReport,
    wire::Response::Node(node::Response::Peripheral(report)) => report);

call!(node::ReadDescriptor => crate::descriptor::DescriptorChunk,
    wire::Response::Node(node::Response::Descriptor(chunk)) => chunk);

/* === Type Aliases === */

/* === Structs === */

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallError {
    Rejected(Error),

    UnexpectedResponse,
}

/* === Traits === */

pub trait Call: Into<wire::Request> {
    type Output;

    fn decode(response: wire::Response) -> Result<Self::Output, CallError>;
}

/* === Implementations === */

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(error) => write!(formatter, "request rejected: {error:?}"),
            Self::UnexpectedResponse => formatter.write_str("response payload does not match the request"),
        }
    }
}

impl std::error::Error for CallError {}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_extracts_output() {
        let response = wire::Response::Node(node::Response::Catalog(CatalogPage::default()));
        assert_eq!(node::Catalog::decode(response), Ok(CatalogPage::default()));
    }

    #[test]
    fn decode_maps_errors() {
        let response = wire::Response::Error(Error::Busy);
        assert_eq!(node::Describe::decode(response), Err(CallError::Rejected(Error::Busy)));
    }

    #[test]
    fn decode_rejects_shapes() {
        let response = wire::Response::Node(node::Response::Identified);
        assert_eq!(node::Describe::decode(response), Err(CallError::UnexpectedResponse));
    }
}
