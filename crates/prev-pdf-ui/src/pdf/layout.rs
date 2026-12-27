//! Where pages go on screen: document space is logical pixels at the current
//! zoom, origin at the top-left of the scrollable content.

use prev_pdf::geometry::{PixelRect, Point, Size};

pub const PAGE_GAP: f32 = 12.0;
pub use prev_chrome::page_area::pdf::{MARGIN, MAX_ZOOM, MIN_ZOOM};
use prev_chrome::page_area::{center, margin_scale};
/// The gap photos and slides ([`Placement::Centered`]) keep on each side.
pub const SIDE_MARGIN: f32 = 4.0;
/// The page scroll bar's resting rail sits 4.5 pt in from the right edge and
/// is 3.5 pt wide. Reading pages centre between the sidebar (or the window's
/// left edge) and that rail, so the clear space either side of the page is
/// equal. Use the resting rail, not the widened one, so a bar widening
/// under the pointer never moves a page.
pub const BAR_RESERVE: f32 = 8.0;

/// Reading pages fill a fixed
/// share of the space between the sidebar (or left edge) and the scroll
/// bar's rail, centred in it. Edge to Edge fills the pane, under the bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    /// Edge to Edge: the pages fill the pane.
    Edge,
    /// Small: 97.5%.
    Small,
    /// Medium, the default: 95%.
    Reading,
    /// Wide: 92.5%.
    Wide,
    /// Extra Wide: 90%.
    ExtraWide,
    /// Photos and slides: the whole width less [`SIDE_MARGIN`].
    Centered,
}

impl Placement {
    pub(super) fn reading(choice: prev_store::settings::WidthMargins) -> Self {
        use prev_store::settings::WidthMargins;
        match choice {
            WidthMargins::Edge => Self::Edge,
            WidthMargins::Small => Self::Small,
            WidthMargins::Medium => Self::Reading,
            WidthMargins::Wide => Self::Wide,
            WidthMargins::ExtraWide => Self::ExtraWide,
        }
    }

    /// The share of the pane's width reading pages fill in Fit Width.
    fn page_fill(self) -> Option<f32> {
        match self {
            Self::Edge => Some(1.0),
            Self::Small => Some(0.975),
            Self::Reading => Some(0.95),
            Self::Wide => Some(0.925),
            Self::ExtraWide => Some(0.90),
            Self::Centered => None,
        }
    }

    fn side_margin(self, viewport_width: f32) -> f32 {
        match self.page_fill() {
            Some(fill) => (viewport_width - self.bar_reserve()).max(0.) * (1.0 - fill) / 2.0,
            None => SIDE_MARGIN,
        }
    }

    /// The width at the right that pages leave to the scroll bar's rail.
    pub(super) fn bar_reserve(self) -> f32 {
        match self {
            Self::Edge | Self::Centered => 0.0,
            _ => BAR_RESERVE,
        }
    }

    /// The width pages are centred in, fitted to, and fill before they
    /// scroll sideways: the view less the side margins and the scroll
    /// bar's rail.
    pub(super) fn reading_width(self, viewport_width: f32) -> f32 {
        (viewport_width - 2.0 * self.side_margin(viewport_width) - self.bar_reserve()).max(1.0)
    }
}

/// What a fitted zoom leaves spare, in pixels.
const FIT_SLACK: f32 = 0.5;
/// Tile edge in device pixels.
pub const TILE: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Continuous,
    SinglePage,
    /// Pages side by side in pairs: 1 and 2, 3 and 4.
    TwoPages,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fit {
    Width,
    Page,
    /// A fixed zoom, where 1.0 is actual size.
    Zoom(f32),
}

