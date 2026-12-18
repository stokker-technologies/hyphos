/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The link manager: the one owner of every link a node talks through.
//
// It reads requests from the USB host and the radio, routes each one, and delivers every response and event. A
// request for this node goes to the runtime's operation manager; on a routing node (a gateway is just a node with more
// than one link) a USB request for another node goes out over the radio instead, through a priority queue with retries,
// and its answer comes straight back to USB. The runtime sees only requests addressed to it and hands back only
// responses: two one-way typed channels, `RuntimeHandle::submit` in and `RuntimeHandle::next_outbound` out.

/* === Modules === */

mod radio;
pub mod retry;
mod routes;

/* === Re-Exports === */

pub use radio::Routes;
pub use routes::{
    DISCOVERY_COLLECTION_WINDOW_MS, DiscoveryOutcome, Error as RoutingError, FailureOutcome, GatewayCore, InvocationCache,
    MAX_MANAGED_NODES, MAX_QUEUED_REQUESTS, MAX_TRACKED_INVOCATIONS, NodeRecord, Priority, ScheduledRequest,
};

/* === Imports === */

// Standard Library Imports

// Third Party Imports
use embassy_futures::join::join4;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex,
    channel::{Channel, TrySendError},
};

// Local Imports
use self::radio::{Radio, respond};
use super::{
    Link,
    usb::{FrameRead, FrameWrite, Received, UsbLink},
};
use crate::node::{LinkEvent, Node, Origin, Outbound, RuntimeHandle, Submission};
use hyphos_protocol::{
    codec::RequestFrame,
    node::NodeId,
    wire::{PROTOCOL_VERSION, Request, RequestEnvelope, Response, ResponseEnvelope},
};

/* === Constants === */

/// USB requests waiting for the radio loop to queue them: as many as the host keeps in flight.
const ROUTED_BACKLOG: usize = 16;

/// USB responses held while the host is not reading; the oldest is dropped beyond this.
const USB_BACKLOG: usize = 8;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// Owns the node's links: the USB host link and, when the board has one, the radio.
///
/// It runs from a `&'static mut` (a `StaticCell` on firmware) so its queues and routing state stay out of the task's
/// future.
pub struct LinkManager<UR, UW, L> {
    usb: Option<UsbLink<UR, UW>>,
    radio: Option<L>,
    routes: Option<&'static mut Routes>,
    routed: Channel<CriticalSectionRawMutex, RequestEnvelope, ROUTED_BACKLOG>,
    responses: Channel<CriticalSectionRawMutex, ResponseEnvelope, USB_BACKLOG>,
    replies: Channel<CriticalSectionRawMutex, Outbound, 1>,
}

/// The channels the manager's loops share, all inside its one task.
struct Ports<'a, R: Node + 'static> {
    node: RuntimeHandle<R>,

    /// USB requests waiting for the radio; `None` on a node that routes nothing.
    routed: Option<&'a Channel<CriticalSectionRawMutex, RequestEnvelope, ROUTED_BACKLOG>>,

    /// Responses waiting for the USB host.
    usb: &'a Channel<CriticalSectionRawMutex, ResponseEnvelope, USB_BACKLOG>,

