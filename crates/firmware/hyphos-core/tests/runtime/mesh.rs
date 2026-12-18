/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Exercise The Firmware Coordinator With Deterministic Multi-Node Packet Arrivals.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    convert::Infallible,
    future::Future,
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

// Third Party Imports
use embassy_futures::{
    join::join,
    select::{Either, select},
};
use embassy_time::{Duration, Instant, MockDriver, Timer};

// Local Imports
use hyphos_core::{
    boot::BootReport,
    firmware::Firmware,
    identity::Identity,
    link::{
        Link, LinkError, LinkManager,
        airtime::DutyCycle,
        manager::{Routes, retry::INTERACTIVE},
        simulated::{Air, Arrival, SimulatedLink},
        usb::{self, UsbLink, pipe::Host},
    },
    node::{
        Node, Runtime,
        lease::{Admission as LeaseAdmission, Lease},
        services::replay::{Cache, Lookup},
        storage::{Document, Storage},
        testing::clock,
    },
    platform::{Platform, led},
};
use hyphos_protocol::{
    contract::{Admission, Metadata, OPERATION_BASE, OperationCall, decode_payload},
    error::Error,
    gateway, gpio,
    mesh::{Envelope, Message},
    node::{self, AuxGpioAccess, AuxGpioMode, FirmwareVersion, NodeDescription, NodeId, NodeInfo, RUNTIME_VERSION, RequestId, SessionId},
    nodes,
    wire::{PROTOCOL_VERSION, Request, RequestEnvelope, Response},
};

/* === Constants === */

const GATEWAY: NodeId = NodeId(100_000);
const SESSION: SessionId = SessionId(7);

/// The airtime of the largest frame, and of a short request, at SF7 and 250 kHz.
const LARGEST_AIRTIME: Duration = Duration::from_millis(83);
const REQUEST_AIRTIME: Duration = Duration::from_millis(30);

/// The host gives up on a routed request after this long, and keeps this many in flight.
const HOST_TIMEOUT: Duration = Duration::from_secs(20);
const HOST_IN_FLIGHT: u32 = 16;

/// More answers of the largest size than a leaf may send before it has to wait for airtime.
const DRAINING_CALLS: u32 = 60;

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

struct Gateway;
struct NoStorage;
struct Board;

struct Leaf {
    id: NodeId,
    lease: Lease,
    replay: Cache<6>,
    writes: usize,
}

/// The simulated link in a 10% band, like the radio.
struct Metered {
    link: SimulatedLink,
    duty: DutyCycle,
}

/// A leaf in the same band, full at boot: once its airtime is spent it holds each answer until it may transmit, and
/// hears nothing meanwhile.
struct BusyLeaf {
    leaf: Leaf,
    duty: DutyCycle,
    deaf_until: Instant,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Link for Metered {
    const MTU: usize = SimulatedLink::MTU;

    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        Timer::after(self.duty.ready_in(Instant::now(), REQUEST_AIRTIME) + REQUEST_AIRTIME).await;
        self.duty.spend(Instant::now(), REQUEST_AIRTIME);
        self.link.send(frame).await
    }

    async fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LinkError> {
        self.link.receive(buffer, timeout).await
    }

    fn ready_in(&self, _: usize) -> Duration {
        self.duty.ready_in(Instant::now(), LARGEST_AIRTIME)
    }

    fn longest_send(&self, _: usize) -> Duration {
        self.duty.longest_wait(LARGEST_AIRTIME) + LARGEST_AIRTIME
    }
}

impl BusyLeaf {
    fn new(id: u32) -> Self {
        Self {
            leaf: Leaf::new(id),
            duty: DutyCycle::new(100),
            deaf_until: Instant::from_ticks(0),
        }
    }

    /// Answers with a frame of the largest size, once the leaf may transmit one.
    fn hear(&mut self, request: &Envelope, arrivals: &mut VecDeque<Arrival>) {
        let now = Instant::now();
        if now < self.deaf_until {
            return;
        }
        let delay = self.duty.ready_in(now, LARGEST_AIRTIME) + LARGEST_AIRTIME;
        self.deaf_until = now + delay;
        self.duty.spend(self.deaf_until, LARGEST_AIRTIME);
        arrivals.push_back(Arrival::packet(delay.as_millis(), &self.leaf.response(request)));
    }
}

impl Leaf {
    fn new(id: u32) -> Self {
        Self {
            id: NodeId(id),
            lease: Lease::new(),
            replay: Cache::new(),
            writes: 0,
        }
    }