/// A logical-pixel rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Area {
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn intersects(&self, other: &Area) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    fn visible_height(&self, view: &Area) -> f32 {
        if self.intersects(view) {
            (self.bottom().min(view.bottom()) - self.y.max(view.y)).max(0.0)
        } else {
            0.0
        }
    }

    pub(super) fn meaningfully_visible(&self, view: &Area) -> bool {
        self.height > 0.0
            && view.height > 0.0
            && self.visible_height(view) >= 0.5 * self.height.min(view.height)
    }

    /// Iced translates paper by whole logical pixels at draw time. Keep the
    /// precise scroll offset in the viewer and use this rectangle to test ink on screen.
    pub(super) fn drawn(self) -> Self {
        Self {
            x: self.x.round(),
            y: self.y.round(),
            ..self
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
}

/// Points to logical pixels at `zoom` (1.0 is 96 dpi).
pub fn points_to_pixels(zoom: f32) -> f32 {
    prev_pdf::engine::zoom_to_scale(zoom)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub zoom: f32,
    /// Page rectangles in document space; empty for pages not shown.
    pub pages: Vec<Option<Area>>,
    pub content: Size,
    /// The rows of pages, top to bottom.
    rows: Vec<Row>,
    /// The width rows are centred in while they fit: see
    /// [`Placement::reading_width`].
    reading_width: f32,
    bar_reserve: f32,
    side_margin: f32,
    /// The width the rows are centred in now: the reading width, or more
    /// while a row wider than it is shown. See [`Layout::centre_across`].
    column: f32,
    /// Whether the rows differ in width, so the column can change.
    mixed: bool,
    /// The widest row's width.
    widest: f32,
}

/// One row of pages: a page, or a pair in [`ViewMode::TwoPages`].
#[derive(Debug, Clone, PartialEq)]
struct Row {
    pages: std::ops::Range<usize>,
    top: f32,
    bottom: f32,
    /// The pages side by side and the gaps between them.
    width: f32,
}

/// Rows within this much of the reading width count as fitting it, so
/// float error at an exact fit never widens the pages' column.
const COLUMN_SLACK: f32 = 0.01;

/// The pages shown for `current`: just that page, or in `TwoPages` mode
/// the pair containing it. Its right page may be past the last page.
fn spread_of(mode: ViewMode, current: usize) -> (usize, Option<usize>) {
    match mode {
        ViewMode::TwoPages => {
            let left = current - current % 2;
            (left, Some(left + 1))
        }
        _ => (current, None),
    }
}

/// The zoom that fits `fit` into the viewport.
pub fn resolve_zoom(
    fit: Fit,
    mode: ViewMode,
    sizes: &[Size],
    current: usize,
    viewport: Size,
) -> f32 {
    zoom_for(
        Placement::Reading,
        fit,
        mode,
        sizes,
        current,
        None,
        viewport,
    )
}

/// The zoom that fits `fit` into the viewport. Continuous and two-page
/// views fit the page, or pair, `fitted` (the one in
/// view), or with `None` the document's usual page width.
/// A single page view fits `current`, the page it shows.
pub(super) fn zoom_for(
    placement: Placement,
    fit: Fit,
    mode: ViewMode,
    sizes: &[Size],
    current: usize,
    fitted: Option<usize>,
    viewport: Size,
) -> f32 {
    let fitted = fitted.filter(|page| *page < sizes.len());
    let current = fitted.unwrap_or(current);
    let zoom = match fit {
        Fit::Zoom(zoom) => zoom,
        Fit::Width | Fit::Page => {
            // The widest row in points, and the gaps in it, which stay
            // the same number of pixels at any zoom.
            let (widest, gaps, tallest) = match mode {
                // The document's usual page width, not its widest,
                // so a few wide pages never shrink every other page to fit
                // them. They scroll sideways while they are in view.
                ViewMode::Continuous => (
                    match fitted {
                        Some(page) => sizes[page].width,
                        None => usual_width(sizes.iter().map(|size| size.width)),
                    },
                    0.0,
                    sizes.get(current).map_or(0.0, |size| size.height),
                ),
                ViewMode::SinglePage => {
                    let size = sizes.get(current).copied().unwrap_or_default();
                    (size.width, 0.0, size.height)
                }
                ViewMode::TwoPages => {
                    let pair_width = |left: usize| {
                        let (_, right) = spread_of(mode, left);
                        sizes.get(left).map_or(0.0, |size| size.width)
                            + right
                                .and_then(|right| sizes.get(right))
                                .map_or(0.0, |size| size.width)
                    };
                    let (left, right) = spread_of(mode, current);
                    let height = [Some(left), right]
                        .into_iter()
                        .flatten()
                        .filter_map(|index| sizes.get(index))
                        .map(|size| size.height)
                        .fold(0.0, f32::max);
                    // The usual width of a full pair, even beside a last
                    // page shown alone or a pair with a wide page in it.
                    let gap = if sizes.len() > 1 { PAGE_GAP } else { 0.0 };
                    let full_pairs = (0..sizes.len().saturating_sub(1))
                        .step_by(2)
                        .map(pair_width);
                    let usual = if sizes.len() > 1 {
                        usual_width(full_pairs)
                    } else {
                        pair_width(left)
                    };
                    // The pair fitted, unless it is a last page
                    // alone, which keeps the size of the pairs before it.
                    let full = right.is_some_and(|right| right < sizes.len());
                    let width = match fitted {
                        Some(_) if full => pair_width(left),
                        _ => usual,
                    };
                    (width, gap, height)
                }
            };
            // Half a pixel short, so rounding cannot make the pages a hair
            // wider than the view, which would show a horizontal scrollbar.
            let slack = if placement == Placement::Edge {
                0.0
            } else {
                FIT_SLACK
            };
            let width_zoom = (placement.reading_width(viewport.width) - gaps - slack).max(1.0)
                / points_to_pixels(1.0)
                / widest.max(1.0);
            if fit == Fit::Width {
                width_zoom
            } else {
                let spare = match placement {
                    Placement::Centered => 2.0 * MARGIN,
                    _ => 2.0 * MARGIN + FIT_SLACK,
                };
                let height_zoom =
                    (viewport.height - spare).max(1.0) / points_to_pixels(1.0) / tallest.max(1.0);
                width_zoom.min(height_zoom)
            }
        }
    };
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The width most pages, or pairs, have: the most common one, and the
/// wider of two equally common. Zero when there are none.
fn usual_width(widths: impl Iterator<Item = f32>) -> f32 {
    let mut counts: std::collections::HashMap<i64, (usize, f32)> = Default::default();
    for width in widths {
        // Hundredths of a point, so float noise in a page box is one width.
        let entry = counts
            .entry((width * 100.0).round() as i64)
            .or_insert((0, width));
        entry.0 += 1;
    }
    counts
        .into_values()
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map_or(0.0, |(_, width)| width)
}

/// The pages of each row [`layout_for`] lays out, in order.
fn row_ranges(
    mode: ViewMode,
    len: usize,
    current: usize,
) -> impl Iterator<Item = std::ops::Range<usize>> {
    let (step, start, end) = match mode {
        ViewMode::Continuous => (1, 0, len),
        ViewMode::TwoPages => (2, 0, len),
        ViewMode::SinglePage if len == 0 => (1, 0, 0),
        ViewMode::SinglePage => {
            let page = current.min(len - 1);
            (1, page, page + 1)
        }
    };
    (start..end)
        .step_by(step)
        .map(move |first| first..(first + step).min(end))
}

/// The zoom at which the widest row of pages exactly fills the width
/// between the side margins and the scroll bar's rail. Below it the pages
/// fit across the view and [`layout_for`] centres them; above it they are
/// wider than the view. Only rows with a page in `shown` count, as only
/// they set how wide the pages' column is (see [`Layout::centre_across`]);
/// `None` counts every row. `None` when no page is shown.
pub(super) fn fits_across_until(
    placement: Placement,
    mode: ViewMode,
    sizes: &[Size],
    current: usize,
    viewport_width: f32,
    shown: Option<std::ops::Range<usize>>,
) -> Option<f32> {
    row_ranges(mode, sizes.len(), current)
        .filter(|row| {
            shown
                .as_ref()
                .is_none_or(|shown| row.start < shown.end && shown.start < row.end)
        })
        .filter_map(|row| {
            let points: f32 = sizes[row.clone()].iter().map(|size| size.width).sum();
            let gaps = PAGE_GAP * (row.len() - 1) as f32;
            (points > 0.0).then(|| {
                (placement.reading_width(viewport_width) - gaps).max(0.0)
                    / points_to_pixels(1.0)
                    / points
            })
        })
        .reduce(f32::min)
}

/// The zoom at which the pages exactly fill the height of the view, with
/// the margins [`layout_for`] puts above and below them. `None` when no
/// page is shown.
pub(super) fn fits_down_until(
    placement: Placement,
    mode: ViewMode,
    sizes: &[Size],
    current: usize,
    viewport: Size,
) -> Option<f32> {
    let mut rows = row_ranges(mode, sizes.len(), current).peekable();
    let first = rows.peek()?.clone();
    let mut height = 0.;
    let mut room = viewport.height + PAGE_GAP;
    let mut last = first.clone();
    for row in rows {
        room -= PAGE_GAP;
        height += sizes[row.clone()]
            .iter()
            .map(|size| size.height)
            .fold(0., f32::max);
        last = row;
    }
    // Each margin is the larger of a fixed gap and one proportional
    // to row width. The tightest of the four combinations sets the fit.
    let ratio = MARGIN / placement.reading_width(viewport.width);
    let margins = |row: std::ops::Range<usize>| {
        let gap = PAGE_GAP * (row.len() - 1) as f32;
        let width = sizes[row].iter().map(|size| size.width).sum::<f32>();
        [(MARGIN, 0.), (gap * ratio, width * ratio)]
    };
    let mut scale = f32::INFINITY;
    let bottom = margins(last);
    for (top_gap, top_scale) in margins(first) {
        for (bottom_gap, bottom_scale) in bottom {
            scale = scale
                .min((room - top_gap - bottom_gap).max(0.) / (height + top_scale + bottom_scale));
        }
    }
    (height > 0.).then_some(scale / points_to_pixels(1.))
}

pub fn layout(mode: ViewMode, sizes: &[Size], current: usize, zoom: f32, viewport: Size) -> Layout {
    layout_for(Placement::Reading, mode, sizes, current, zoom, viewport)
}

pub(super) fn layout_for(
    placement: Placement,
    mode: ViewMode,
    sizes: &[Size],
    current: usize,
    zoom: f32,
    viewport: Size,
) -> Layout {
    let scale = points_to_pixels(zoom);
    let scaled = |index: usize| {
        let size = sizes[index];
        (size.width * scale, size.height * scale)
    };
    let mut pages = vec![None; sizes.len()];
    let rows = row_ranges(mode, sizes.len(), current);
    let mut layout_rows = Vec::with_capacity(rows.size_hint().0);
    let reading_width = placement.reading_width(viewport.width);
    let mut y = MARGIN;
    for row in rows {
        let (width, height) = row
            .clone()
            .map(scaled)
            .fold((0., 0_f32), |(w, h), (x, y)| (w + x, h.max(y)));
        let width = width + PAGE_GAP * (row.len() - 1) as f32;
        if layout_rows.is_empty() {
            y = vertical_margin(width, reading_width);
        }
        for index in row.clone() {
            let (page_width, page_height) = scaled(index);
            pages[index] = Some(Area {
                x: 0.0,
                y: y + (height - page_height) / 2.0,
                width: page_width,
                height: page_height,
            });
        }
        layout_rows.push(Row {
            width,
            pages: row,
            top: y,
            bottom: y + height,
        });
        y += height + PAGE_GAP;
    }
    // Scale each outer gap with its own row. A wide foldout in the
    // middle must not move the whole book as it scrolls into view.
    let bottom = layout_rows
        .last()
        .map_or(MARGIN, |row| vertical_margin(row.width, reading_width));
    let height = y - PAGE_GAP + bottom;
    let content_height = height.max(viewport.height);
    let offset = center(viewport.height, height);
    if offset > 0. {
        for row in &mut layout_rows {
            row.top += offset;
            row.bottom += offset;
            for page in pages[row.pages.clone()].iter_mut().flatten() {
                page.y += offset;
            }
        }
    }
    let mut layout = Layout {
        zoom,
        pages,
        content: Size::new(0.0, content_height),
        rows: layout_rows,
        reading_width,
        bar_reserve: placement.bar_reserve(),
        side_margin: placement.side_margin(viewport.width),
        column: f32::NAN,
        mixed: false,
        widest: 0.0,
    };
    layout.widest = layout.rows.iter().map(|row| row.width).fold(0.0, f32::max);
    // A last page alone in two-page view is no wider than the pairs, so
    // it leaves the column as wide as they are.
    let full = layout
        .rows
        .iter()
        .map(|row| row.pages.len())
        .max()
        .unwrap_or(0);
    let mut full_rows = layout.rows.iter().filter(|row| row.pages.len() == full);
    let first = full_rows.next().map_or(0.0, |row| row.width);
    layout.mixed = full_rows.any(|row| (row.width - first).abs() > COLUMN_SLACK);
    layout.centre_across(None);
    layout
}

fn vertical_margin(width: f32, reading_width: f32) -> f32 {
    MARGIN * margin_scale(width / reading_width)
}

impl Layout {
    pub(super) fn top_margin(&self) -> f32 {
        self.rows
            .first()
            .map_or(MARGIN, |row| vertical_margin(row.width, self.reading_width))
    }

    // Linked scrolling and the scroller must agree on the end of the paper.
    pub(super) fn set_bottom_margin(&mut self, viewport_height: f32, margin: f32) {
        if let Some(row) = self.rows.last() {
            self.content.height = (row.bottom
                + margin.max(vertical_margin(row.width, self.reading_width)))
            .max(viewport_height);
        }
    }

    /// The row under `y`: its pages, its top, and how far it is from there
    /// to the next row.
    pub(super) fn row_at(&self, y: f32) -> Option<(std::ops::Range<usize>, f32, f32)> {
        self.row(self.rows.partition_point(|row| row.top <= y).max(1) - 1)
    }

    /// The row with page `index`, as [`Self::row_at`] gives it.
    pub(super) fn row_of(&self, index: usize) -> Option<(std::ops::Range<usize>, f32, f32)> {
        self.row(self.rows.partition_point(|row| row.pages.end <= index))
    }

    fn row(&self, at: usize) -> Option<(std::ops::Range<usize>, f32, f32)> {
        let row = self.rows.get(at)?;
        let end = self.rows.get(at + 1).map_or(row.bottom, |next| next.top);
        (end > row.top).then(|| (row.pages.clone(), row.top, end - row.top))
    }

    pub fn page_area(&self, index: usize) -> Option<Area> {
        self.pages.get(index).copied().flatten()
    }

    /// The pages in the rows `view` reaches down to, top to bottom, whatever
    /// it shows sideways. Empty when it reaches no row, as in a gap.
    pub(super) fn shown(&self, view: &Area) -> std::ops::Range<usize> {
        let (top, bottom) = (view.y, view.bottom());
        let first = self.rows.partition_point(|row| row.bottom <= top);
        let end = self.rows.partition_point(|row| row.top < bottom);
        if first < end {
            self.rows[first].pages.start..self.rows[end - 1].pages.end
        } else {
            0..0
        }
    }

    /// Centres the rows in a column as wide as the widest row
    /// with a page in `shown` (`None`: every row), and no narrower than the
    /// reading width. So the view scrolls sideways only while a page wider
    /// than it is shown: in a book of narrow pages with a few wide ones,
    /// the narrow pages fit and sit centred, and a wide page in view is
    /// centred over them. Returns how far every row moved right, so a view
    /// moved by as much keeps the pages where they were on screen.
    ///
    /// Mixed rows widen the column in whole pixels. The scroll adjustment
    /// also follows the change in the zoomed side margins.
    pub(super) fn centre_across(&mut self, shown: Option<std::ops::Range<usize>>) -> f32 {
        let widest = match (self.mixed, shown) {
            (true, Some(shown)) => {
                // Only the rows with a page in `shown`, found by halving.
                let first = self
                    .rows
                    .partition_point(|row| row.pages.end <= shown.start);
                let end = self.rows.partition_point(|row| row.pages.start < shown.end);
                self.rows[first..end.max(first)]
                    .iter()
                    .map(|row| row.width)
                    .fold(0.0, f32::max)
            }
            _ => self.widest,
        };
        let spare = widest - self.reading_width;
        let column = if spare.abs() < 0.001 {
            // At edge-to-edge fit, a multiply after the scale division
            // can exceed the available width by a fraction of a pixel.
            self.reading_width
        } else if !self.mixed {
            widest.max(self.reading_width)
        } else if spare > 2.0 * COLUMN_SLACK {
            self.reading_width + 2.0 * (spare / 2.0 - COLUMN_SLACK).ceil()
        } else {
            self.reading_width
        };
        if column == self.column {
            return 0.0;
        }
        let margin = self.side_margin * margin_scale(column / self.reading_width);
        let width = column + 2.0 * margin + self.bar_reserve;
        let moved = if self.column.is_nan() {
            0.0
        } else {
            (width - self.content.width) / 2.0
        };
        self.column = column;
        self.content.width = width;
        for row in &self.rows {
            let mut x = margin + (column - row.width) / 2.0;
            for area in self.pages[row.pages.clone()].iter_mut().flatten() {
                area.x = x;
                x += area.width + PAGE_GAP;
            }
        }
        moved
    }

    /// Narrow the candidate range only. The paper rectangles still decide
    /// visibility, including the shorter sheet of a pair and horizontal gaps.
    fn candidate_pages(&self, view: &Area) -> std::ops::Range<usize> {
        match self.rows.as_slice() {
            // A single slide or photo can move down after its row is laid out.
            [only] => only.pages.clone(),
            _ => self.shown(view),
        }
    }

    /// Pages overlapping `view`, nearest to its centre first.
    pub fn visible_pages(&self, view: &Area) -> Vec<usize> {
        let center_y = view.y + view.height / 2.0;
        let mut visible: Vec<usize> = self
            .candidate_pages(view)
            .filter(|&index| self.pages[index].is_some_and(|area| area.intersects(view)))
            .collect();
        visible.sort_by(|a, b| {
            let distance = |index: &usize| {
                let area = self.pages[*index].unwrap();
                (area.y + area.height / 2.0 - center_y).abs()
            };
            distance(a).total_cmp(&distance(b))
        });
        visible
    }

    /// In the middle of a long document the reading line is the centre of
    /// the viewport. Near either end it travels to the document edge.
    fn reading_line(&self, view: &Area) -> f32 {
        let range = (self.content.height - view.height).max(0.0);
        let top = view.y.clamp(0.0, range);
        let half = view.height / 2.0;
        let offset = if range == 0.0 {
            half
        } else if range < view.height {
            view.height * (top / range)
        } else if top < half {
            top
        } else if range - top < half {
            view.height - (range - top)
        } else {
            half
        };
        top + offset
    }

    pub fn current_page(&self, view: &Area) -> Option<usize> {
        let line = self.reading_line(view);
        let fits = self.content.height <= view.height;
        let mut best = None;
        let mut best_rank = None;
        for index in self.candidate_pages(view) {
            let Some(area) = self.pages[index] else {
                continue;
            };
            let visible = area.visible_height(view);
            if visible == 0.0 {
                continue;
            }
            let meaningful = area.meaningfully_visible(view);
            // When scrolling is impossible, keep the installed nearest-centre
            // ranking. In gaps while scrolling, use the nearer paper edge.
            let distance = if fits {
                (area.y + area.height / 2.0 - line).abs()
            } else {
                (area.y - line).max(line - area.bottom()).max(0.0)
            };
            // Maximise visibility only when no sheet qualifies. Strict
            // comparison retains document order at an exact tie.
            let rank = (
                meaningful,
                if meaningful { 0.0 } else { visible },
                -distance,
            );
            if best_rank.is_none_or(|prior| rank > prior) {
                best_rank = Some(rank);
                best = Some(index);
            }
        }
        best
    }

    // A more distant, wider page can still win in a margin. Stop each
    // scan only when even the vertical distance rules out the whole row.
    fn nearest_page(&self, x: f32, y: f32) -> Option<(usize, Area)> {
        let at = self.rows.partition_point(|row| row.bottom < y);
        let mut best = None;
        let mut distance = f32::INFINITY;
        let mut visit = |row: &Row| {
            let dy = (row.top - y).max(y - row.bottom).max(0.);
            if dy * dy > distance {
                return false;
            }
            for index in row.pages.clone() {
                if let Some(area) = self.pages[index] {
                    let d = distance_to(&area, x, y);
                    if d < distance || (d == distance && best.is_none_or(|(i, _)| index < i)) {
                        best = Some((index, area));
                        distance = d;
                    }
                }
            }
            true
        };
        for row in &self.rows[at..] {
            if !visit(row) {
                break;
            }
        }
        for row in self.rows[..at].iter().rev() {
            if !visit(row) {
                break;
            }
        }
        best
    }

    /// A document-space point to a page and a point on it, in page points.
    pub fn hit(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let scale = points_to_pixels(self.zoom);
        let row = self
            .rows
            .get(self.rows.partition_point(|row| row.bottom < y))?;
        if row.top > y {
            return None;
        }
        row.pages.clone().find_map(|index| {
            let area = self.pages[index]?;
            area.contains(x, y).then(|| {
                (
                    index,
                    Point::new((x - area.x) / scale, (y - area.y) / scale),
                )
            })
        })
    }

    /// Like `hit`, but outside pages it picks the nearest page and clamps,
    /// so a selection drag can leave the page.
    pub fn hit_nearest(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let scale = points_to_pixels(self.zoom);
        self.nearest_page(x, y).map(|(index, area)| {
            let px = (x - area.x).clamp(0.0, area.width) / scale;
            let py = (y - area.y).clamp(0.0, area.height) / scale;
            (index, Point::new(px, py))
        })
    }

    /// Like `hit_nearest`, but without clamping to the page edges, so zooming
    /// with the pointer in a margin or gap scales smoothly around the exact
    /// document point under the cursor rather than snapping the page edge to it.
    pub fn anchor_nearest(&self, x: f32, y: f32) -> Option<(usize, Point)> {
        let scale = points_to_pixels(self.zoom);
        self.nearest_page(x, y).map(|(index, area)| {
            let px = (x - area.x) / scale;
            let py = (y - area.y) / scale;
            (index, Point::new(px, py))
        })
    }

    /// Document space to a point on `page`, which may lie off the page, so
    /// a drag that started on a page keeps its coordinates there.
    pub fn to_page(&self, page: usize, x: f32, y: f32) -> Option<Point> {
        let scale = points_to_pixels(self.zoom);
        let area = self.page_area(page)?;
        Some(Point::new((x - area.x) / scale, (y - area.y) / scale))
    }

    /// A page-point to document space.
    pub fn to_document(&self, page: usize, point: Point) -> Option<(f32, f32)> {
        let scale = points_to_pixels(self.zoom);
        let area = self.page_area(page)?;
        Some((area.x + point.x * scale, area.y + point.y * scale))
    }
}

fn distance_to(area: &Area, x: f32, y: f32) -> f32 {
    let dx = if x < area.x {
        area.x - x
    } else if x > area.right() {
        x - area.right()
    } else {
        0.0
    };
    let dy = if y < area.y {
        area.y - y
    } else if y > area.bottom() {
        y - area.bottom()
    } else {
        0.0
    };
    dx * dx + dy * dy
}

/// The tiles of a page, in device pixels at `scale`, that overlap `view`.
/// `page` and `view` are in document space; `device_scale` is the window's
/// scale factor.
pub fn visible_tiles(page: &Area, view: &Area, device_scale: f32) -> Vec<PixelRect> {
    // As in `page_pixels`: float error must not add a blank column.
    let page_width = (page.width * device_scale - 0.01).ceil() as i64;
    let page_height = (page.height * device_scale - 0.01).ceil() as i64;
    let to_device = |value: f32| (value * device_scale).floor() as i64;
    let left = (to_device(view.x - page.x)).clamp(0, page_width);
    let top = (to_device(view.y - page.y)).clamp(0, page_height);
    let right = (to_device(view.right() - page.x) + 1).clamp(0, page_width);
    let bottom = (to_device(view.bottom() - page.y) + 1).clamp(0, page_height);
    let tile = i64::from(TILE);
    let mut tiles = Vec::new();
    let mut ty = top / tile * tile;
    while ty < bottom {
        let mut tx = left / tile * tile;
        while tx < right {
            tiles.push(PixelRect {
                x: tx as i32,
                y: ty as i32,
                width: (tile.min(page_width - tx)) as u32,
                height: (tile.min(page_height - ty)) as u32,
            });
            tx += tile;
        }
        ty += tile;
    }
    tiles
}

#[cfg(test)]
mod tests;
