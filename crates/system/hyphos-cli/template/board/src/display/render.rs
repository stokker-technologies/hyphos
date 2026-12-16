/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Draws a composed page in one of the two layouts: `Detailed` for the 320x240 color TFT and `Compact` for the 128x64
// monochrome OLED.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports
use core::fmt::Write as _;

// Third Party Imports
use embedded_graphics::{
    Drawable,
    geometry::{Point, Size},
    mono_font::{
        MonoFont, MonoTextStyle,
        ascii::{FONT_5X7, FONT_6X10, FONT_7X13, FONT_9X18_BOLD},
    },
    pixelcolor::PixelColor,
    prelude::{DrawTarget, Primitive},
    primitives::{Circle, Line, PrimitiveStyle, Rectangle, RoundedRectangle},
    text::{Baseline, Text, TextStyle, TextStyleBuilder},
};

// Local Imports
use super::{Identity, Metrics, RenderedPage, Row, Scope, Tone};

/* === Constants === */

// Detailed layout (320x240): a raised identity header, call and status rows, and a navigation footer.
const DETAILED_MARGIN: i32 = 12;
const DETAILED_HEADER: i32 = 84;
const DETAILED_ROWS_START: i32 = 94;
const DETAILED_ROW_PITCH: i32 = 16;
const DETAILED_FOOTER: i32 = 28;
const DETAILED_LINE_GAP: i32 = 4;
const CHIP_HEIGHT: i32 = 14;
const CHIP_PADDING: i32 = 4;
const CHIP_GAP: i32 = 4;
const DOT_DIAMETER: u32 = 7;
const DOT_SPACING: i32 = 14;
const TONE_DOT_DIAMETER: u32 = 5;

// Compact layout (128x64): an inverted title bar with the page position, the identifier line, then rows.
const COMPACT_MARGIN: i32 = 1;
const COMPACT_BAR: i32 = 11;
const COMPACT_IDENTITY_Y: i32 = 13;
const COMPACT_RULE_Y: i32 = 21;
const COMPACT_ROWS_START: i32 = 23;
const COMPACT_ROW_PITCH: i32 = 8;

const ELLIPSIS: &str = "...";

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

/// The colors a panel draws pages in; a monochrome panel maps every ink to its one lit color.
#[derive(Clone, Copy, Debug)]
pub struct Theme<C> {
    pub background: C,

    /// The raised identity header.
    pub surface: C,

    /// Rules, chip outlines and inactive navigation.
    pub border: C,

    pub foreground: C,

    /// Identifiers, descriptions, tags and row labels.
    pub muted: C,

    pub pending: C,

    pub positive: C,

    pub negative: C,
}

/* === Enums === */

/// How a panel arranges a page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    /// Label, identifier, description and tags over the rows, with arrows and page dots underneath.
    Detailed,

    /// Label and page position in a title bar, the identifier and node id under it, then the rows.
    Compact,
}

/* === Traits === */

/* === Implementations === */

impl<C: PixelColor> Theme<C> {
    /// A one-bit theme: the title bar is lit and the text in it dark.
    #[must_use]
    pub const fn monochrome(off: C, on: C) -> Self {
        Self {
            background: off,
            surface: on,
            border: on,
            foreground: on,
            muted: on,
            pending: on,
            positive: on,
            negative: on,
        }
    }

    const fn tone(&self, tone: Tone) -> C {
        match tone {
            Tone::Neutral => self.foreground,
            Tone::Pending => self.pending,
            Tone::Positive => self.positive,
            Tone::Negative => self.negative,
        }
    }
}

impl Layout {
    pub(crate) const fn rows_start(self) -> i32 {
        match self {
            Self::Detailed => DETAILED_ROWS_START,
            Self::Compact => COMPACT_ROWS_START,
        }
    }

    pub(crate) const fn row_pitch(self) -> i32 {
        match self {
            Self::Detailed => DETAILED_ROW_PITCH,
            Self::Compact => COMPACT_ROW_PITCH,
        }
    }

    pub(crate) const fn footer_height(self) -> i32 {
        match self {
            Self::Detailed => DETAILED_FOOTER,
            Self::Compact => 0,
        }
    }