    fn response(&mut self, packet: &Envelope) -> Envelope {
        let Message::Request { request, .. } = &packet.message else { unreachable!() };
        let write = is_gpio_write(request);
        let caller = node::LeaseHolder::Gateway {
            node: packet.source,
            session: packet.session,
        };
        let admitted = self.lease.admit(caller, write).map(|admission| {
            let now_ms = Instant::now().as_millis();
            match admission {
                LeaseAdmission::Acquire | LeaseAdmission::Takeover => self.lease.start(caller, now_ms),
                LeaseAdmission::Held => self.lease.renew(now_ms),
                LeaseAdmission::Open => {}
            }
        });
        let response = if let Err(error) = admitted {
            error.into()
        } else if packet.destination != NodeId::BROADCAST {
            match self.replay.lookup(packet.source, packet.session, packet.request_id, request) {
                Lookup::Replay(response) => response.clone(),
                Lookup::Conflict => Error::DuplicateRequestConflict.into(),
                Lookup::Miss => {
                    let response = self.execute(request);
                    self.replay.insert(packet.source, packet.session, packet.request_id, request.clone(), response.clone());
                    response
                }
            }
        } else {
            self.execute(request)
        };
        Envelope {
            version: PROTOCOL_VERSION,
            source: self.id,
            session: SessionId(9),
            destination: packet.source,
            request_id: packet.request_id,
            message: Message::Response { response, event: None },
        }
    }

    fn execute(&mut self, request: &Request) -> Response {
        match request {
            Request::Node(node::Request::Describe(_)) => node::Response::Description(NodeDescription {
                info: NodeInfo {
                    identifier: nodes::node_identifier("hyphos.sidecar").unwrap(),
                    id: self.id,
                    firmware: RUNTIME_VERSION,
                },
                label: "Sidecar".try_into().unwrap(),
                peripherals: heapless::Vec::new(),
                operations: hyphos_protocol::operation::OperationSet::EMPTY,
            })
            .into(),
            Request::Node(node::Request::Status(_)) => node::Response::Status(node::NodeStatus {
                info: NodeInfo {
                    identifier: nodes::node_identifier("hyphos.sidecar").unwrap(),
                    id: self.id,
                    firmware: RUNTIME_VERSION,
                },
                auxiliary_gpio: [AuxGpioMode::HighImpedance; 4],
                auxiliary_gpio_access: [AuxGpioAccess::PushPull; 4],
            })
            .into(),
            Request::Operation(call) if call.operation == GPIO_CONFIGURE => {
                self.writes += 1;
                node::InvocationSnapshot::completed(
                    node::InvocationId(1),
                    GPIO_CONFIGURE,
                    &decode_payload::<gpio::Configure>(&call.payload).unwrap(),
                )
                .unwrap()
                .into()
            }
            // An Operation Only This Leaf Serves: The Gateway Has Never Heard Of It.
            Request::Operation(call) if call.operation == RELAY_TOGGLE => {
                Response::from(node::InvocationSnapshot::active(node::InvocationId(42), RELAY_TOGGLE, node::LaneSet::one(node::LaneId(3))))
            }
            _ => Error::Unsupported.into(),
        }
    }
}

impl Node for Gateway {
    type Config = ();
    type Operations = ();
    type Events = ();
    const METADATA: Metadata = Metadata::new(nodes::GATEWAY, "Gateway");

    const VERSION: FirmwareVersion = FirmwareVersion::new(1, 0, 0);
}

impl Storage for NoStorage {
    type Error = Infallible;
    fn load<D: Document>(&mut self) -> Result<Option<D>, Self::Error> {
        Ok(None)
    }
    fn store<D: Document>(&mut self, _: D) -> Result<bool, Self::Error> {
        unreachable!("this node has no configuration")
    }
}
impl Platform for Board {
    fn auxiliary_gpio_access(&self) -> [AuxGpioAccess; 4] {
        [AuxGpioAccess::NotAllocated; 4]
    }
    fn auxiliary_gpio_modes(&self) -> [AuxGpioMode; 4] {
        [AuxGpioMode::HighImpedance; 4]
    }
    fn restart(&mut self, _: Option<node::Bootloader>) {
        unreachable!()
    }
    fn led(&self) -> led::Handle {
        static SIGNALS: led::Signals = led::Signals::new();
        SIGNALS.split().0
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn drive<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        MockDriver::get().advance(Duration::from_millis(1));
    }
}

fn packet(source: NodeId, request_id: RequestId) -> Envelope {
    Envelope {
        version: PROTOCOL_VERSION,
        source,
        session: SESSION,
        destination: GATEWAY,
        request_id,
        message: Message::Response {
            response: node::Response::Polled.into(),
            event: None,
        },
    }
}

