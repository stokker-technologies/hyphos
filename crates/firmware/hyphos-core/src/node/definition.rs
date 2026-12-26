/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The node contract: a node's metadata, its operations and events, and the handlers that serve them.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::future::Future;

// Third Party Imports

// Local Imports
use super::{context::Context, lease::LeaseEnd, storage::Document};
use crate::ui::RoundTripStats;
use hyphos_protocol::{
    contract::{Catalog, Events, Lane, Metadata, Operation, OperationDefinition, Payload, decode_payload, encode_payload},
    error::Error,
    node::{FirmwareVersion, LaneSet, LeaseHolder, MAX_LANES, MAX_NODE_LABEL},
    nodes, wire,
};

/* === Constants === */

pub const MAX_STATUS_ROWS: usize = 6;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatusRow {
    pub label: &'static str,

    pub value: StatusValue,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StatusRows {
    rows: heapless::Vec<StatusRow, MAX_STATUS_ROWS>,
}

/* === Enums === */

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StatusValue {
    Count(u32),

    Ratio(u16, u16),

    RoundTrip(RoundTripStats),

    Text(&'static str),
}

/* === Traits === */

/// A node: its metadata, lanes, the operations it serves and the events it emits.
///
/// The runtime holds the node for the life of the firmware and calls every handler through `&self`, because
/// invocations on different lanes run at once; state a handler changes lives behind a lock, usually one per lane.
///
/// ```ignore
/// impl Node for Lamp {
///     type Config = ();
///     type Operations = (Blink, SetLevel);
///     type Events = ();
///
///     const METADATA: Metadata = Metadata::new("acme.lamp", "Lamp");
///     const VERSION: FirmwareVersion = FirmwareVersion::parse(env!("CARGO_PKG_VERSION"));
///     const LANES: &'static [Lane] = &[Lane::new("acme.lamp.led", "LED")];
/// }
///
/// impl Handle<Blink> for Lamp {
///     fn lanes(&self, _request: &BlinkRequest) -> Result<LaneSet, RequestError> {
///         Ok(LaneSet::one(LaneId(0)))
///     }
///
///     async fn call(&self, cx: &Context<'_, Self>, request: BlinkRequest) -> Result<(), RequestError> { .. }
/// }
/// ```
pub trait Node: Sized + 'static {
    type Config: Document;

    /// The operations this node serves, in identifier order from `OPERATION_BASE`; the node implements
    /// [`Handle`] for each.
    type Operations: Operations<Self>;

    /// The events this node emits, in kind order from `OPERATION_BASE`.
    type Events: Events;

    /// The node's dotted identifier, such as `acme.greenhouse`, with its label, description and tags.
    const METADATA: Metadata;

    /// The firmware's own version, reported as `NodeInfo::firmware` beside the Hyphos runtime version; usually
    /// `FirmwareVersion::parse(env!("CARGO_PKG_VERSION"))` in the crate that defines the node.
    const VERSION: FirmwareVersion;

    /// The node's serial lanes; [`LaneId`](hyphos_protocol::node::LaneId) `n` names entry `n`.
    const LANES: &'static [Lane] = &[];

    /// Derived from the items above; a malformed node fails the build wherever the runtime evaluates it.
    const CATALOG: Catalog = {
        assert!(nodes::is_node_identifier(Self::METADATA.identifier), "a node identifier is a dotted lowercase label of at most 24 bytes");
        assert!(Self::METADATA.label.len() <= MAX_NODE_LABEL, "a node label is at most 24 bytes");
        assert!(Self::LANES.len() <= MAX_LANES, "a node declares at most MAX_LANES lanes");
        let catalog = Catalog {
            operations: <Self::Operations as Operations<Self>>::DEFINITIONS,
            events: <Self::Events as Events>::DEFINITIONS,
        };
        assert!(catalog.fits(), "a node's operations and events each have unique identifiers and fit the identifier range");
        catalog
    };

    fn before_request(&self, _request: &mut wire::Request) -> Result<(), Error> {
        Ok(())
    }

    fn after_response(&self, _response: &mut wire::Response) {}

    fn restore(&self, _config: &Self::Config) {}

    fn tick(&self) {}

    /// Runs when a caller takes the node's lease, before its first write; an error refuses that write and
    /// ends the lease at once.
    fn initialize(&self, _holder: LeaseHolder) -> impl Future<Output = Result<(), Error>> {
        core::future::ready(Ok(()))
    }

    /// Runs exactly once after every attempted [`Node::initialize`], however the lease ended, once all the
    /// work started under it has been cancelled and cleaned up.
    fn finalize(&self, _end: LeaseEnd) -> impl Future<Output = ()> {
        core::future::ready(())
    }

    fn status(&self, _out: &mut StatusRows) {}
}

/// How a node serves operation `O`.
///
/// Every call is one invocation, and the [`Handle::call`] future is its work. The runtime polls it once when the
/// call arrives: a call that completes then answers with its response, any other answers with its running
/// invocation. Invocations holding a common lane run one at a time, in priority order.
pub trait Handle<O: Operation>: Node {
    /// The lanes a call holds while it runs; the default holds none.
    ///
    /// # Errors
    ///
    /// Refuses the call before it starts, for example for a lane the node does not have.
    fn lanes(&self, _request: &O::Request) -> Result<LaneSet, Error> {
        Ok(LaneSet::EMPTY)
    }

    fn call(&self, cx: &Context<'_, Self>, request: O::Request) -> impl Future<Output = Result<O::Response, Error>>;

    /// Runs after a call that failed, timed out or was cancelled, once its future is dropped, to return the
    /// hardware it drove to a safe state.
    fn cleanup(&self, _cx: &Context<'_, Self>) -> impl Future<Output = Result<(), Error>> {
        core::future::ready(Ok(()))
    }
}

/// A tuple of operations a node serves, in identifier order: `(A, B, ..)`.
pub trait Operations<N: Node> {
    const DEFINITIONS: &'static [OperationDefinition];

    /// Decodes the body for operation `index` and asks the node which lanes the call holds.
    ///
    /// # Errors
    ///
    /// An undecodable body, an unknown operation, or the node's refusal.
    fn lanes(node: &N, index: u8, payload: &[u8]) -> Result<LaneSet, Error>;

    /// Decodes the body for operation `index`, runs the node's handler and encodes its response.
    fn run(node: &N, cx: &Context<'_, N>, index: u8, payload: &[u8]) -> impl Future<Output = Result<Payload, Error>>;

    /// Runs the cleanup of operation `index`.
    fn cleanup(node: &N, cx: &Context<'_, N>, index: u8) -> impl Future<Output = Result<(), Error>>;
}

/* === Implementations === */

impl StatusRows {
    #[must_use]
    pub const fn new() -> Self {
        Self { rows: heapless::Vec::new() }
    }

    pub fn push(&mut self, label: &'static str, value: StatusValue) {
        let _ = self.rows.push(StatusRow { label, value });
    }

    #[must_use]
    pub fn rows(&self) -> &[StatusRow] {
        &self.rows
    }
}

impl<N: Node> Operations<N> for () {
    const DEFINITIONS: &'static [OperationDefinition] = &[];

    fn lanes(_node: &N, _index: u8, _payload: &[u8]) -> Result<LaneSet, Error> {
        Err(Error::UnknownOperation)
    }

    fn run(_node: &N, _cx: &Context<'_, N>, _index: u8, _payload: &[u8]) -> impl Future<Output = Result<Payload, Error>> {
        core::future::ready(Err(Error::UnknownOperation))
    }

    fn cleanup(_node: &N, _cx: &Context<'_, N>, _index: u8) -> impl Future<Output = Result<(), Error>> {
        core::future::ready(Ok(()))
    }
}

macro_rules! operations {
    ($($operation:ident),+) => {
        impl<N: Node $(+ Handle<$operation>)+, $($operation: Operation),+> Operations<N> for ($($operation,)+) {
            const DEFINITIONS: &'static [OperationDefinition] = &[$($operation::DEFINITION),+];

            fn lanes(node: &N, index: u8, payload: &[u8]) -> Result<LaneSet, Error> {
                let mut remaining = index;
                $(
                    if remaining == 0 {
                        return lanes::<N, $operation>(node, payload);
                    }
                    remaining -= 1;
                )+
                let _ = remaining;
                Err(Error::UnknownOperation)
            }

            async fn run(node: &N, cx: &Context<'_, N>, index: u8, payload: &[u8]) -> Result<Payload, Error> {
                let mut remaining = index;
                $(
                    if remaining == 0 {
                        return run::<N, $operation>(node, cx, payload).await;
                    }
                    remaining -= 1;
                )+
                let _ = remaining;
                Err(Error::UnknownOperation)
            }

            async fn cleanup(node: &N, cx: &Context<'_, N>, index: u8) -> Result<(), Error> {
                let mut remaining = index;
                $(
                    if remaining == 0 {
                        return <N as Handle<$operation>>::cleanup(node, cx).await;
                    }
                    remaining -= 1;
                )+
                let _ = remaining;
                Ok(())
            }
        }
    };
}

operations!(A);
operations!(A, B);
operations!(A, B, C);
operations!(A, B, C, D);
operations!(A, B, C, D, E);
operations!(A, B, C, D, E, F);
operations!(A, B, C, D, E, F, G);
operations!(A, B, C, D, E, F, G, H);
operations!(A, B, C, D, E, F, G, H, I);
operations!(A, B, C, D, E, F, G, H, I, J);
operations!(A, B, C, D, E, F, G, H, I, J, K);
operations!(A, B, C, D, E, F, G, H, I, J, K, L);
operations!(A, B, C, D, E, F, G, H, I, J, K, L, M);
operations!(A, B, C, D, E, F, G, H, I, J, K, L, M, O);
operations!(A, B, C, D, E, F, G, H, I, J, K, L, M, O, P);
operations!(A, B, C, D, E, F, G, H, I, J, K, L, M, O, P, Q);

/* === Public Functions === */

/* === Private Functions === */

fn lanes<N: Handle<O>, O: Operation>(node: &N, payload: &[u8]) -> Result<LaneSet, Error> {
    let lanes = node.lanes(&decode_payload::<O::Request>(payload)?)?;
    if lanes.0 & !LaneSet::all(N::LANES.len()).0 != 0 {
        return Err(Error::NotFound);
    }
    Ok(lanes)
}

async fn run<N: Handle<O>, O: Operation>(node: &N, cx: &Context<'_, N>, payload: &[u8]) -> Result<Payload, Error> {
    let request = decode_payload::<O::Request>(payload)?;
    let response = node.call(cx, request).await?;
    encode_payload(&response)
}

/* === Tests === */