    /// Whether the page position is drawn in the header rather than a footer.
    pub(crate) const fn position_in_header(self) -> bool {
        matches!(self, Self::Compact)
    }

    const fn row_font(self) -> &'static MonoFont<'static> {
        match self {
            Self::Detailed => &FONT_7X13,
            Self::Compact => &FONT_5X7,
        }
    }

    const fn margin(self) -> i32 {
        match self {
            Self::Detailed => DETAILED_MARGIN,
            Self::Compact => COMPACT_MARGIN,
        }
    }
}

/* === Public Functions === */

pub(crate) fn draw_page<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, page: &RenderedPage) {
    let _ = target.clear(metrics.theme.background);
    match metrics.layout {
        Layout::Detailed => {
            detailed_header(target, metrics, page);
            rows(target, metrics, &page.rows);
            detailed_footer(target, metrics, page);
        }
        Layout::Compact => {
            compact_header(target, metrics, page);
            rows(target, metrics, &page.rows);
        }
    }
}

/* === Private Functions === */

fn detailed_header<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, page: &RenderedPage) {
    let theme = &metrics.theme;
    let width = coordinate(metrics.width);
    let margin = DETAILED_MARGIN;
    let identity = &page.identity;
    fill(target, Point::zero(), width, DETAILED_HEADER, theme.surface);
    rule(target, 0, width - 1, DETAILED_HEADER - 1, theme.border);

    // Right column: node id over the page's scope.
    let id = node_id(identity.id);
    let id_x = width - margin - text_width(&FONT_7X13, id.len());
    write(target, &id, Point::new(id_x, 10), &FONT_7X13, theme.foreground);
    let scope = match page.scope {
        Scope::Local => "THIS NODE",
        Scope::Nearby => "NEARBY",
    };
    let scope_x = width - margin - text_width(&FONT_6X10, scope.len());
    write(target, scope, Point::new(scope_x, 26), &FONT_6X10, theme.muted);

    // Left column: label, identifier, description, tags; empty fields take no space.
    let label_width = id_x.min(scope_x) - margin - 8;
    let mut y = 8;
    write_clipped(target, &identity.label, Point::new(margin, y), &FONT_9X18_BOLD, theme.foreground, label_width);
    y += font_height(&FONT_9X18_BOLD) + DETAILED_LINE_GAP;
    if !identity.identifier.is_empty() {
        write_clipped(target, &identity.identifier, Point::new(margin, y), &FONT_6X10, theme.muted, label_width);
        y += font_height(&FONT_6X10) + DETAILED_LINE_GAP;
    }
    let full_width = width - 2 * margin;
    if !identity.description.is_empty() {
        write_clipped(target, &identity.description, Point::new(margin, y), &FONT_6X10, theme.foreground, full_width);
        y += font_height(&FONT_6X10) + DETAILED_LINE_GAP;
    }
    if y + CHIP_HEIGHT <= DETAILED_HEADER - DETAILED_LINE_GAP {
        tags(target, metrics, identity, Point::new(margin, y), full_width);
    }
}

fn tags<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, identity: &Identity, origin: Point, width: i32) {
    let chip_width = |characters: usize| text_width(&FONT_6X10, characters) + 2 * CHIP_PADDING;
    let mut x = origin.x;
    for (index, tag) in identity.tags.iter().enumerate() {
        let remaining = identity.tags.len() - index - 1;
        // Keep room for a `+N` chip whenever tags follow this one.
        let reserve = if remaining > 0 { chip_width(2) + CHIP_GAP } else { 0 };
        let needed = chip_width(tag.chars().count());
        if x + needed + reserve > origin.x + width {
            let mut more = heapless::String::<4>::new();
            let _ = write!(more, "+{}", remaining + 1);
            chip(target, metrics, &more, Point::new(x, origin.y));
            return;
        }
        chip(target, metrics, tag, Point::new(x, origin.y));
        x += needed + CHIP_GAP;
    }
}