const GPIO_CONFIGURE: u8 = OPERATION_BASE;
const RELAY_TOGGLE: u8 = 0x47;

fn relay_toggle() -> Request {
    Request::Operation(OperationCall {
        operation: RELAY_TOGGLE,
        check: 0x5A,
        admission: Admission { priority: 128 },
        payload: heapless::Vec::from_slice(&[1, 2, 3]).unwrap(),
    })
}

fn gpio_write() -> Request {
    let request = gpio::Configure {
        gpio: node::AuxGpioId(1),
        mode: AuxGpioMode::DriveLow,
    };
    OperationCall::new::<gpio::Configure>(GPIO_CONFIGURE, &request).unwrap().into()
}

fn is_gpio_write(request: &Request) -> bool {
    matches!(request, Request::Operation(call) if call.operation == GPIO_CONFIGURE)
}

fn usb_request(host: &Host, id: u32, destination: NodeId, request: Request) {
    host.request(&RequestEnvelope {
        version: PROTOCOL_VERSION,
        request_id: RequestId(id),
        destination,
        request,
    });
}

async fn usb(host: &Host, id: u32, destination: NodeId, request: Request) -> Response {
    usb_request(host, id, destination, request);
    let reply = host.response().await;
    assert_eq!(reply.request_id, RequestId(id));
    reply.response
}

/// A gateway: the runtime, and a routing link manager over a USB pipe and the simulated radio.
fn gateway(link: impl Link + 'static) -> (impl Future<Output = ()>, Host) {
    let runtime = Runtime::compose(Identity { node: GATEWAY, session: SESSION }, NoStorage, Board, BootReport::default(), Gateway);
    let (host, reader, writer) = usb::pipe();
    let links = LinkManager::new(UsbLink::new(reader, writer), Some(link)).routing(Box::leak(Box::new(Routes::new())));
    let firmware = Firmware::new(Box::leak(Box::new(runtime)), Box::leak(Box::new(links)));
    (
        async move {
            firmware.run().await;
        },
        host,
    )
}

/// A 10% duty cycle with no airtime left.
fn spent() -> DutyCycle {
    let mut duty = DutyCycle::new(100);
    duty.spend(Instant::now(), Duration::from_secs(60));
    duty
}

fn is_status(request: &Envelope) -> bool {
    matches!(
        request.message,
        Message::Request {
            request: Request::Node(node::Request::Status(_)),
            ..
        }
    )
}

fn is_answer(response: &Response) -> bool {
    matches!(response, Response::Node(node::Response::Status(_)))
}

/* === Tests === */

