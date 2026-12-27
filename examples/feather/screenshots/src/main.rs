/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Draws the example nodes' status screens and the `hyphos` command's output into PNG files: `mise run screenshots`.
//
// A gateway and its nearby nodes run the real node runtime and link manager in one process, over a simulated radio.
// The host calls them through the gateway, and the board's own display code shows the result; the `hyphos` binary
// built beside this one talks to the same gateway over a pseudo-terminal. So a picture changes exactly when the
// interface does. Time is `embassy-time`'s mock clock and the node ids are made up, so every run draws the same
// pictures.

/* === Modules === */

#[cfg(unix)]
mod command;
mod sidecar;

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    convert::Infallible,
    env, fs,
    path::{Path, PathBuf},
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

// Third Party Imports
// Links the host critical-section implementation the runtime's mutexes take, and defmt's host logger.
use critical_section as _;
use defmt as _;
use embassy_futures::{
    join::{join, join4},
    select::{Either, select},
};
use embassy_time::{Duration, Instant, MockDriver, Timer};
use embedded_graphics::{
    pixelcolor::{BinaryColor, PixelColor, Rgb888},
    prelude::Size,
};
use embedded_graphics_simulator::{OutputSettingsBuilder, SimulatorDisplay};

// Local Imports
use hyphos_board_feather_rp2040::{
    display::{self, Controls, Metrics, Panel, Screen},
    wings::{oled, tft_v2},
};
use hyphos_core::{
    boot::BootReport,
    firmware::Firmware,
    identity::Identity,
    link::{
        Link, LinkError, LinkManager,
        manager::Routes,
        time_on_air, turnaround,
        usb::{self, UsbLink, pipe::Host},
    },
    node::{
        Node, Runtime,
        storage::{Document, Storage},
    },
    platform::{Platform, led},
    ui::Receiver,
};
use hyphos_node_gateway::Gateway;
use hyphos_node_rotator::Rotator;
use hyphos_protocol::{
    contract::{Metadata, OPERATION_BASE, OperationCall},
    gpio,
    mesh::MAX_PACKET_SIZE,
    node::{self, AUX_GPIO_COUNT, AuxGpioAccess, AuxGpioId, AuxGpioMode, Bootloader, FirmwareVersion, NodeId, RequestId, SessionId},
    wire::{PROTOCOL_VERSION, Request, RequestEnvelope, Response},
};
use sidecar::{Pins, Sidecar};

/* === Constants === */

const GATEWAY: NodeId = NodeId(100_001);
const ROTATOR: NodeId = NodeId(100_002);
const SIDECAR: NodeId = NodeId(100_003);

/// Where the pictures go unless the first argument names another directory.
const OUTPUT: &str = "docs/screenshots";

/// Screen pixels per panel pixel, so both panels come out large enough to embed.
const TFT_SCALE: u32 = 4;
const OLED_SCALE: u32 = 8;

const TICK: Duration = Duration::from_millis(1);

/// Long enough for the first page, and too short for the gateway to have heard another node.
const FIRST_PAGE: Duration = Duration::from_millis(20);

/// Long enough for the gateway to discover and describe both nodes.
const DISCOVERY: Duration = Duration::from_secs(10);

/// Long enough for a screen to notice a press and redraw.
const REDRAW: Duration = Duration::from_millis(1_500);

/// Long enough for a call to be on screen, and shorter than the gateway keeps trying a silent node.
const IN_FLIGHT: Duration = Duration::from_millis(1_000);

/* === Macros === */

/* === Type Aliases === */

type Links = LinkManager<usb::pipe::Reader, usb::pipe::Writer, Radio>;

/* === Structs === */

/// The radio channel every node shares: one inbox per node, with the instant each frame arrived.
#[derive(Clone, Default)]
struct Air(Rc<RefCell<Vec<Inbox>>>);

#[derive(Default)]
struct Inbox {
    frames: VecDeque<(Instant, Vec<u8>)>,
    // Out of reach: the node neither hears nor reaches the others.
    silent: bool,
}

