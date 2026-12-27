/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Runs the `hyphos` command against the simulated mesh and draws what it prints as a terminal.
//
// The command opens a pseudo-terminal in place of the gateway's USB port. Its requests go to the gateway one at a time,
// and the mock clock stands still while the command itself runs, so the ages and times it prints never vary.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use std::{
    convert::Infallible,
    env,
    fs::File,
    io::{self, Read as _, Write as _},
    os::fd::OwnedFd,
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::Duration as StdDuration,
};

// Third Party Imports
use embassy_futures::{
    block_on,
    join::join4,
    select::{Either, select},
};
use embassy_time::Timer;
use embedded_graphics::{
    Drawable,
    mono_font::{MonoTextStyle, ascii::FONT_9X18},
    pixelcolor::Rgb888,
    prelude::{DrawTarget as _, Point, Size},
    text::{Baseline, Text},
};
use embedded_graphics_simulator::{OutputSettingsBuilder, SimulatorDisplay};
use embedded_hal::digital::{ErrorType, OutputPin};
use nix::{
    fcntl::{FcntlArg, OFlag, fcntl},
    pty::openpty,
    sys::termios::{SetArg, cfmakeraw, tcgetattr, tcsetattr},
    unistd::ttyname,
};

// Local Imports
use crate::{Air, Board, DISCOVERY, GATEWAY, ROTATOR, RotatorRole, SIDECAR, drive, serve, sidecar::Sidecar};
use hyphos_board_feather_rp2040::{
    radio,
    wings::{motor, tft_v2},
};
use hyphos_core::{
    boot::{Boot, BootReport, Outcome},
    link::{LinkManager, manager::Routes, usb::pipe::Host},
    peripheral::{Claim, Optional, Peripheral, Required},
};
use hyphos_node_blink::Blink;
use hyphos_node_gateway::Gateway;
use hyphos_protocol::{
    codec::{MAX_FRAME_SIZE, RequestFrame, decode_request_frame, encode_response},
    contract::Metadata,
    node::NodeId,
    wire::RequestEnvelope,
};

/* === Constants === */

const BLINK: NodeId = NodeId(100_004);

/// Characters per line; longer lines wrap, as in a terminal this wide.
const COLUMNS: usize = 116;
const MARGIN: i32 = 20;
const LINE: i32 = 20;
const SCALE: u32 = 2;

const IDLE: StdDuration = StdDuration::from_millis(1);

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The gateway's USB port as the command sees it: a pseudo-terminal, open for one run of the command.
struct Port {
    master: File,
    name: String,
    // Held open so reads on the master never fail before the command opens the port.
    _slave: OwnedFd,
}

/// A peripheral that initialized, for the boot report hosts read.
struct Fitted<const RADIO: bool>;

/// The blink node's LED, which nobody sees here.
struct Led;

/* === Enums === */

/* === Traits === */

/* === Implementations === */

impl<const RADIO: bool> Peripheral for Fitted<RADIO> {
    const METADATA: Metadata = if RADIO { radio::METADATA } else { motor::METADATA };
    const CLAIMS: &'static [Claim] = &[];
    type Resources = ();
    type Ready = ();
    type Fault = ();

    fn initialize((): ()) -> impl Future<Output = Outcome<(), ()>> {
        core::future::ready(Outcome::Ready(()))
    }
}

impl ErrorType for Led {
    type Error = Infallible;
}

impl OutputPin for Led {
    fn set_low(&mut self) -> Result<(), Infallible> {
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Infallible> {
        Ok(())
    }
}

impl Port {
    fn open() -> io::Result<Self> {
        let pair = openpty(None, None)?;
        let mut termios = tcgetattr(&pair.slave)?;
        cfmakeraw(&mut termios);
        tcsetattr(&pair.slave, SetArg::TCSANOW, &termios)?;
        fcntl(&pair.master, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        let name = ttyname(&pair.slave)?;
        Ok(Self {
            master: pair.master.into(),
            name: name.to_str().expect("terminal names are ASCII").to_owned(),
            _slave: pair.slave,
        })
    }

    /// The command's next request, or `None` once it exits. Blocks the process, so the mock clock stands still.
    fn request(&mut self, command: &mut Child) -> io::Result<Option<RequestEnvelope>> {
        let mut frame = Vec::with_capacity(MAX_FRAME_SIZE);
        loop {
            let mut byte = [0];
            match self.master.read(&mut byte) {
                Ok(1) => {
                    frame.push(byte[0]);
                    if byte[0] == 0 {
                        match decode_request_frame(&mut frame) {
                            Ok(RequestFrame::Request(request)) => return Ok(Some(request)),
                            other => panic!("the command and the nodes share one wire version: {other:?}"),
                        }
                    }
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if command.try_wait()?.is_some() {
                        return Ok(None);
                    }
                    thread::sleep(IDLE);
                }
                Err(error) => return Err(error),
            }
        }
    }
}

/* === Public Functions === */

/// Draws the command's scenes; terminals have no theme of their own, so these are dark like the screens.
pub(crate) fn draw(output: &Path) {
    let air = Air::default();
    let routes = Box::leak(Box::new(Routes::new()));
    let (gateway, _, host) =
        serve(GATEWAY, Gateway, Board::new(), booted(false), |usb| LinkManager::new(usb, Some(air.join())).routing(routes));
    let (rotator, _, _rotator_usb) = serve(ROTATOR, RotatorRole, Board::new(), booted(true), |usb| LinkManager::new(usb, Some(air.join())));
    let (role, board) = Sidecar::fitted();
    let (sidecar, _, _sidecar_usb) = serve(SIDECAR, role, board, booted(false), |usb| LinkManager::new(usb, Some(air.join())));
    let (blink, _, _blink_usb) =
        serve(BLINK, Blink::new(Some(Led)), Board::new(), booted(false), |usb| LinkManager::new(usb, Some(air.join())));

    // The scenes run in order on one mesh, so later ones show what earlier ones did. A command that calls an operation
    // may exit before it releases its lease, so scenes that show counts and times come before those.
    let scenes: [(&str, &[&str]); 8] = [
        ("command-help", &["--help"]),
        ("command-nodes", &["nodes"]),
        ("command-describe", &["--node 100002 describe"]),
        ("command-diagnostics", &["--node 100002 diagnostics"]),
        ("command-events", &["--node 100002 events"]),
        ("command-gpio", &["--node 100003 gpio 1 high", "--node 100003 gpio-pulse 2 250"]),
        ("command-status", &["--node 100003 status"]),
        ("command-call", &["--node 100004 call hyphos.blink.set {\"on\":true}", "--node 100004 call hyphos.blink.toggle {}"]),
    ];
    drive(async {
        let session = async {
            Timer::after(DISCOVERY).await;
            for (scene, commands) in scenes {
                let mut lines = Vec::new();
                for arguments in commands {
                    if !lines.is_empty() {
                        lines.push(String::new());
                    }
                    let printed = run(&host, arguments).await.expect("run the hyphos command");
                    lines.push(format!("$ hyphos {}", quoted(arguments)));
                    lines.extend(printed.lines().map(str::to_owned));
                }
                save(&lines, &output.join(format!("{scene}-dark.png")));
            }
        };
        let nodes = join4(gateway, rotator, sidecar, blink);
        assert!(matches!(Box::pin(select(nodes, session)).await, Either::Second(())));
    });
}

/* === Private Functions === */

/// The boot report of a board whose radio, and motor wing if it has one, came up.
fn booted(motor: bool) -> BootReport {
    block_on(async {
        let mut boot = Boot::new();
        boot.initialize::<Optional<Fitted<true>>>(Some(())).await.expect("the radio is declared once");
        if motor {
            boot.initialize::<Required<Fitted<false>>>(Some(())).await.expect("the wing is declared once");
        }
        boot.seal()
    })
}

/// Runs `hyphos` with the gateway as its only attached board, and returns what it prints.
async fn run(host: &Host, arguments: &str) -> io::Result<String> {
    let mut port = Port::open()?;
    let executable = env::current_exe()?.with_file_name("hyphos");
    let mut command = Command::new(&executable)
        .args(["--env-file", "/dev/null", "--port", &port.name])
        .args(arguments.split(' '))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", executable.display())))?;
    while let Some(request) = port.request(&mut command)? {
        host.request(&request);
        let mut frame = [0; MAX_FRAME_SIZE];
        let reply = encode_response(&host.response().await, &mut frame).expect("the gateway's responses fit a frame").to_vec();
        port.master.write_all(&reply)?;
    }
    let printed = command.wait_with_output()?;
    assert!(printed.status.success(), "hyphos {arguments}: {}", String::from_utf8_lossy(&printed.stderr));
    Ok(String::from_utf8(printed.stdout).expect("the command prints UTF-8"))
}

/// The arguments as a shell takes them: JSON in single quotes.
fn quoted(arguments: &str) -> String {
    let quote = |argument: &str| if argument.starts_with('{') { format!("'{argument}'") } else { argument.to_owned() };
    arguments.split(' ').map(quote).collect::<Vec<_>>().join(" ")
}

/// Draws `lines` in the TFT's colors, prompts tinted, as tall as they need.
fn save(lines: &[String], path: &Path) {
    let theme = tft_v2::metrics().theme;
    let mut rows = Vec::new();
    for line in lines {
        let color = if line.starts_with("$ ") { theme.positive } else { theme.foreground };
        let characters: Vec<char> = line.chars().collect();
        if characters.is_empty() {
            rows.push((String::new(), color));
        }
        rows.extend(characters.chunks(COLUMNS).map(|row| (row.iter().collect::<String>(), color)));
    }
    let advance = FONT_9X18.character_size.width;
    let columns = u32::try_from(COLUMNS).expect("a terminal is small");
    let height = i32::try_from(rows.len()).expect("a terminal is small") * LINE + 2 * MARGIN;
    let size = Size::new(columns * advance + 2 * MARGIN.unsigned_abs(), height.unsigned_abs());
    let mut canvas = SimulatorDisplay::<Rgb888>::new(size);
    let Ok(()) = canvas.clear(theme.background.into());
    let mut y = MARGIN;
    for (row, color) in rows {
        let style = MonoTextStyle::new(&FONT_9X18, Rgb888::from(color));
        let Ok(_) = Text::with_baseline(&row, Point::new(MARGIN, y), style, Baseline::Top).draw(&mut canvas);
        y += LINE;
    }
    let settings = OutputSettingsBuilder::new().scale(SCALE).build();
    canvas.to_rgb_output_image(&settings).save_png(path).expect("write a screenshot");
    println!("{}", path.display());
}

/* === Tests === */