#[test]
fn busy_node_answers_every_call() {
    let _clock = clock();
    let mut leaf = BusyLeaf::new(100_001);
    let air = Air::new(move |request, arrivals| {
        if request.destination == NodeId::BROADCAST {
            arrivals.push_back(Arrival::packet(20, &leaf.leaf.response(request)));
        } else {
            leaf.hear(request, arrivals);
        }
    });
    let (background, host) = gateway(Metered {
        link: SimulatedLink::new(air.clone()),
        duty: DutyCycle::new(100),
    });
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(1_000)).await;
            let before = air.borrow().sent.len();
            for id in 1..=DRAINING_CALLS {
                assert!(is_answer(&usb(&host, id, NodeId(100_001), node::Status.into()).await), "call {id}");
            }
            let requests = air.borrow().sent[before..].iter().filter(|(_, sent)| is_status(sent)).count();
            // Only the first answer the node holds is asked for again.
            assert!(requests <= DRAINING_CALLS as usize + 2, "{requests} requests for {DRAINING_CALLS} calls");
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn lost_frame_retried_quickly() {
    let _clock = clock();
    let losing = Rc::new(Cell::new(0_u32));
    let lost = losing.clone();
    let mut leaf = BusyLeaf::new(100_001);
    let air = Air::new(move |request, arrivals| {
        if request.destination == NodeId::BROADCAST {
            arrivals.push_back(Arrival::packet(20, &leaf.leaf.response(request)));
        } else if lost.get() > 0 {
            lost.set(lost.get() - 1);
        } else {
            leaf.hear(request, arrivals);
        }
    });
    let (background, host) = gateway(Metered {
        link: SimulatedLink::new(air),
        duty: DutyCycle::new(100),
    });
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(1_000)).await;
            // A node that just held its answers, then rested, is asked again as soon as one that never did.
            for calls in [1, DRAINING_CALLS] {
                for id in 1..=calls {
                    assert!(is_answer(&usb(&host, id, NodeId(100_001), node::Status.into()).await), "call {id}");
                }
                Timer::after(Duration::from_millis(2_500)).await;
                for lost in [1, 2] {
                    losing.set(lost);
                    let started = Instant::now();
                    assert!(is_answer(&usb(&host, 1, NodeId(100_001), node::Status.into()).await));
                    assert!(started.elapsed() < Duration::from_millis(200 + 250 * u64::from(lost)), "{:?}", started.elapsed());
                    Timer::after(Duration::from_millis(2_500)).await;
                }
            }
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn dead_node_refuses_before_host_timeout() {
    let _clock = clock();
    let alive = Rc::new(Cell::new(true));
    let answering = alive.clone();
    let mut dying = Leaf::new(100_001);
    let mut healthy = Leaf::new(100_002);
    let air = Air::new(move |request, arrivals| {
        if request.destination == NodeId::BROADCAST {
            arrivals.push_back(Arrival::packet(20, &dying.response(request)));
            arrivals.push_back(Arrival::packet(60, &healthy.response(request)));
        } else if request.destination == dying.id && answering.get() {
            arrivals.push_back(Arrival::packet(40, &dying.response(request)));
        } else if request.destination == healthy.id {
            arrivals.push_back(Arrival::packet(40, &healthy.response(request)));
        }
    });
    let (background, host) = gateway(Metered {
        link: SimulatedLink::new(air),
        duty: spent(),
    });
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(2_000)).await;
            // It dies while healthy, so nothing has marked it yet.
            assert!(is_answer(&usb(&host, 1, NodeId(100_001), node::Status.into()).await));
            alive.set(false);
            let started = Instant::now();
            for id in 1..=HOST_IN_FLIGHT {
                usb_request(&host, id, NodeId(100_001), node::Status.into());
            }
            for _ in 0..HOST_IN_FLIGHT {
                assert_eq!(host.response().await.response, Error::Unavailable.into());
            }
            assert!(started.elapsed() < HOST_TIMEOUT, "{:?}", started.elapsed());
            // Once it has missed an exchange, it holds up another node for one short refusal at most.
            let started = Instant::now();
            usb_request(&host, 1, NodeId(100_001), node::Status.into());
            usb_request(&host, 2, NodeId(100_002), node::Status.into());
            for _ in 0..2 {
                let reply = host.response().await;
                assert_eq!(is_answer(&reply.response), reply.request_id == RequestId(2), "{reply:?}");
            }
            assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn recovered_node_regains_long_window() {
    let _clock = clock();
    let alive = Rc::new(Cell::new(true));
    let heard = alive.clone();
    let mut leaf = BusyLeaf::new(100_001);
    let air = Air::new(move |request, arrivals| {
        if request.destination == NodeId::BROADCAST {
            arrivals.push_back(Arrival::packet(20, &leaf.leaf.response(request)));
        } else if heard.get() {
            leaf.hear(request, arrivals);
        }
    });
    let (background, host) = gateway(Metered {
        link: SimulatedLink::new(air),
        duty: DutyCycle::new(100),
    });
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(1_000)).await;
            for id in 1..=DRAINING_CALLS {
                assert!(is_answer(&usb(&host, id, NodeId(100_001), node::Status.into()).await), "call {id}");
            }
            alive.set(false);
            assert_eq!(usb(&host, 1, NodeId(100_001), node::Status.into()).await, Error::Unavailable.into());
            alive.set(true);
            // It had time to earn airtime, so it answers within the short window, then spends what it earned.
            for id in 1..=DRAINING_CALLS {
                assert!(is_answer(&usb(&host, id, NodeId(100_001), node::Status.into()).await), "call {id}");
            }
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn exchange_survives_corruption() {
    let _clock = clock();
    let mut leaves = [Leaf::new(100_001), Leaf::new(100_002), Leaf::new(100_003)];
    let air = Rc::new(RefCell::new(Air {
        sent: Vec::new(),
        arrivals: VecDeque::new(),
        script: Box::new(move |request, arrivals| {
            for (index, leaf) in leaves.iter_mut().enumerate() {
                if request.destination != leaf.id && request.destination != NodeId::BROADCAST {
                    continue;
                }
                if request.destination != NodeId::BROADCAST {
                    arrivals.push_back(Arrival::corrupt(5));
                }
                let delay = if request.destination == NodeId::BROADCAST { 20 + u64::try_from(index).unwrap() * 25 } else { 10 };
                arrivals.push_back(Arrival::packet(delay, &leaf.response(request)));
            }
        }),
    }));
    let (background, host) = gateway(SimulatedLink::new(air));
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(660)).await;
            for id in [NodeId(100_001), NodeId(100_002), NodeId(100_003)] {
                let response = usb(&host, 1, id, node::Describe.into()).await;
                assert!(matches!(response, Response::Node(node::Response::Description(description)) if description.info.id == id));
            }
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn exchange_survives_foreign_request() {
    let _clock = clock();
    // A request this firmware cannot serve, overheard from another wire version: the gateway reads it as a rejected
    // frame, which must not end the exchange or the discovery window it lands in.
    let foreign = Envelope {
        version: PROTOCOL_VERSION.wrapping_add(1),
        source: NodeId(200_000),
        session: SESSION,
        destination: NodeId(200_001),
        request_id: RequestId(1),
        message: Message::Request {
            acknowledged_session: SessionId::UNKNOWN,
            acknowledged_event: node::EventId(0),
            request: node::Describe.into(),
        },
    };
    let mut leaves = [Leaf::new(100_001), Leaf::new(100_002)];
    let air = Rc::new(RefCell::new(Air {
        sent: Vec::new(),
        arrivals: VecDeque::new(),
        script: Box::new(move |request, arrivals| {
            arrivals.push_back(Arrival::packet(5, &foreign));
            for (index, leaf) in leaves.iter_mut().enumerate() {
                if request.destination == leaf.id || request.destination == NodeId::BROADCAST {
                    arrivals.push_back(Arrival::packet(20 + u64::try_from(index).unwrap() * 25, &leaf.response(request)));
                }
            }
        }),
    }));
    let (background, host) = gateway(SimulatedLink::new(air));
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(660)).await;
            for id in [NodeId(100_001), NodeId(100_002)] {
                assert!(matches!(usb(&host, 1, id, node::Status.into()).await, Response::Node(node::Response::Status(_))));
            }
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn mesh_backpressure() {
    let _clock = clock();
    let mut leaves = [Leaf::new(100_001), Leaf::new(100_002), Leaf::new(100_003)];
    let air = Rc::new(RefCell::new(Air {
        sent: Vec::new(),
        arrivals: VecDeque::new(),
        script: Box::new(move |request, arrivals| {
            for (index, leaf) in leaves.iter_mut().enumerate() {
                if request.destination != leaf.id && request.destination != NodeId::BROADCAST {
                    continue;
                }
                let delay = if request.destination == NodeId::BROADCAST { 20 + u64::try_from(index).unwrap() * 25 } else { 10 };
                arrivals.push_back(Arrival::packet(delay, &leaf.response(request)));
            }
        }),
    }));
    let (background, host) = gateway(SimulatedLink::new(air));
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(660)).await;
            // Routed requests queue in the link manager's priority queue, with no per-node credits.
            for index in 0..9 {
                usb_request(&host, 100 + index, NodeId(100_001 + index % 3), node::Describe.into());
            }
            let mut completed = Vec::new();
            let mut busy = Vec::new();
            for _ in 0..9 {
                let response = host.response().await;
                match response.response {
                    Response::Error(Error::Busy) => busy.push(response.request_id),
                    Response::Node(node::Response::Description(description)) => {
                        assert_eq!(description.info.id, NodeId(100_001 + (response.request_id.0 - 100) % 3));
                        completed.push(response.request_id);
                    }
                    other => panic!("unexpected response: {other:?}"),
                }
            }
            completed.sort_by_key(|id| id.0);
            assert_eq!(completed, (100..109).map(RequestId).collect::<Vec<_>>());
            assert!(busy.is_empty(), "{busy:?}");
            let response = usb(&host, 109, NodeId(100_003), node::Describe.into()).await;
            assert!(matches!(response, Response::Node(node::Response::Description(description)) if description.info.id == NodeId(100_003)));
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn mesh_scales() {
    let _clock = clock();
    for leaf_count in [1, 2, 3, 7, 16] {
        let leaves = Rc::new(RefCell::new((1..=leaf_count).map(|id| Leaf::new(100_000 + id)).collect::<Vec<_>>()));
        let endpoints = leaves.clone();
        let air = Rc::new(RefCell::new(Air {
            sent: Vec::new(),
            arrivals: VecDeque::new(),
            script: Box::new(move |request, arrivals| {
                for (index, leaf) in endpoints.borrow_mut().iter_mut().enumerate() {
                    if request.destination == leaf.id || request.destination == NodeId::BROADCAST {
                        let delay = if request.destination == NodeId::BROADCAST { 20 + u64::try_from(index).unwrap() * 25 } else { 10 };
                        let drop_reply =
                            leaf.writes == 0 && matches!(&request.message, Message::Request { request, .. } if is_gpio_write(request));
                        let response = leaf.response(request);
                        if !drop_reply {
                            arrivals.push_back(Arrival::packet(delay, &response));
                        }
                    }
                }
            }),
        }));
        let link = SimulatedLink::new(air.clone());
        let (background, host) = gateway(link);
        drive(async {
            let workflow = async {
                Timer::after(Duration::from_millis(660)).await;
                let mut after = None;
                let mut ids = Vec::new();
                loop {
                    let Response::Gateway(gateway::Response::Nodes(page)) = usb(&host, 1, GATEWAY, gateway::Nodes { after }.into()).await
                    else {
                        panic!("roster failed")
                    };
                    ids.extend(page.nodes.iter().map(|summary| summary.info.id));
                    after = page.next_after;
                    if after.is_none() {
                        break;
                    }
                }
                assert_eq!(ids, (0..=leaf_count).map(|id| NodeId(100_000 + id)).collect::<Vec<_>>());
                for id in ids.into_iter().filter(|id| *id != GATEWAY) {
                    let response = usb(&host, 2, id, node::Describe.into()).await;
                    assert!(
                        matches!(&response, Response::Node(node::Response::Description(description)) if description.info.id == id),
                        "node {id:?}: {response:?}; air={:?}",
                        air.borrow().sent
                    );
                    let response = usb(&host, 3, id, gpio_write()).await;
                    assert!(matches!(response, Response::Operation(_)), "{response:?}");
                }
            };
            assert!(matches!(select(background, workflow).await, Either::Second(())));
        });
        assert!(leaves.borrow().iter().all(|leaf| leaf.writes == 1));
        let air = air.borrow();
        for leaf in leaves.borrow().iter() {
            let requests = air.sent.iter().map(|(_, request)| request).filter(|request| request.destination == leaf.id).collect::<Vec<_>>();
            assert!(requests.windows(2).all(|pair| pair[1].request_id.0 > pair[0].request_id.0 || pair[1] == pair[0]));
            let writes = requests
                .iter()
                .filter(|packet| matches!(&packet.message, Message::Request { request, .. } if is_gpio_write(request)))
                .count();
            assert_eq!(writes, 2, "a lost reply must retry the original admission");
        }
        println!("{} total nodes: roster, addressing, writes and request IDs passed", leaf_count + 1);
    }
}