fn chip<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, label: &str, origin: Point) {
    let width = text_width(&FONT_6X10, label.chars().count()) + 2 * CHIP_PADDING;
    let _ =
        RoundedRectangle::with_equal_corners(Rectangle::new(origin, Size::new(unsigned(width), unsigned(CHIP_HEIGHT))), Size::new(4, 4))
            .into_styled(PrimitiveStyle::with_stroke(metrics.theme.border, 1))
            .draw(target);
    write(target, label, origin + Point::new(CHIP_PADDING, 2), &FONT_6X10, metrics.theme.muted);
}

fn detailed_footer<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, page: &RenderedPage) {
    let theme = &metrics.theme;
    let width = coordinate(metrics.width);
    let top = coordinate(metrics.height) - DETAILED_FOOTER;
    let middle = top + DETAILED_FOOTER / 2;
    rule(target, DETAILED_MARGIN, width - DETAILED_MARGIN - 1, top, theme.border);

    let previous = if page.index > 0 { theme.foreground } else { theme.border };
    let next = if page.index + 1 < page.count { theme.foreground } else { theme.border };
    chevron(target, Point::new(DETAILED_MARGIN + 8, middle), -1, previous);
    chevron(target, Point::new(width - DETAILED_MARGIN - 9, middle), 1, next);

    let count = coordinate(page.count);
    let span = (count - 1) * DOT_SPACING;
    let first = width / 2 - span / 2;
    let radius = coordinate(DOT_DIAMETER as usize) / 2;
    for index in 0..page.count {
        let center = Point::new(first + coordinate(index) * DOT_SPACING, middle);
        let color = if index == page.index { theme.foreground } else { theme.border };
        let _ = Circle::new(center - Point::new(radius, radius), DOT_DIAMETER).into_styled(PrimitiveStyle::with_fill(color)).draw(target);
    }
}

fn chevron<D: DrawTarget>(target: &mut D, tip: Point, direction: i32, color: D::Color) {
    let style = PrimitiveStyle::with_stroke(color, 2);
    let back = tip - Point::new(direction * 6, 0);
    let _ = Line::new(back + Point::new(0, -6), tip).into_styled(style).draw(target);
    let _ = Line::new(back + Point::new(0, 6), tip).into_styled(style).draw(target);
}

fn compact_header<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, page: &RenderedPage) {
    let theme = &metrics.theme;
    let width = coordinate(metrics.width);
    let identity = &page.identity;
    fill(target, Point::zero(), width, COMPACT_BAR, theme.surface);

    let mut position = heapless::String::<8>::new();
    let _ = write!(position, "{}/{}", page.index + 1, page.count);
    let position_x = width - 2 - text_width(&FONT_5X7, position.len());
    write(target, &position, Point::new(position_x, 2), &FONT_5X7, theme.background);
    write_clipped(target, &identity.label, Point::new(2, 1), &FONT_6X10, theme.background, position_x - 6);

    let id = node_id(identity.id);
    let id_x = width - COMPACT_MARGIN - text_width(&FONT_5X7, id.len());
    write(target, &id, Point::new(id_x, COMPACT_IDENTITY_Y), &FONT_5X7, theme.foreground);
    let identifier = if identity.identifier.is_empty() {
        match page.scope {
            Scope::Local => "",
            Scope::Nearby => "nearby",
        }
    } else {
        identity.identifier.as_str()
    };
    write_clipped(target, identifier, Point::new(COMPACT_MARGIN, COMPACT_IDENTITY_Y), &FONT_5X7, theme.muted, id_x - 5);
    dotted_rule(target, 0, width - 1, COMPACT_RULE_Y, theme.border);
}

