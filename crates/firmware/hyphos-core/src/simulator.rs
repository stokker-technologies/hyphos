/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Runs a node on the host behind a pseudo-terminal, so hosts reach it like a USB node.
//
// The simulator composes the real node runtime and link manager with host stand-ins: an in-memory configuration
// store, a platform without auxiliary GPIOs, and a pseudo-terminal in place of the USB CDC endpoints. A host opens
// the terminal's path as a serial port (`DeviceSelector::Port`, `--port`), so the CLI and the Python package drive
// the node exactly as they would over USB. Time comes from `embassy-time`'s mock driver, advanced from the wall
// clock, so the same build also runs `node::testing::Harness` tests.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
extern crate std;

use std::{
    boxed::Box,
    io::{self, Read as _, Write as _},
    os::fd::OwnedFd,
    pin::pin,
    string::String,
    task::{Context, Poll, Waker},
    thread,
    time::{Duration as StdDuration, Instant as StdInstant},
    vec::Vec,
};

// Third Party Imports
// Links the host critical-section implementation the runtime's mutexes take.
use critical_section as _;
use embassy_time::{Duration, MockDriver, Timer};
use nix::{
    fcntl::{FcntlArg, OFlag, fcntl, open},
    pty::{PtyMaster, grantpt, posix_openpt, ptsname_r, unlockpt},
    sys::{
        stat::Mode,
        termios::{SetArg, cfmakeraw, tcgetattr, tcsetattr},
    },
};

// Local Imports
use crate::{
    boot::{Boot, BootReport},
    firmware::Firmware,
    identity::Identity,
    link::{
        LinkManager,
        simulated::SimulatedLink,
        usb::{FrameRead, FrameWrite, UsbLink},
    },
    node::{
        Node, Runtime,
        storage::{Document, Storage},
    },
    platform::{Platform, led},
};
use hyphos_protocol::node::{AUX_GPIO_COUNT, AuxGpioAccess, AuxGpioMode, Bootloader, NodeId, SessionId};

/* === Constants === */

/// The ID a simulated node reports unless [`Simulator::id`] sets another.
pub const DEFAULT_ID: NodeId = NodeId(900_001);

/// How long the simulator sleeps between polls when nothing is ready.
const IDLE: StdDuration = StdDuration::from_millis(1);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// A node composed for the host, ready to serve behind a pseudo-terminal.
///
/// ```ignore
/// let simulator = Simulator::new(Lamp::new()).open()?;
/// println!("{}", simulator.port());
/// simulator.run()
/// ```
pub struct Simulator<N: Node> {
    node: N,
    id: NodeId,
    boot: BootReport,
}

/// A simulator with its pseudo-terminal open; hosts connect to [`Open::port`].
pub struct Open<N: Node> {
    simulator: Simulator<N>,
    master: PtyMaster,
    port: String,
    // Held open so reads on the master never fail while no host has the port open.
    _slave: OwnedFd,
}

/// The configuration store: the last stored document, kept for the life of the process.
#[derive(Default)]
pub struct MemoryStorage {
    document: Option<Vec<u8>>,
}

/// A platform without auxiliary GPIOs; a restart ends the process.
pub struct HostPlatform {
    led: led::Handle,
}