/// One node's half-duplex radio on the [`Air`]; a frame takes as long as it does on the real one.
struct Radio {
    air: Air,
    index: usize,
}

/// The rotator known by its metadata alone: its operations need the board's motor wing.
struct RotatorRole;

struct NoStorage;

/// The board, reduced to its auxiliary GPIOs.
struct Board {
    access: [AuxGpioAccess; AUX_GPIO_COUNT],
    modes: Pins,
}

/// A panel that keeps the last page drawn, and the button that turns to the next one.
struct Picture<C: PixelColor> {
    metrics: Metrics<C>,
    canvas: SimulatorDisplay<C>,
    camera: Camera<C>,
}

struct Camera<C: PixelColor> {
    shown: Rc<RefCell<Option<SimulatorDisplay<C>>>>,
    pressed: Rc<Cell<Controls>>,
    scale: u32,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl Node for RotatorRole {
    type Config = ();
    type Operations = ();
    type Events = ();
    const METADATA: Metadata = <Rotator as Node>::METADATA;
    const VERSION: FirmwareVersion = <Rotator as Node>::VERSION;
}

impl Board {
    fn new() -> Self {
        Self {
            access: [AuxGpioAccess::NotAllocated; AUX_GPIO_COUNT],
            modes: Rc::new(Cell::new([AuxGpioMode::HighImpedance; AUX_GPIO_COUNT])),
        }
    }
}

impl Air {
    fn join(&self) -> Radio {
        let mut inboxes = self.0.borrow_mut();
        inboxes.push(Inbox::default());
        Radio {
            air: self.clone(),
            index: inboxes.len() - 1,
        }
    }

    /// Takes the node that joined as `index` out of reach.
    fn silence(&self, index: usize) {
        self.0.borrow_mut()[index].silent = true;
    }
}

impl Link for Radio {
    const MTU: usize = MAX_PACKET_SIZE;

    async fn send(&mut self, frame: &[u8]) -> Result<(), LinkError> {
        turnaround().await;
        Timer::after(time_on_air(frame.len())).await;
        let mut inboxes = self.air.0.borrow_mut();
        if inboxes[self.index].silent {
            return Ok(());
        }
        for (index, inbox) in inboxes.iter_mut().enumerate() {
            if index != self.index && !inbox.silent {
                inbox.frames.push_back((Instant::now(), frame.to_vec()));
            }
        }
        Ok(())
    }

    async fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<usize, LinkError> {
        let started = Instant::now();
        let deadline = started.checked_add(timeout).unwrap_or(Instant::MAX);
        loop {
            let arrival = self.air.0.borrow_mut()[self.index].frames.pop_front();
            match arrival {
                // A frame that arrived while the radio was not listening is lost.
                Some((at, _)) if at < started => {}
                Some((_, frame)) => {
                    let length = frame.len().min(buffer.len());
                    buffer[..length].copy_from_slice(&frame[..length]);
                    return Ok(length);
                }
                None if Instant::now() >= deadline => return Err(LinkError::Timeout),
                None => Timer::after(TICK).await,
            }
        }
    }
}

impl Storage for NoStorage {
    type Error = Infallible;

    fn load<D: Document>(&mut self) -> Result<Option<D>, Self::Error> {
        Ok(None)
    }

    fn store<D: Document>(&mut self, _document: D) -> Result<bool, Self::Error> {
        Ok(false)
    }
}

impl Platform for Board {
    fn auxiliary_gpio_access(&self) -> [AuxGpioAccess; AUX_GPIO_COUNT] {
        self.access
    }

    fn auxiliary_gpio_modes(&self) -> [AuxGpioMode; AUX_GPIO_COUNT] {
        self.modes.get()
    }

    fn restart(&mut self, _bootloader: Option<Bootloader>) {}

