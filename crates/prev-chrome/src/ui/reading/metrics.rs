use super::*;

pub fn name_font() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Semibold,
        ..crate::ui::font::TEXT
    }
}

/// A side panel's title row, the same for the Inspector and the Assistant:
/// the title's size, its buttons' size, and the room above, after, below
/// and before them.
pub const PANEL_TITLE_SIZE: f32 = 15.0;
pub const PANEL_BUTTON: f32 = 24.0;
pub const PANEL_HEADER: [f32; 4] = [10.0, 12.0, 4.0, 24.0];

pub fn panel_title<'a>(title: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(title)
        .size(PANEL_TITLE_SIZE)
        .font(name_font())
        .wrapping(text::Wrapping::None)
}

/// The size of what is typed in a windowed bar's search box.
pub const SEARCH_TEXT: f32 = BarScale::Windowed.points(11.5);

/// Only the filename receives hover feedback. The whole heading still
/// determines the spacing of neighbouring toolbar controls.
pub(crate) const PLATE_X: f32 = 5.;
pub(crate) const PLATE_Y: f32 = 4.;
/// Below the baseline: 2 points more, for the tails of y, p and g.
pub(crate) const PLATE_BOTTOM: f32 = PLATE_Y + 2.;
pub(crate) const CHEVRON_SPACE: f32 = 16.;

/// Where a heading's ink sits in its box, in points from the box's top-left
/// corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HeadingInk {
    pub left: f32,
    pub right: f32,
    pub name: (f32, f32),
    pub name_baseline: f32,
    /// The name's cap top.
    pub cap_top: f32,
}

impl HeadingInk {
    /// A name at `name_px` in the name face over an optional second line;
    /// each line's ink is `(left, right)` from the box's left edge.
    pub fn new(
        name: (f32, f32),
        name_px: f32,
        second: Option<(f32, f32)>,
        _second_px: f32,
    ) -> Self {
        let first = line_metrics(name_px, name_font());
        let (left, right) = second.unwrap_or(name);
        Self {
            left: name.0.min(left),
            right: name.1.max(right),
            name,
            name_baseline: first.baseline,
            cap_top: first.cap_top,
        }
    }
}

/// One line of text at the default line height, in points from its top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetrics {
    pub cap_top: f32,
    pub baseline: f32,
    pub height: f32,
}

pub fn line_metrics(px: f32, font: iced::Font) -> LineMetrics {
    type Cache = HashMap<(u32, u16), LineMetrics>;
    thread_local! {
        static METRICS: RefCell<Cache> = Default::default();
    }
    let key = (px.to_bits(), font.weight as u16);
    if let Some(found) = METRICS.with_borrow(|cache| cache.get(&key).copied()) {
        return found;
    }
    let height = text::LineHeight::default().to_absolute(iced::Pixels(px)).0;
    let (baseline, cap) = outline_extents("H", px, font)
        .map_or((px, px * 0.7), |extents| (extents.baseline, extents.top));
    let found = LineMetrics {
        cap_top: baseline - cap,
        baseline,
        height,
    };
    METRICS.with_borrow_mut(|cache| cache.insert(key, found));
    found
}

/// The horizontal extent of the text's ink from its layout origin, read
/// from the glyph outlines.
pub fn text_ink(s: &str, px: f32, font: iced::Font) -> Option<(f32, f32)> {
    ink_extents(s, px, font).map(|extents| (extents.left, extents.right))
}

/// Padding that puts a key symbol's ink, rather than its line, in the middle
/// of a badge. ⌘, ⇧ and ↩ come from another font and sit high in their line;
/// one already within half a point, such as −, stays level with letters.
pub fn centred_ink(symbol: &str, px: f32, font: iced::Font) -> iced::Padding {
    let line = text::LineHeight::default().to_absolute(iced::Pixels(px)).0;
    let low = ink_extents(symbol, px, font)
        .map(|extents| 2. * extents.baseline - extents.top - extents.bottom - line)
        .filter(|low| low.abs() >= 1.)
        .unwrap_or_default();
    iced::padding::top((-low).max(0.)).bottom(low.max(0.))
}

fn ink_extents(s: &str, px: f32, font: iced::Font) -> Option<OutlineExtents> {
    type InkCache = HashMap<(String, u32, u16), Option<OutlineExtents>>;
    thread_local! {
        static INK: RefCell<InkCache> = Default::default();
    }
    let key = (s.to_owned(), px.to_bits(), font.weight as u16);
    if let Some(found) = INK.with_borrow(|cache| cache.get(&key).copied()) {
        return found;
    }
    let found = outline_extents(s, px, font);
    INK.with_borrow_mut(|cache| {
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, found);
    });
    found
}

#[derive(Clone, Copy)]
struct OutlineExtents {
    left: f32,
    right: f32,
    /// Highest point above the baseline.
    top: f32,
    bottom: f32,
    /// The baseline, from the top of the line.
    baseline: f32,
}

fn outline_extents(s: &str, px: f32, font: iced::Font) -> Option<OutlineExtents> {
    use iced::advanced::graphics::text::{Paragraph, cosmic_text, font_system};
    use iced::advanced::text::{self as layout_text, Paragraph as _};
    let paragraph = Paragraph::with_text(layout_text::Text {
        content: s,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(px),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout_text::Shaping::Advanced,
        wrapping: layout_text::Wrapping::None,
    });
    thread_local! { static SWASH: std::cell::RefCell<cosmic_text::SwashCache> = std::cell::RefCell::new(cosmic_text::SwashCache::new()); }
    SWASH.with_borrow_mut(|swash| {
        let mut system = font_system().write().expect("Write font system");
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut bottom, mut top) = (left, right);
        let mut baseline = None;
        for run in paragraph.buffer().layout_runs() {
            baseline.get_or_insert(run.line_y);
            for glyph in run.glyphs {
                let key = glyph.physical((0., 0.), 1.).cache_key;
                let origin = glyph.x + glyph.x_offset;
                for command in swash
                    .get_outline_commands(system.raw(), key)
                    .unwrap_or_default()
                {
                    use cosmic_text::Command;
                    let points: &[_] = match *command {
                        Command::MoveTo(p) | Command::LineTo(p) => &[p],
                        Command::QuadTo(a, b) => &[a, b],
                        Command::CurveTo(a, b, c) => &[a, b, c],
                        Command::Close => &[],
                    };
                    for p in points {
                        left = left.min(origin + p.x);
                        right = right.max(origin + p.x);
                        top = top.max(p.y);
                        bottom = bottom.min(p.y);
                    }
                }
            }
        }
        (left <= right).then_some(OutlineExtents {
            left,
            right,
            top,
            bottom,
            baseline: baseline?,
        })
    })
}

/// Where a symbol drawn by [`sf_symbol`] has ink across its square, in
/// points from the square's left edge.
pub fn sf_symbol_ink(
    sf_name: &'static str,
    point: f64,
    side_pt: usize,
    medium: bool,
) -> (f32, f32) {
    if let Some(found) = symbols_macos::sf_symbol_ink(sf_name, point, side_pt, medium) {
        return found;
    }
    let side = side_pt as f32;
    let width = point as f32 * 0.5;
    ((side - width) / 2., (side + width) / 2.)
}

/// The PDF window's larger artwork and controls (also used in full screen).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BarScale {
    Standard,
    Windowed,
}

impl BarScale {
    pub const fn points(self, base: f32) -> f32 {
        match self {
            Self::Standard => base,
            Self::Windowed => base * 1.35,
        }
    }
}