/// The node's end of the pseudo-terminal, standing in for the USB CDC endpoints.
pub struct Terminal {
    master: &'static PtyMaster,
}

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<N: Node> Simulator<N> {
    #[must_use]
    pub fn new(node: N) -> Self {
        Self {
            node,
            id: DEFAULT_ID,
            boot: Boot::new().seal(),
        }
    }

    /// The node ID the simulated node reports.
    #[must_use]
    pub const fn id(mut self, id: NodeId) -> Self {
        self.id = id;
        self
    }

    /// The boot report, for a node that declares peripherals.
    #[must_use]
    pub fn boot(mut self, boot: BootReport) -> Self {
        self.boot = boot;
        self
    }

    /// Opens the pseudo-terminal the node will serve.
    ///
    /// # Errors
    ///
    /// The host could not allocate or configure a pseudo-terminal.
    pub fn open(self) -> io::Result<Open<N>> {
        let master = posix_openpt(OFlag::O_RDWR | OFlag::O_NOCTTY)?;
        grantpt(&master)?;
        unlockpt(&master)?;
        let port = ptsname_r(&master)?;
        let slave = open(port.as_str(), OFlag::O_RDWR | OFlag::O_NOCTTY, Mode::empty())?;
        let mut termios = tcgetattr(&slave)?;
        cfmakeraw(&mut termios);
        tcsetattr(&slave, SetArg::TCSANOW, &termios)?;
        fcntl(&master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        Ok(Open {
            simulator: self,
            master,
            port,
            _slave: slave,
        })
    }
}

impl<N: Node> Open<N> {
    /// The serial port path hosts open, such as `/dev/pts/3`.
    #[must_use]
    pub fn port(&self) -> &str {
        &self.port
    }

    /// Serves the node for the life of the process.
    pub fn run(self) -> ! {
        let Self { simulator, master, .. } = self;
        let master: &'static PtyMaster = Box::leak(Box::new(master));
        let signals: &'static led::Signals = Box::leak(Box::new(led::Signals::new()));
        let (led, _listener) = signals.split();
        let identity = Identity {
            node: simulator.id,
            session: SessionId(1),
        };
        let runtime =
            Box::leak(Box::new(Runtime::compose(identity, MemoryStorage::default(), HostPlatform { led }, simulator.boot, simulator.node)));
        let links: &'static mut LinkManager<Terminal, Terminal, SimulatedLink> =
            Box::leak(Box::new(LinkManager::new(UsbLink::new(Terminal { master }, Terminal { master }), None)));
        let mut firmware = pin!(Firmware::new(runtime, links).run());
        let mut cx = Context::from_waker(Waker::noop());
        let mut clock = StdInstant::now();
        loop {
            if let Poll::Ready(never) = firmware.as_mut().poll(&mut cx) {
                match never {}
            }
            thread::sleep(IDLE);
            let now = StdInstant::now();
            let elapsed = now.duration_since(clock);
            let ticks = Duration::from_micros(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX));
            MockDriver::get().advance(ticks);
            clock = now;
        }
    }
}

impl Storage for MemoryStorage {
    type Error = postcard::Error;

    fn load<D: Document>(&mut self) -> Result<Option<D>, Self::Error> {
        self.document.as_deref().map(postcard::from_bytes).transpose()
    }

    fn store<D: Document>(&mut self, document: D) -> Result<bool, Self::Error> {
        let encoded = postcard::to_allocvec(&document)?;
        let changed = self.document.as_deref() != Some(encoded.as_slice());
        self.document = Some(encoded);
        Ok(changed)
    }
}

impl Platform for HostPlatform {
    fn auxiliary_gpio_access(&self) -> [AuxGpioAccess; AUX_GPIO_COUNT] {
        [AuxGpioAccess::NotAllocated; AUX_GPIO_COUNT]
    }

    fn auxiliary_gpio_modes(&self) -> [AuxGpioMode; AUX_GPIO_COUNT] {
        [AuxGpioMode::HighImpedance; AUX_GPIO_COUNT]
    }

    fn restart(&mut self, _bootloader: Option<Bootloader>) {
        std::process::exit(0);
    }

    fn led(&self) -> led::Handle {
        self.led
    }
}

impl FrameRead for Terminal {
    type Error = io::Error;

    async fn wait_connected(&mut self) {}

    async fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Self::Error> {
        loop {
            match (&*self.master).read(buffer) {
                Ok(length) if length > 0 => return Ok(length),
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
            Timer::after_millis(1).await;
        }
    }
}

impl FrameWrite for Terminal {
    type Error = io::Error;

    async fn wait_connected(&mut self) {}

    async fn write(&mut self, frame: &[u8]) -> Result<(), Self::Error> {
        let mut rest = frame;
        while !rest.is_empty() {
            match (&*self.master).write(rest) {
                Ok(written) => rest = &rest[written..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => Timer::after_millis(1).await,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/* === Public Functions === */

/* === Private Functions === */

/* === Tests === */

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Settings {
        level: u8,
    }

    impl Document for Settings {
        const MAGIC: u32 = 0x5345_5454;
        const SCHEMA: u8 = 1;

        fn is_valid(&self) -> bool {
            true
        }
    }

    #[test]
    fn memory_storage_keeps_the_last_document() {
        let mut storage = MemoryStorage::default();
        assert_eq!(storage.load::<Settings>().unwrap(), None);
        assert!(storage.store(Settings { level: 3 }).unwrap());
        assert!(!storage.store(Settings { level: 3 }).unwrap());
        assert_eq!(storage.load::<Settings>().unwrap(), Some(Settings { level: 3 }));
    }
}