/// Label left in the muted ink, value right in its tone; the label gives way when both do not fit.
fn rows<D: DrawTarget>(target: &mut D, metrics: &Metrics<D::Color>, rows: &[Row]) {
    let layout = metrics.layout;
    let theme = &metrics.theme;
    let font = layout.row_font();
    let margin = layout.margin();
    let width = coordinate(metrics.width);
    for (index, row) in rows.iter().enumerate() {
        let y = layout.rows_start() + coordinate(index) * layout.row_pitch();
        let value_width = text_width(font, row.value.chars().count()).min(width - 2 * margin);
        let value_x = width - margin - value_width;
        let mut label_right = value_x - text_width(font, 1);
        if row.tone != Tone::Neutral {
            match layout {
                Layout::Detailed => {
                    let diameter = coordinate(TONE_DOT_DIAMETER as usize);
                    let dot_x = value_x - diameter - 6;
                    let dot_y = y + (font_height(font) - diameter) / 2;
                    let _ = Circle::new(Point::new(dot_x, dot_y), TONE_DOT_DIAMETER)
                        .into_styled(PrimitiveStyle::with_fill(theme.tone(row.tone)))
                        .draw(target);
                    label_right = dot_x - text_width(font, 1);
                }
                Layout::Compact if row.tone == Tone::Negative => {
                    // One bit has no red: a failure reads inverted instead.
                    fill(target, Point::new(value_x - 1, y - 1), value_width + 2, COMPACT_ROW_PITCH, theme.foreground);
                    write_clipped(target, &row.value, Point::new(value_x, y), font, theme.background, value_width);
                    write_clipped(target, &row.label, Point::new(margin, y), font, theme.muted, label_right - margin);
                    continue;
                }
                Layout::Compact => {}
            }
        }
        write_clipped(target, &row.label, Point::new(margin, y), font, theme.muted, label_right - margin);
        write_clipped(target, &row.value, Point::new(value_x, y), font, theme.tone(row.tone), value_width);
    }
}

fn node_id(id: u32) -> heapless::String<12> {
    let mut text = heapless::String::new();
    let _ = write!(text, "{id:06}");
    text
}

fn write<D: DrawTarget>(target: &mut D, text: &str, origin: Point, font: &MonoFont<'_>, color: D::Color) {
    let _ = Text::with_text_style(text, origin, MonoTextStyle::new(font, color), top()).draw(target);
}

/// Writes `text`, ending it in an ellipsis when it is wider than `width`.
fn write_clipped<D: DrawTarget>(target: &mut D, text: &str, origin: Point, font: &MonoFont<'_>, color: D::Color, width: i32) {
    let fits = usize::try_from(width / advance(font)).unwrap_or(0);
    if text.chars().count() <= fits {
        write(target, text, origin, font, color);
        return;
    }
    let mut clipped = heapless::String::<72>::new();
    for character in text.chars().take(fits.saturating_sub(ELLIPSIS.len())) {
        let _ = clipped.push(character);
    }
    if fits >= ELLIPSIS.len() {
        let _ = clipped.push_str(ELLIPSIS);
    }
    write(target, &clipped, origin, font, color);
}

fn fill<D: DrawTarget>(target: &mut D, origin: Point, width: i32, height: i32, color: D::Color) {
    let _ = Rectangle::new(origin, Size::new(unsigned(width), unsigned(height))).into_styled(PrimitiveStyle::with_fill(color)).draw(target);
}

fn rule<D: DrawTarget>(target: &mut D, from_x: i32, to_x: i32, y: i32, color: D::Color) {
    let _ = Line::new(Point::new(from_x, y), Point::new(to_x, y)).into_styled(PrimitiveStyle::with_stroke(color, 1)).draw(target);
}

fn dotted_rule<D: DrawTarget>(target: &mut D, from_x: i32, to_x: i32, y: i32, color: D::Color) {
    let _ = target.draw_iter((from_x..=to_x).step_by(2).map(|x| embedded_graphics::Pixel(Point::new(x, y), color)));
}

fn top() -> TextStyle {
    TextStyleBuilder::new().baseline(Baseline::Top).build()
}

fn advance(font: &MonoFont<'_>) -> i32 {
    i32::try_from(font.character_size.width + font.character_spacing).unwrap_or(i32::MAX).max(1)
}

fn font_height(font: &MonoFont<'_>) -> i32 {
    i32::try_from(font.character_size.height).unwrap_or(i32::MAX)
}

fn text_width(font: &MonoFont<'_>, characters: usize) -> i32 {
    coordinate(characters).saturating_mul(advance(font))
}

fn coordinate(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn unsigned(value: i32) -> u32 {
    u32::try_from(value.max(0)).unwrap_or(0)
}

/* === Tests === */