    fn led(&self) -> led::Handle {
        static SIGNALS: led::Signals = led::Signals::new();
        SIGNALS.split().0
    }
}

impl<C: PixelColor + From<BinaryColor>> Picture<C> {
    /// A panel like `metrics`, drawn in one band.
    fn new(metrics: Metrics<C>, scale: u32) -> (Self, Camera<C>) {
        let size = Size::new(pixels(metrics.width), pixels(metrics.height));
        let camera = Camera {
            shown: Rc::default(),
            pressed: Rc::default(),
            scale,
        };
        let picture = Self {
            metrics: Metrics { band_height: metrics.height, ..metrics },
            canvas: SimulatorDisplay::new(size),
            camera: Camera {
                shown: camera.shown.clone(),
                pressed: camera.pressed.clone(),
                scale,
            },
        };
        (picture, camera)
    }
}

impl<C: PixelColor> Panel for Picture<C> {
    type Color = C;
    type Band = SimulatorDisplay<C>;
    type Error = Infallible;

    fn metrics(&self) -> Metrics<C> {
        self.metrics
    }

    fn begin_band(&mut self, _y: usize) -> &mut Self::Band {
        &mut self.canvas
    }

    fn present_band(&mut self, _y: usize) -> impl Future<Output = Result<(), Self::Error>> {
        *self.camera.shown.borrow_mut() = Some(self.canvas.clone());
        core::future::ready(Ok(()))
    }

    fn sample(&mut self) -> impl Future<Output = Controls> {
        core::future::ready(self.camera.pressed.take())
    }
}

impl<C: PixelColor + Into<Rgb888>> Camera<C> {
    /// Turns to the next page and waits until it is drawn.
    async fn next(&self) {
        self.press(Controls { next: true, previous: false }).await;
    }

    /// Turns back to the previous page and waits until it is drawn.
    async fn previous(&self) {
        self.press(Controls { next: false, previous: true }).await;
    }

    async fn press(&self, controls: Controls) {
        self.pressed.set(controls);
        Timer::after(REDRAW).await;
    }