#[test]
fn discovery_survives_corruption() {
    let _clock = clock();
    for leaf_count in [2, 3, 7, 16] {
        let mut leaves = (1..=leaf_count).map(|id| Leaf::new(100_000 + id)).collect::<Vec<_>>();
        let air = Rc::new(RefCell::new(Air {
            sent: Vec::new(),
            arrivals: VecDeque::new(),
            script: Box::new(move |request, arrivals| {
                if request.destination == NodeId::BROADCAST {
                    arrivals.push_back(Arrival::corrupt(5));
                    for (index, leaf) in leaves.iter_mut().enumerate() {
                        arrivals.push_back(Arrival::packet(20 + u64::try_from(index).unwrap() * 25, &leaf.response(request)));
                    }
                }
            }),
        }));
        let (background, host) = gateway(SimulatedLink::new(air));
        drive(async {
            let workflow = async {
                Timer::after(Duration::from_millis(660)).await;
                let mut after = None;
                let mut count = 0;
                loop {
                    let Response::Gateway(gateway::Response::Nodes(page)) = usb(&host, 1, GATEWAY, gateway::Nodes { after }.into()).await
                    else {
                        panic!("roster failed")
                    };
                    count += page.nodes.len();
                    after = page.next_after;
                    if after.is_none() {
                        break;
                    }
                }
                assert_eq!(count, usize::try_from(leaf_count).unwrap() + 1, "a corrupt frame must not discard later replies");
            };
            assert!(matches!(select(background, workflow).await, Either::Second(())));
        });
    }
}