    /// The runtime's answer to the radio request being served.
    replies: &'a Channel<CriticalSectionRawMutex, Outbound, 1>,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<UR, UW, L> LinkManager<UR, UW, L>
where
    UR: FrameRead,
    UW: FrameWrite,
    L: Link,
{
    /// A manager for the USB host link and an optional radio; it serves requests for this node only.
    pub const fn new(usb: UsbLink<UR, UW>, radio: Option<L>) -> Self {
        Self {
            usb: Some(usb),
            radio,
            routes: None,
            routed: Channel::new(),
            responses: Channel::new(),
            replies: Channel::new(),
        }
    }

    /// Also routes USB requests for other nodes over the radio, discovers peers and lists them (`gateway.nodes`).
    #[must_use]
    pub const fn routing(mut self, routes: &'static mut Routes) -> Self {
        self.routes = Some(routes);
        self
    }

    /// Moves every request and response for the life of the firmware.
    ///
    /// # Panics
    ///
    /// When run a second time.
    pub async fn run<R: Node + 'static>(&'static mut self, node: RuntimeHandle<R>) -> ! {
        let Self {
            usb,
            radio,
            routes,
            routed,
            responses,
            replies,
        } = self;
        let usb = usb.take().expect("the link manager runs once");
        let radio = radio.take();
        let routes = if radio.is_some() { routes.take() } else { None };
        if routes.is_some() {
            node.set_routing();
        }
        let ports = Ports {
            node,
            routed: routes.is_some().then_some(&*routed),
            usb: &*responses,
            replies: &*replies,
        };
        let (mut receiver, mut sender) = usb.split();
        let radio = async {
            match (radio, routes) {
                (Some(link), Some(routes)) => Radio::new(link, routes).run(ports, routed).await,
                (Some(link), None) => respond(link, ports).await,
                (None, _) => core::future::pending::<()>().await,
            }
        };
        let receive = async {
            loop {
                match receiver.receive().await {
                    Received::Frame(RequestFrame::Request(envelope)) => ports.accept_usb(envelope).await,
                    // The Frozen Header Still Names The Request, So The Host Gets An Answer Instead Of A Timeout.
                    Received::Frame(RequestFrame::Rejected { header, error }) => node.reject(Origin::Usb, header.request_id, error).await,
                    Received::Disconnected => node.observe(LinkEvent::UsbDisconnected).await,
                }
            }
        };
        let deliver = async {
            loop {
                let outbound = node.next_outbound().await;
                match outbound.origin {
                    Origin::Usb => ports.queue_usb(ResponseEnvelope {
                        version: PROTOCOL_VERSION,
                        request_id: outbound.request_id,
                        response: outbound.response,
                    }),
                    Origin::Lora { .. } => replies.send(outbound).await,
                }
            }
        };
        let write = async {
            loop {
                sender.send(&responses.receive().await).await;
            }
        };
        join4(radio, receive, deliver, write).await;
        unreachable!("the link manager's loops never return")
    }
}

impl<R: Node + 'static> Ports<'_, R> {
    /// Routes one USB request: to the runtime when it is for this node, to the radio queue otherwise.
    async fn accept_usb(&self, envelope: RequestEnvelope) {
        let node_id = self.node.node_id();
        let remote = envelope.destination != node_id && envelope.destination != NodeId::BROADCAST;
        if let Some(routed) = self.routed
            && (remote || matches!(envelope.request, Request::Gateway(_)))
        {
            self.node
                .observe(LinkEvent::Routed {
                    request_id: envelope.request_id,
                    destination: envelope.destination,
                })
                .await;
            let request_id = envelope.request_id;
            if let Err(TrySendError::Full(_)) = routed.try_send(envelope) {
                self.reply(request_id, hyphos_protocol::error::Error::Busy.into()).await;
            }
            return;
        }
        self.node
            .submit(Submission {
                origin: Origin::Usb,
                version: envelope.version,
                request_id: envelope.request_id,
                destination: envelope.destination,
                request: envelope.request,
            })
            .await;
    }

    /// Answers a routed USB request.
    async fn reply(&self, request_id: hyphos_protocol::node::RequestId, response: Response) {
        let succeeded = response.is_success();
        self.queue_usb(ResponseEnvelope {
            version: PROTOCOL_VERSION,
            request_id,
            response,
        });
        self.node.observe(LinkEvent::RouteCompleted { request_id, succeeded }).await;
    }

    /// Queues a USB response, dropping the oldest while the host is not reading.
    fn queue_usb(&self, response: ResponseEnvelope) {
        if let Err(TrySendError::Full(response)) = self.usb.try_send(response) {
            defmt::warn!("USB response backlog full; dropping oldest queued response");
            let _ = self.usb.try_receive();
            let _ = self.usb.try_send(response);
        }
    }
}

impl<R: Node + 'static> Clone for Ports<'_, R> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<R: Node + 'static> Copy for Ports<'_, R> {}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */
