/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// The status display shared by every wing with a screen: the page model, the renderer every panel drives, and the
// projection from the node's status snapshots. Each wing file holds its own panel driver.
//
// Every page opens with the node's identity in the Harmos and Dokime metadata shape: its label as the title, then its
// dotted identifier, description and tags, beside the node id.
//
// A snapshot is several kilobytes, so it never travels by value: the projection writes it in place inside the shared
// `Screen` and the panel composes its page from it under the lock. Moving it through the stack instead (as a watch
// does, on every send and receive) made the screen task reserve tens of kilobytes of stack.

/* === Modules === */

mod projection;
mod render;

/* === Re-Exports === */

pub use projection::project;
pub use render::{Layout, Theme};

pub(crate) use render::draw_page;

#[cfg(target_arch = "arm")]
pub use rp2040::Display;

#[cfg(target_arch = "arm")]
pub(crate) use rp2040::{DisplayInput, DisplayOutput, i2c_config};

/* === Imports === */

// Standard Library Imports
use core::fmt::Write as _;

// Third Party Imports
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, mutex::Mutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer};
use embedded_graphics::{pixelcolor::PixelColor, prelude::DrawTarget};

// Local Imports

/* === Constants === */

pub const MAX_STATUS_ROWS: usize = 7;
pub const MAX_NEARBY_PAGES: usize = 8;
pub const MAX_TAGS: usize = 4;
pub const TITLE_LENGTH: usize = 32;
pub const IDENTIFIER_LENGTH: usize = 32;
pub const DESCRIPTION_LENGTH: usize = 64;
pub const TAG_LENGTH: usize = 16;
pub const LABEL_LENGTH: usize = 16;
pub const VALUE_LENGTH: usize = 24;

// Capacity for a fully composed page before any panel-geometry truncation. A local page is the call row plus every
// status row; a nearby page adds `Last Seen`, so its `+2` is this constant's bound. `compose` separately truncates to
// what the panel can actually show.
const MAX_PAGE_ROWS: usize = MAX_STATUS_ROWS + 2;
const INPUT_POLL: Duration = Duration::from_millis(50);

/* === Macros === */

/* === Type Aliases === */

pub type Title = heapless::String<TITLE_LENGTH>;
pub type Identifier = heapless::String<IDENTIFIER_LENGTH>;
pub type Description = heapless::String<DESCRIPTION_LENGTH>;
pub type Tag = heapless::String<TAG_LENGTH>;
pub type Label = heapless::String<LABEL_LENGTH>;
pub type Value = heapless::String<VALUE_LENGTH>;

/* === Structs === */

/// Who a page is about, in the Harmos metadata shape: label, identifier, description and tags, plus the node id.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Identity {
    pub id: u32,

    /// Human-readable title, such as `Gateway`.
    pub label: Title,

    /// Dotted identifier, such as `hyphos.gateway`; empty while unknown.
    pub identifier: Identifier,

    pub description: Description,

    pub tags: heapless::Vec<Tag, MAX_TAGS>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Row {
    pub label: Label,

    pub value: Value,

    pub tone: Tone,
}

/// The last call a page's node took part in, summarized as one value and its outcome.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Activity {
    pub summary: Value,

    pub tone: Tone,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LocalPage {
    pub identity: Identity,

    pub rows: heapless::Vec<Row, MAX_STATUS_ROWS>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NearbyPage {
    pub identity: Identity,

    pub rows: heapless::Vec<Row, MAX_STATUS_ROWS>,

    pub activity: Activity,

    pub last_seen_ms: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Snapshot {
    pub local: LocalPage,

    pub activity: Activity,

    pub nearby: heapless::Vec<NearbyPage, MAX_NEARBY_PAGES>,
}

/// The latest snapshot, shared in place between the projection that writes it and the panel that reads it.
pub struct Screen {
    snapshot: Mutex<CriticalSectionRawMutex, Snapshot>,
    published: Signal<CriticalSectionRawMutex, ()>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Controls {
    pub previous: bool,

    pub next: bool,
}

/// What a panel is: its size, how it lays pages out and the colors it draws them in.
#[derive(Clone, Copy, Debug)]
pub struct Metrics<C> {
    pub width: usize,

    pub height: usize,

    pub band_height: usize,

    pub layout: Layout,

    pub theme: Theme<C>,

    pub refresh_interval: Duration,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RenderedPage {
    identity: Identity,
    scope: Scope,
    rows: heapless::Vec<Row, MAX_PAGE_ROWS>,
    index: usize,
    count: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Navigation {
    page: Page,
}

/// The nearby pages by node id, after the local page.
pub(crate) struct PageOrder {
    nearby: heapless::Vec<u32, MAX_NEARBY_PAGES>,
}

/* === Enums === */

/// How a value reads at a glance; panels with color tint it, monochrome panels mark failures.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Tone {
    #[default]
    Neutral,

    Pending,

    Positive,

    Negative,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Scope {
    Local,
    Nearby,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Page {
    Local,
    Nearby(u32),
}

/* === Traits === */

#[allow(async_fn_in_trait)]
pub trait Panel {
    type Color: PixelColor;

    type Band: DrawTarget<Color = Self::Color, Error = core::convert::Infallible>;

    type Error;

    fn metrics(&self) -> Metrics<Self::Color>;

    fn begin_band(&mut self, y: usize) -> &mut Self::Band;

    async fn present_band(&mut self, y: usize) -> Result<(), Self::Error>;

    async fn sample(&mut self) -> Controls;
}

/* === Implementations === */

impl Identity {
    const EMPTY: Self = Self {
        id: 0,
        label: Title::new(),
        identifier: Identifier::new(),
        description: Description::new(),
        tags: heapless::Vec::new(),
    };

    #[must_use]
    pub fn new(id: u32, label: &str) -> Self {
        Self {
            id,
            label: text(label),
            ..Self::default()
        }
    }
}

impl Snapshot {
    const EMPTY: Self = Self {
        local: LocalPage {
            identity: Identity::EMPTY,
            rows: heapless::Vec::new(),
        },
        activity: Activity {
            summary: Value::new(),
            tone: Tone::Neutral,
        },
        nearby: heapless::Vec::new(),
    };

    #[must_use]
    pub fn nearby_page(&self, id: u32) -> Option<&NearbyPage> {
        self.nearby.iter().find(|page| page.identity.id == id)
    }
}

impl Screen {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            snapshot: Mutex::new(Snapshot::EMPTY),
            published: Signal::new(),
        }
    }

    /// Rewrites the shared snapshot in place and wakes a panel still waiting for the first one.
    pub async fn publish(&self, update: impl FnOnce(&mut Snapshot)) {
        update(&mut *self.snapshot.lock().await);
        self.published.signal(());
    }
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Navigation {
    const fn new() -> Self {
        Self { page: Page::Local }
    }

    fn page(&mut self, order: &PageOrder) -> Page {
        if order.index(self.page).is_none() {
            self.page = Page::Local;
        }
        self.page
    }

    fn previous(&mut self, order: &PageOrder) {
        let index = order.index(self.page).unwrap_or(0);
        self.page = order.page(index.saturating_sub(1)).unwrap_or(Page::Local);
    }

    fn next(&mut self, order: &PageOrder) {
        let index = order.index(self.page).unwrap_or(0);
        self.page = order.page((index + 1).min(order.len() - 1)).unwrap_or(Page::Local);
    }
}

impl PageOrder {
    pub(crate) fn new(snapshot: &Snapshot) -> Self {
        let mut nearby: heapless::Vec<u32, MAX_NEARBY_PAGES> = heapless::Vec::new();
        for page in &snapshot.nearby {
            let id = page.identity.id;
            let _ = nearby.insert(nearby.partition_point(|other| *other < id), id);
        }
        Self { nearby }
    }

    fn len(&self) -> usize {
        self.nearby.len() + 1
    }

    fn page(&self, index: usize) -> Option<Page> {
        if index == 0 {
            return Some(Page::Local);
        }
        self.nearby.get(index - 1).copied().map(Page::Nearby)
    }

    fn index(&self, page: Page) -> Option<usize> {
        match page {
            Page::Local => Some(0),
            Page::Nearby(id) => self.nearby.binary_search(&id).ok().map(|index| index + 1),
        }
    }
}

/* === Public Functions === */

pub async fn run<P: Panel>(mut panel: P, screen: &'static Screen) -> ! {
    let metrics = panel.metrics();
    screen.published.wait().await;
    let mut navigation = Navigation::new();
    let mut previous: Option<RenderedPage> = None;
    let mut previous_controls = Controls::default();
    let mut next_refresh = Instant::now();
    loop {
        let now = Instant::now();
        let (order, rendered) = {
            let snapshot = screen.snapshot.lock().await;
            let order = PageOrder::new(&snapshot);
            let rendered = compose(&snapshot, &order, navigation.page(&order), now.as_millis(), &metrics);
            (order, rendered)
        };
        if now >= next_refresh && previous.as_ref() != Some(&rendered) {
            let mut presented = true;
            for band in (0..metrics.height).step_by(metrics.band_height.max(1)) {
                if let Some(previous) = &previous
                    && !band_dirty(&rendered, previous, band, &metrics)
                {
                    continue;
                }
                let target = panel.begin_band(band);
                draw_page(target, &metrics, &rendered);
                if panel.present_band(band).await.is_err() {
                    defmt::error!("display band transfer failed; redrawing the page at the next refresh");
                    presented = false;
                    break;
                }
            }
            previous = presented.then_some(rendered);
            next_refresh = now + metrics.refresh_interval;
        }
        let controls = panel.sample().await;
        if controls.previous && !previous_controls.previous {
            navigation.previous(&order);
        }
        if controls.next && !previous_controls.next {
            navigation.next(&order);
        }
        previous_controls = controls;
        Timer::after(INPUT_POLL).await;
    }
}

/* === Private Functions === */

pub(crate) fn compose<C: PixelColor>(
    snapshot: &Snapshot, order: &PageOrder, page: Page, now_ms: u64, metrics: &Metrics<C>,
) -> RenderedPage {
    let index = order.index(page).unwrap_or(0);
    let count = order.len();
    let budget = visible_rows(metrics);
    let mut rows: heapless::Vec<Row, MAX_PAGE_ROWS> = heapless::Vec::new();
    // Rows are pushed in the order they should win when the panel's geometry cannot show them all; the list is built
    // in full (never silently dropped by `Vec` capacity) and only then cut to what `metrics` can render.
    if let Page::Nearby(id) = page
        && let Some(nearby) = snapshot.nearby_page(id)
    {
        let _ = rows.push(Row {
            label: text("Last Seen"),
            value: age_value(now_ms, nearby.last_seen_ms),
            tone: Tone::Neutral,
        });
        let _ = rows.push(call_row(&nearby.activity));
        for row in &nearby.rows {
            let _ = rows.push(row.clone());
        }
        rows.truncate(budget);
        return RenderedPage {
            identity: nearby.identity.clone(),
            scope: Scope::Nearby,
            rows,
            index,
            count,
        };
    }
    let _ = rows.push(call_row(&snapshot.activity));
    for row in &snapshot.local.rows {
        let _ = rows.push(row.clone());
    }
    rows.truncate(budget);
    RenderedPage {
        identity: snapshot.local.identity.clone(),
        scope: Scope::Local,
        rows,
        index,
        count,
    }
}

fn call_row(activity: &Activity) -> Row {
    Row {
        label: text("Call"),
        value: activity.summary.clone(),
        tone: activity.tone,
    }
}

fn visible_rows<C: PixelColor>(metrics: &Metrics<C>) -> usize {
    let layout = metrics.layout;
    let footer_top = coordinate(metrics.height) - layout.footer_height();
    let available = (footer_top - layout.rows_start()).max(0);
    usize::try_from(available / layout.row_pitch()).unwrap_or(0)
}

fn band_dirty<C: PixelColor>(current: &RenderedPage, previous: &RenderedPage, band_y: usize, metrics: &Metrics<C>) -> bool {
    let layout = metrics.layout;
    let band_height = metrics.band_height.max(1);
    let overlaps = |region_y: i32, region_height: i32| {
        let band_y = coordinate(band_y);
        let band_height = coordinate(band_height);
        band_y < region_y + region_height && band_y + band_height > region_y
    };
    let position_changed = current.index != previous.index || current.count != previous.count;
    let header_changed =
        current.identity != previous.identity || current.scope != previous.scope || (layout.position_in_header() && position_changed);
    if header_changed && overlaps(0, layout.rows_start()) {
        return true;
    }
    let rows = current.rows.len().max(previous.rows.len());
    for index in 0..rows {
        if current.rows.get(index) != previous.rows.get(index)
            && overlaps(layout.rows_start() + coordinate(index) * layout.row_pitch(), layout.row_pitch())
        {
            return true;
        }
    }
    position_changed && overlaps(coordinate(metrics.height) - layout.footer_height(), layout.footer_height())
}

fn age_value(now_ms: u64, last_seen_ms: u64) -> Value {
    let mut value = Value::new();
    let age_ms = now_ms.saturating_sub(last_seen_ms);
    if age_ms < 1_000 {
        let _ = value.push_str("Now");
    } else {
        let _ = write!(value, "{} s ago", age_ms / 1_000);
    }
    value
}

pub(crate) fn text<const N: usize>(value: &str) -> heapless::String<N> {
    let mut out = heapless::String::new();
    for character in value.chars() {
        if out.push(character).is_err() {
            break;
        }
    }
    out
}

fn coordinate(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

#[cfg(target_arch = "arm")]
mod rp2040 {
    /* === Modules === */

    /* === Re-Exports === */

    /* === Imports === */

    // Standard Library Imports
    use core::{convert::Infallible, mem::ManuallyDrop};

    // Third Party Imports
    use embassy_executor::Spawner;
    use embassy_rp::{gpio::Flex, i2c};
    use embedded_hal::digital::{ErrorType, InputPin, OutputPin};

    // Local Imports
    use super::{Screen, projection};
    use crate::wings::{OledPanel, OledResources, TftPanel, TftResources};
    use hyphos_core::ui::Receiver;

    /* === Constants === */

    // Each firmware image has one display projection, independent of its node.
    static SCREEN: Screen = Screen::new();

    /* === Macros === */

    /* === Type Aliases === */

    /* === Structs === */

    pub struct DisplayInput(pub(crate) ManuallyDrop<Flex<'static>>);

    pub struct DisplayOutput(pub(crate) ManuallyDrop<Flex<'static>>);

    /* === Enums === */

    /// The display wing a node brought up, ready to show its status pages.
    pub enum Display {
        Tft(TftResources),

        Oled(OledResources),
    }

    /* === Traits === */

    /* === Implementations === */

    impl ErrorType for DisplayInput {
        type Error = Infallible;
    }

    impl InputPin for DisplayInput {
        fn is_high(&mut self) -> Result<bool, Self::Error> {
            Ok(self.0.is_high())
        }
        fn is_low(&mut self) -> Result<bool, Self::Error> {
            Ok(self.0.is_low())
        }
    }

    impl ErrorType for DisplayOutput {
        type Error = Infallible;
    }

    impl OutputPin for DisplayOutput {
        fn set_high(&mut self) -> Result<(), Self::Error> {
            self.0.set_high();
            Ok(())
        }
        fn set_low(&mut self) -> Result<(), Self::Error> {
            self.0.set_low();
            Ok(())
        }
    }

    impl Display {
        /// Spawns the panel and the projection from the node's status snapshots onto it.
        pub fn spawn(self, spawner: Spawner, snapshots: Receiver) {
            match self {
                Self::Tft(tft) => spawner.spawn(defmt::unwrap!(tft_task(tft.into_panel()))),
                Self::Oled(oled) => spawner.spawn(defmt::unwrap!(oled_task(oled.into_panel()))),
            }
            spawner.spawn(defmt::unwrap!(projection_task(snapshots)));
        }
    }

    /* === Public Functions === */

    pub(crate) fn i2c_config() -> i2c::Config {
        let mut config = i2c::Config::default();
        config.frequency = 400_000;
        config
    }

    /* === Private Functions === */

    #[embassy_executor::task]
    async fn projection_task(snapshots: Receiver) -> ! {
        projection::run(snapshots, &SCREEN).await
    }

    #[embassy_executor::task]
    async fn oled_task(panel: OledPanel) -> ! {
        panel.run(&SCREEN).await
    }

    #[embassy_executor::task]
    async fn tft_task(panel: TftPanel) -> ! {
        panel.run(&SCREEN).await
    }

    /* === Tests === */
}

/* === Tests === */

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::RefCell;
    use core::pin::pin;
    use core::task::{Context, Waker};

    use embedded_graphics::pixelcolor::BinaryColor;

    use super::*;

    fn nearby(id: u32) -> NearbyPage {
        NearbyPage {
            identity: Identity::new(id, "Node"),
            rows: heapless::Vec::new(),
            activity: Activity::default(),
            last_seen_ms: 0,
        }
    }

    fn snapshot_with_nearby() -> Snapshot {
        let mut snapshot = Snapshot {
            local: LocalPage {
                identity: Identity::new(100_000, "Local"),
                rows: heapless::Vec::new(),
            },
            activity: Activity::default(),
            nearby: heapless::Vec::new(),
        };
        let _ = snapshot.nearby.push(nearby(200_000));
        snapshot
    }

    fn metrics(layout: Layout, width: usize, height: usize, band_height: usize) -> Metrics<BinaryColor> {
        Metrics {
            width,
            height,
            band_height,
            layout,
            theme: Theme::monochrome(BinaryColor::Off, BinaryColor::On),
            refresh_interval: Duration::from_secs(1),
        }
    }

    fn tft_like_metrics() -> Metrics<BinaryColor> {
        metrics(Layout::Detailed, 320, 240, 10)
    }

    fn oled_like_metrics() -> Metrics<BinaryColor> {
        metrics(Layout::Compact, 128, 64, 64)
    }

    fn row(label: &str, value: &str) -> Row {
        Row {
            label: text(label),
            value: text(value),
            tone: Tone::Neutral,
        }
    }

    #[test]
    fn arrows_wrap() {
        let order = PageOrder::new(&snapshot_with_nearby());
        let mut navigation = Navigation::new();
        navigation.previous(&order);
        assert_eq!(navigation.page(&order), Page::Local);
        navigation.next(&order);
        navigation.next(&order);
        assert_eq!(navigation.page(&order), Page::Nearby(200_000));
    }

    #[test]
    fn disappearing_peer_page() {
        let mut navigation = Navigation::new();
        navigation.next(&PageOrder::new(&snapshot_with_nearby()));
        let empty = PageOrder::new(&Snapshot::default());
        assert_eq!(navigation.page(&empty), Page::Local);
    }

    #[test]
    fn pages_include_order() {
        let mut snapshot = Snapshot::default();
        for offset in (0..MAX_NEARBY_PAGES).rev() {
            let _ = snapshot.nearby.push(nearby(200_000 + u32::try_from(offset).unwrap()));
        }
        let order = PageOrder::new(&snapshot);
        assert_eq!(order.len(), MAX_NEARBY_PAGES + 1);
        assert_eq!(order.page(0), Some(Page::Local));
        assert_eq!(order.page(1), Some(Page::Nearby(200_000)));
        assert_eq!(order.page(MAX_NEARBY_PAGES), Some(Page::Nearby(200_000 + u32::try_from(MAX_NEARBY_PAGES - 1).unwrap())));
    }

    #[test]
    fn local_page_rows() {
        let mut snapshot = snapshot_with_nearby();
        let _ = snapshot.local.rows.push(row("Channels", "1:Free"));
        let order = PageOrder::new(&snapshot);
        let rendered = compose(&snapshot, &order, Page::Local, 0, &tft_like_metrics());
        assert_eq!(rendered.scope, Scope::Local);
        assert_eq!(rendered.identity.label.as_str(), "Local");
        assert_eq!(rendered.rows[0].label.as_str(), "Call");
        assert_eq!(rendered.rows[1].label.as_str(), "Channels");
        assert_eq!(rendered.index, 0);
        assert_eq!(rendered.count, 2);
    }

    #[test]
    fn nearby_page_rows() {
        let snapshot = snapshot_with_nearby();
        let order = PageOrder::new(&snapshot);
        let rendered = compose(&snapshot, &order, Page::Nearby(200_000), 3_500, &oled_like_metrics());
        assert_eq!(rendered.scope, Scope::Nearby);
        assert_eq!(rendered.rows[0].value.as_str(), "3 s ago");
        assert_eq!(rendered.rows[1].label.as_str(), "Call");
    }

    #[test]
    fn row_value_bands() {
        let mut snapshot = snapshot_with_nearby();
        let _ = snapshot.local.rows.push(row("RTT Last / Mean", "N/A"));
        let order = PageOrder::new(&snapshot);
        let metrics = tft_like_metrics();
        let previous = compose(&snapshot, &order, Page::Local, 0, &metrics);
        let mut current = previous.clone();
        current.rows[1].value = text("86 / 87 ms");

        let dirty: heapless::Vec<usize, 24> =
            (0..metrics.height).step_by(metrics.band_height).filter(|band| band_dirty(&current, &previous, *band, &metrics)).collect();

        // Row 1 occupies the region starting at 94 + 1 * 16 = 110.
        assert_eq!(dirty.as_slice(), &[110, 120]);
    }

    #[test]
    fn identity_redraws_header() {
        let snapshot = snapshot_with_nearby();
        let order = PageOrder::new(&snapshot);
        let metrics = tft_like_metrics();
        let previous = compose(&snapshot, &order, Page::Local, 0, &metrics);
        let mut current = previous.clone();
        let _ = current.identity.tags.push(text("mesh"));

        let dirty: heapless::Vec<usize, 24> =
            (0..metrics.height).step_by(metrics.band_height).filter(|band| band_dirty(&current, &previous, *band, &metrics)).collect();

        assert_eq!(dirty.as_slice(), &[0, 10, 20, 30, 40, 50, 60, 70, 80, 90]);
    }

    #[test]
    fn both_shipped_rows() {
        assert_eq!(visible_rows(&tft_like_metrics()), 7);
        assert_eq!(visible_rows(&oled_like_metrics()), 5);
    }

    #[test]
    fn local_page_budget() {
        const LABELS: [&str; MAX_STATUS_ROWS] = ["Row0", "Row1", "Row2", "Row3", "Row4", "Row5", "Row6"];
        let mut snapshot = snapshot_with_nearby();
        // Fill the driver model's full lossless capacity so the panel's physical budget, not the projection, is what
        // decides which rows are shown.
        for label in LABELS {
            let _ = snapshot.local.rows.push(row(label, "x"));
        }

        let order = PageOrder::new(&snapshot);
        let metrics = oled_like_metrics();
        let budget = visible_rows(&metrics);
        let rendered = compose(&snapshot, &order, Page::Local, 0, &metrics);

        assert_eq!(rendered.rows.len(), budget);
        assert_eq!(rendered.rows[0].label.as_str(), "Call");
        // Status rows fill the remaining budget in push order; the trailing ones are the documented drop.
        for (offset, row) in rendered.rows[1..].iter().enumerate() {
            assert_eq!(row.label.as_str(), LABELS[offset]);
        }
    }

    #[test]
    fn failed_band_redraws_page() {
        static SCREEN: Screen = Screen::new();

        struct FlakyPanel<'a> {
            band: embedded_graphics::mock_display::MockDisplay<BinaryColor>,
            presented: &'a RefCell<std::vec::Vec<usize>>,
        }

        impl Panel for FlakyPanel<'_> {
            type Color = BinaryColor;
            type Band = embedded_graphics::mock_display::MockDisplay<BinaryColor>;
            type Error = ();

            fn metrics(&self) -> Metrics<BinaryColor> {
                metrics(Layout::Compact, 128, 64, 32)
            }

            fn begin_band(&mut self, _y: usize) -> &mut Self::Band {
                self.band = embedded_graphics::mock_display::MockDisplay::new();
                self.band.set_allow_overdraw(true);
                self.band.set_allow_out_of_bounds_drawing(true);
                &mut self.band
            }

            fn present_band(&mut self, y: usize) -> impl Future<Output = Result<(), ()>> {
                let mut presented = self.presented.borrow_mut();
                presented.push(y);
                // Only the second transfer fails.
                core::future::ready(if presented.len() == 2 { Err(()) } else { Ok(()) })
            }

            fn sample(&mut self) -> impl Future<Output = Controls> {
                core::future::ready(Controls::default())
            }
        }

        let presented = RefCell::new(std::vec::Vec::new());
        let panel = FlakyPanel {
            band: embedded_graphics::mock_display::MockDisplay::new(),
            presented: &presented,
        };
        SCREEN.published.signal(());
        let mut running = pin!(run(panel, &SCREEN));
        for _ in 0..40 {
            assert!(running.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
            embassy_time::MockDriver::get().advance(INPUT_POLL);
        }
        // The failed pass ends at its second band; the next refresh draws every band again, then the page is settled.
        assert_eq!(presented.borrow().as_slice(), &[0, 32, 0, 32]);
    }

    #[test]
    fn text_stops_at_capacity() {
        let tag: heapless::String<4> = text("telemetry");
        assert_eq!(tag.as_str(), "tele");
    }
}