#[test]
fn sweep_lets_host_through() {
    // A sweep collects answers for 650 ms. A host call goes out once the nodes have answered, and not before: until then
    // a node waits to answer and hears nothing.
    let _clock = clock();
    let mut leaves = [(Leaf::new(100_001), 20), (Leaf::new(100_002), 400)];
    let air = Air::new(move |request, arrivals| {
        for (leaf, sweep_delay) in &mut leaves {
            if request.destination == NodeId::BROADCAST {
                arrivals.push_back(Arrival::packet(*sweep_delay, &leaf.response(request)));
            } else if request.destination == leaf.id {
                arrivals.push_back(Arrival::packet(10, &leaf.response(request)));
            }
        }
    });
    let (background, host) = gateway(SimulatedLink::new(air.clone()));
    let sweeps = |air: &RefCell<Air>| {
        air.borrow().sent.iter().filter(|(_, packet)| packet.destination == NodeId::BROADCAST).map(|(at, _)| *at).collect::<Vec<_>>()
    };
    drive(async {
        let workflow = async {
            for (id, answers_after) in [(NodeId(100_001), 400), (NodeId(100_002), 400)] {
                let seen = sweeps(&air).len().max(1);
                while sweeps(&air).len() == seen || sweeps(&air).is_empty() {
                    Timer::after(Duration::from_millis(1)).await;
                }
                let sweep = *sweeps(&air).last().unwrap();
                Timer::at(sweep + Duration::from_millis(100)).await;
                assert!(matches!(usb(&host, 1, id, node::Status.into()).await, Response::Node(node::Response::Status(_))));
                let answered = sweep.elapsed().as_millis();
                assert!((answers_after..answers_after + 100).contains(&answered), "node {id:?} answered {answered} ms into the sweep");
            }
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn exchange_deadline_authoritative() {
    let _clock = clock();
    let mut leaf = Leaf::new(100_001);
    let air = Rc::new(RefCell::new(Air {
        sent: Vec::new(),
        arrivals: VecDeque::new(),
        script: Box::new(move |request, arrivals| {
            if request.destination == NodeId::BROADCAST {
                arrivals.push_back(Arrival::packet(20, &leaf.response(request)));
            } else if matches!(
                request.message,
                Message::Request {
                    request: Request::Node(node::Request::Describe(_)),
                    ..
                }
            ) {
                // Another Pair's Traffic Must Not Renew This Attempt's Budget.
                for delay in (50..=500).step_by(50) {
                    arrivals.push_back(Arrival::packet(delay, &packet(NodeId(100_002), RequestId(999))));
                }
            } else {
                arrivals.push_back(Arrival::packet(10, &leaf.response(request)));
            }
        }),
    }));
    let observed = air.clone();
    let (background, host) = gateway(SimulatedLink::new(air));
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(660)).await;
            assert_eq!(usb(&host, 5, NodeId(100_001), node::Describe.into()).await, Error::Unavailable.into());
            let requests = observed
                .borrow()
                .sent
                .iter()
                .filter(|(_, packet)| {
                    packet.destination == NodeId(100_001)
                        && matches!(
                            packet.message,
                            Message::Request {
                                request: Request::Node(node::Request::Describe(_)),
                                ..
                            }
                        )
                })
                .map(|(at, packet)| (*at, packet.request_id))
                .collect::<Vec<_>>();
            assert_eq!(requests.len(), usize::from(INTERACTIVE.attempts));
            assert!(requests.iter().all(|(_, id)| *id == requests[0].1));
            assert!(requests.windows(2).all(|pair| pair[1].0 - pair[0].0 <= Duration::from_millis(225)));
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

#[test]
fn gateway_forwards_node_operations() {
    let _clock = clock();
    let mut leaf = Leaf::new(100_001);
    let air = Rc::new(RefCell::new(Air {
        sent: Vec::new(),
        arrivals: VecDeque::new(),
        script: Box::new(move |request, arrivals| {
            let delay = if request.destination == NodeId::BROADCAST { 20 } else { 10 };
            arrivals.push_back(Arrival::packet(delay, &leaf.response(request)));
        }),
    }));
    let observed = air.clone();
    let (background, host) = gateway(SimulatedLink::new(air));
    drive(async {
        let workflow = async {
            Timer::after(Duration::from_millis(660)).await;
            // The gateway serves no such operation, yet forwards it byte for byte and tracks what it started.
            let response = usb(&host, 7, NodeId(100_001), relay_toggle()).await;
            assert_eq!(
                response,
                Response::from(node::InvocationSnapshot::active(node::InvocationId(42), RELAY_TOGGLE, node::LaneSet::one(node::LaneId(3))))
            );
            assert!(observed.borrow().sent.iter().any(|(_, packet)| matches!(
                &packet.message,
                Message::Request { request, .. } if *request == relay_toggle()
            )));
            // An operation addressed to the gateway itself names nothing in its catalog.
            assert_eq!(usb(&host, 8, GATEWAY, relay_toggle()).await, Error::UnknownOperation.into());
        };
        assert!(matches!(select(background, workflow).await, Either::Second(())));
    });
}

/// A request a peer sends to `destination` on the air, `delay_ms` from now.
fn incoming(destination: NodeId, request_id: u32, delay_ms: u64, request: Request) -> Arrival {
    Arrival::packet(
        delay_ms,
        &Envelope {
            version: PROTOCOL_VERSION,
            source: NodeId(100_077),
            session: SessionId(3),
            destination,
            request_id: RequestId(request_id),
            message: Message::Request {
                request,
                acknowledged_session: SessionId::UNKNOWN,
                acknowledged_event: node::EventId(0),
            },
        },
    )
}

fn answered(air: &RefCell<Air>, request_id: u32) -> Option<NodeDescription> {
    air.borrow().sent.iter().find_map(|(_, envelope)| match &envelope.message {
        Message::Response {
            response: Response::Node(node::Response::Description(description)),
            ..
        } if envelope.request_id == RequestId(request_id) && envelope.destination == NodeId(100_077) => Some(description.clone()),
        _ => None,
    })
}

/// Runs a node without routing on `air` for `duration`.
fn run_leaf(id: NodeId, air: &Rc<RefCell<Air>>, duration: Duration) {
    let runtime = Runtime::compose(Identity { node: id, session: SESSION }, NoStorage, Board, BootReport::default(), Gateway);
    let (node, handle) = Box::leak(Box::new(runtime)).split();
    let (_host, reader, writer) = usb::pipe();
    let links = Box::leak(Box::new(LinkManager::new(UsbLink::new(reader, writer), Some(SimulatedLink::new(air.clone())))));
    drive(async {
        let background = async {
            join(node.run(), links.run(handle)).await;
        };
        let _ = select(background, Timer::after(duration)).await;
    });
}

#[test]
fn journal_read_catches_up() {
    const NODE: NodeId = NodeId(100_052);
    let _clock = clock();
    let air = Air::new(|_, _| {});
    air.borrow_mut().arrivals.push_back(incoming(NODE, 1, 20, node::Describe.into()));
    // The journal holds the describe's two entries; reading them must not add more.
    for (request_id, after_sequence, delay_ms) in [(2, 0, 80), (3, 2, 160)] {
        air.borrow_mut().arrivals.push_back(incoming(NODE, request_id, delay_ms, node::ReadJournal { after_sequence }.into()));
    }
    run_leaf(NODE, &air, Duration::from_millis(500));
    let pages: Vec<_> = air
        .borrow()
        .sent
        .iter()
        .filter_map(|(_, envelope)| match &envelope.message {
            Message::Response {
                response: Response::Node(node::Response::Journal(page)),
                ..
            } => Some((page.entries.len(), page.latest_sequence)),
            _ => None,
        })
        .collect();
    assert_eq!(pages, [(2, 2), (0, 2)]);
}

#[test]
fn node_answers_radio_requests() {
    // A node without routing only answers what is addressed to it.
    const NODE: NodeId = NodeId(100_050);
    let _clock = clock();
    let air = Air::new(|_, _| {});
    air.borrow_mut().arrivals.push_back(incoming(NodeId(100_051), 1, 20, node::Describe.into()));
    air.borrow_mut().arrivals.push_back(incoming(NODE, 2, 60, node::Describe.into()));
    run_leaf(NODE, &air, Duration::from_millis(500));
    assert!(answered(&air, 1).is_none());
    let description = answered(&air, 2).expect("the node answers its own request");
    assert_eq!(description.info.id, NODE);
    // Without routing, the node does not list `gateway.nodes`.
    assert!(!description.operations.contains(<gateway::Nodes as hyphos_protocol::operation::OperationRequest>::OPERATION));
}

#[test]
fn gateway_is_a_node() {
    // A routing node still answers radio requests addressed to it, between its own exchanges.
    let _clock = clock();
    let air = Air::new(|_, _| {});
    air.borrow_mut().arrivals.push_back(incoming(GATEWAY, 4, 1_000, node::Describe.into()));
    let (background, _host) = gateway(SimulatedLink::new(air.clone()));
    drive(async {
        let _ = select(background, Timer::after(Duration::from_millis(1_500))).await;
    });
    let description = answered(&air, 4).expect("the gateway answers its own request");
    assert_eq!(description.info.id, GATEWAY);
    assert!(description.operations.contains(<gateway::Nodes as hyphos_protocol::operation::OperationRequest>::OPERATION));
}