    /// Writes the page on the panel to `path`.
    fn save(&self, path: &Path) {
        let settings = OutputSettingsBuilder::new().scale(self.scale).build();
        let shown = self.shown.borrow();
        let image = shown.as_ref().expect("the panel has drawn a page").to_rgb_output_image(&settings);
        image.save_png(path).expect("write a screenshot");
        println!("{}", path.display());
    }
}

/* === Public Functions === */

/* === Private Functions === */

fn main() {
    let output = env::args_os().nth(1).map_or_else(|| PathBuf::from(OUTPUT), PathBuf::from);
    fs::create_dir_all(&output).expect("create the screenshots directory");

    screens(&output);
    #[cfg(unix)]
    command::draw(&output);
    // Half a set must not pass for a whole one.
    #[cfg(not(unix))]
    panic!("the `hyphos` command's pictures need a pseudo-terminal: draw on Linux or macOS");
}

/// The gateway's TFT and the sidecar's OLED: alone, after calls, on a nearby node, and during and after a failure.
fn screens(output: &Path) {
    let air = Air::default();
    let routes = Box::leak(Box::new(Routes::new()));
    let (gateway, gateway_pages, host) =
        serve(GATEWAY, Gateway, Board::new(), BootReport::default(), |usb| LinkManager::new(usb, Some(air.join())).routing(routes));
    let (rotator, _, _rotator_usb) =
        serve(ROTATOR, RotatorRole, Board::new(), BootReport::default(), |usb| LinkManager::new(usb, Some(air.join())));
    let (role, board) = Sidecar::fitted();
    let (sidecar, sidecar_pages, _sidecar_usb) =
        serve(SIDECAR, role, board, BootReport::default(), |usb| LinkManager::new(usb, Some(air.join())));

    let (tft, tft_camera) = Picture::new(tft_v2::metrics(), TFT_SCALE);
    let (oled, oled_camera) = Picture::new(oled::metrics(), OLED_SCALE);
    let screens = join(show(tft, gateway_pages), show(oled, sidecar_pages));

    drive(async {
        let scene = async {
            // Files are named `<scene>-<theme>.png`; both panels have only a dark theme.
            Timer::after(FIRST_PAGE).await;
            tft_camera.save(&output.join("gateway-idle-dark.png"));

            Timer::after(DISCOVERY).await;
            call(&host, 1, SIDECAR).await;
            call(&host, 2, ROTATOR).await;
            Timer::after(REDRAW).await;
            tft_camera.save(&output.join("gateway-dark.png"));
            oled_camera.save(&output.join("sidecar-dark.png"));
            tft_camera.next().await;
            tft_camera.save(&output.join("gateway-nearby-dark.png"));
            oled_camera.next().await;
            oled_camera.save(&output.join("sidecar-nearby-dark.png"));

            // The sidecar has two GPIOs, so it refuses a third.
            oled_camera.previous().await;
            let pulse = gpio::Pulse { gpio: AuxGpioId(3), duration_ms: 250 };
            let pulse = OperationCall::new::<gpio::Pulse>(OPERATION_BASE + 1, &pulse).expect("a pulse fits a call");
            let reply = ask(&host, 3, SIDECAR, pulse.into()).await;
            assert!(matches!(reply, Response::Error(_)), "{reply:?}");
            Timer::after(REDRAW).await;
            oled_camera.save(&output.join("sidecar-failed-dark.png"));

            // The rotator drops out of reach: the gateway keeps trying, then gives up.
            tft_camera.previous().await;
            air.silence(1);
            let attempt = async {
                let reply = ask(&host, 4, ROTATOR, node::Status.into()).await;
                assert!(matches!(reply, Response::Error(_)), "{reply:?}");
            };
            let pending = async {
                Timer::after(IN_FLIGHT).await;
                tft_camera.save(&output.join("gateway-pending-dark.png"));
            };
            join(attempt, pending).await;
            Timer::after(REDRAW).await;
            tft_camera.save(&output.join("gateway-failed-dark.png"));
        };
        let nodes = join4(gateway, rotator, sidecar, screens);
        assert!(matches!(Box::pin(select(nodes, scene)).await, Either::Second(())));
    });
}

/// A node served over USB and the simulated radio, with the snapshots its screen shows and the host at its USB port.
fn serve<N: Node + 'static>(
    id: NodeId, node: N, board: Board, boot: BootReport, links: impl FnOnce(UsbLink<usb::pipe::Reader, usb::pipe::Writer>) -> Links,
) -> (impl Future<Output = ()>, Receiver, Host) {
    let identity = Identity { node: id, session: SessionId(1) };
    let runtime = Box::leak(Box::new(Runtime::compose(identity, NoStorage, board, boot, node)));
    let (host, reader, writer) = usb::pipe();
    let firmware = Firmware::new(runtime, Box::leak(Box::new(links(UsbLink::new(reader, writer)))));
    let snapshots = firmware.handle().ui().expect("the node has one screen");
    let run = async move {
        firmware.run().await;
    };
    (run, snapshots, host)
}

/// Runs the board's display over `panel`, as the firmware does.
async fn show<C: PixelColor>(panel: Picture<C>, mut snapshots: Receiver) {
    let screen: &'static Screen = Box::leak(Box::new(Screen::new()));
    let project = async {
        let mut snapshot = snapshots.get().await;
        loop {
            screen.publish(|view| display::project(&snapshot, view)).await;
            snapshot = snapshots.changed().await;
        }
    };
    join(display::run(panel, screen), project).await;
}

/// Asks `destination` for its status through the gateway.
async fn call(host: &Host, id: u32, destination: NodeId) {
    let reply = ask(host, id, destination, node::Status.into()).await;
    assert!(matches!(reply, Response::Node(node::Response::Status(_))), "node {}: {reply:?}", destination.0);
}

/// Sends `destination` a request through the gateway and waits for the answer.
async fn ask(host: &Host, id: u32, destination: NodeId, request: Request) -> Response {
    host.request(&RequestEnvelope {
        version: PROTOCOL_VERSION,
        request_id: RequestId(id),
        destination,
        request,
    });
    host.response().await.response
}

/// Polls `future` to its end, stepping the mock clock whenever it waits.
fn drive<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        MockDriver::get().advance(TICK);
    }
}

fn pixels(length: usize) -> u32 {
    u32::try_from(length).expect("panels are small")
}

/* === Tests === */
