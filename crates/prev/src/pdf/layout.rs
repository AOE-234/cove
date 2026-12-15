//! Where pages go on screen: document space is logical pixels at the current
//! zoom, origin at the top-left of the scrollable content.

use prev_pdf::geometry::{PixelRect, Point, Size};

pub const PAGE_GAP: f32 = 12.0;
pub const MARGIN: f32 = 16.0;
/// The gap Fit Width leaves on each side of the widest page: from the
/// sidebar (or the window's left edge) to the page, and from the page to
/// the scroll bar's resting track. Wish 168, the reader: "yes make fit width tight
/// like preview". Preview's Zoom to Fit leaves the page a few points from
/// the window's edges; 4 pt keeps the page's soft shadow (about 4.5 pt)
/// almost whole, so the page's edge still reads as an edge, and the bar
/// widening under the pointer covers at most 1.5 pt of the page.
pub const SIDE_MARGIN: f32 = 4.0;
/// Wish 154, the reader: "yes centre it between the sidebar and scroll bar". The
/// page scroll bar's resting track sits 4.5 pt in from the right edge and is
/// 3.5 pt wide, so reading pages end 8 pt short of the edge: they centre
/// between the sidebar (or the window's left edge) and the track, and a page
/// scrolled to its right end stops `SIDE_MARGIN` clear of the track. The
/// resting track, not the widened one, so a bar widening under the pointer
/// never moves a page. Photos and slides ([`Placement::Centered`]) keep the
/// whole width.
///
/// Wish 168: with the sidebar closed too. Wish 157 had copied Preview's
/// 17.5 pt scroll bar strip there; the reader: "i dont really care about this we
/// can skip", and on centring a zoomed-out page between the window's left
/// edge and the scroll bar, "we need to do this without the sidebar like
/// preview". So one rule, sidebar open or closed.
pub const BAR_RESERVE: f32 = 8.0;
pub const TOP_MARGIN: f32 = 0.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Placement {
    /// Reading pages, centred between the sidebar (or the window's left
    /// edge) and the scroll bar's track.
    Reading,
    Edge,
    Wide,
    ExtraWide,
    Centered,
}

impl Placement {
    pub(super) fn reading(choice: prev_store::settings::WidthMargins) -> Self {
        use prev_store::settings::WidthMargins;
        match choice {
            WidthMargins::Small => Self::Reading,
            WidthMargins::Edge => Self::Edge,
            WidthMargins::Wide => Self::Wide,
            WidthMargins::ExtraWide => Self::ExtraWide,
        }
    }

    fn side_margin(self, viewport_width: f32) -> f32 {
        // In a narrow pane, keep at least 70% of the space before the
        // scroll bar for the paper. Fit, centring and pan limits must agree.
        let available = (viewport_width - self.bar_reserve()).max(0.);
        match self {
            Self::Edge => 0.0,
            Self::Wide => 48.0_f32.min(available * 0.10),
            Self::ExtraWide => 96.0_f32.min(available * 0.15),
            Self::Reading | Self::Centered => SIDE_MARGIN,
        }
    }

    pub(super) fn top_margin(self) -> f32 {
        match self {
            Self::Reading | Self::Edge | Self::Wide | Self::ExtraWide => TOP_MARGIN,
            Self::Centered => MARGIN,
        }
    }

    /// The width at the right that pages leave to the scroll bar's track.
    pub(super) fn bar_reserve(self) -> f32 {
        match self {
            Self::Reading | Self::Wide | Self::ExtraWide => BAR_RESERVE,
            Self::Edge | Self::Centered => 0.0,
        }
    }

    /// The width pages are centred in, fitted to, and fill before they
    /// scroll sideways: the view less the side margins and the scroll
    /// bar's track.
    pub(super) fn reading_width(self, viewport_width: f32) -> f32 {
        (viewport_width - 2.0 * self.side_margin(viewport_width) - self.bar_reserve()).max(1.0)
    }
}

/// What a fitted zoom leaves spare, in pixels.
const FIT_SLACK: f32 = 0.5;
/// Tile edge in device pixels.
pub const TILE: u32 = 512;

pub const MIN_ZOOM: f32 = 0.1;
pub const MAX_ZOOM: f32 = 16.0;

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
/// views fit the page, or pair, `fitted` (wish 156: the one the reader was
/// looking at), or with `None` the document's usual page width (wish 155).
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
                // Wish 155: the document's usual page width, not its widest,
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
                    // Wish 156: the pair fitted, unless it is a last page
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
            let slack = if placement == Placement::Edge { 0.0 } else { FIT_SLACK };
            let width_zoom = (placement.reading_width(viewport.width) - gaps - slack).max(1.0)
                / points_to_pixels(1.0)
                / widest.max(1.0);
            if fit == Fit::Width {
                width_zoom
            } else {
                let spare = match placement {
                    Placement::Reading | Placement::Edge | Placement::Wide | Placement::ExtraWide => {
                        TOP_MARGIN + MARGIN + FIT_SLACK
                    }
                    Placement::Centered => 2.0 * MARGIN,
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
/// between the side margins and the scroll bar's track. Below it the pages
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
    viewport_height: f32,
) -> Option<f32> {
    let (mut points, mut rows) = (0.0, 0usize);
    for row in row_ranges(mode, sizes.len(), current) {
        points += sizes[row]
            .iter()
            .map(|size| size.height)
            .fold(0.0, f32::max);
        rows += 1;
    }
    let fixed = placement.top_margin() + MARGIN + PAGE_GAP * rows.saturating_sub(1) as f32;
    (points > 0.0).then(|| (viewport_height - fixed).max(0.0) / points_to_pixels(1.0) / points)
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
    let mut y = placement.top_margin();
    for row in rows {
        let height = row.clone().map(|i| scaled(i).1).fold(0.0, f32::max);
        let mut width = 0.0;
        for index in row.clone() {
            let (page_width, page_height) = scaled(index);
            width += page_width;
            pages[index] = Some(Area {
                x: 0.0,
                y: y + (height - page_height) / 2.0,
                width: page_width,
                height: page_height,
            });
        }
        layout_rows.push(Row {
            width: width + PAGE_GAP * (row.len() - 1) as f32,
            pages: row,
            top: y,
            bottom: y + height,
        });
        y += height + PAGE_GAP;
    }
    let content_height = (y - PAGE_GAP + MARGIN).max(viewport.height);
    // Photos and slides stay centred. Reading pages start under the bar.
    if mode == ViewMode::SinglePage && placement == Placement::Centered {
        for area in pages.iter_mut().flatten() {
            area.y = area.y.max((viewport.height - area.height) / 2.0);
        }
    }
    let mut layout = Layout {
        zoom,
        pages,
        content: Size::new(0.0, content_height),
        rows: layout_rows,
        reading_width: placement.reading_width(viewport.width),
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

impl Layout {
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

    /// Wish 155: centres the rows in a column as wide as the widest row
    /// with a page in `shown` (`None`: every row), and no narrower than the
    /// reading width. So the view scrolls sideways only while a page wider
    /// than it is shown: in a book of narrow pages with a few wide ones,
    /// the narrow pages fit and sit centred, and a wide page in view is
    /// centred over them. Returns how far every row moved right, so a view
    /// moved by as much keeps the pages where they were on screen.
    ///
    /// Where rows differ in width, the column grows by whole pixels on each
    /// side: iced draws pages at whole-pixel scroll offsets, so a view moved
    /// by a fraction would move the pages on screen by a hair. Pages all of
    /// one width keep the column exactly as wide as they are.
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
        let moved = if self.column.is_nan() {
            0.0
        } else {
            (column - self.column) / 2.0
        };
        self.column = column;
        self.content.width = column + 2.0 * self.side_margin + self.bar_reserve;
        for row in &self.rows {
            let mut x = self.side_margin + (column - row.width) / 2.0;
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
            let Some(area) = self.pages[index] else { continue };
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
mod tests {
    use super::*;

    const LETTER: Size = Size::new(612.0, 792.0);
    const LANDSCAPE: Size = Size::new(792.0, 612.0);

    #[test]
    fn visible_pages_match_the_paper_at_row_edges_and_in_gaps() {
        let sizes = [LETTER, LANDSCAPE, LANDSCAPE, LETTER, Size::new(80.0, 54.0)];
        for mode in [ViewMode::Continuous, ViewMode::TwoPages, ViewMode::SinglePage] {
            for placement in [Placement::Centered, Placement::Reading] {
                let book = layout_for(placement, mode, &sizes, 4, 0.83, Size::new(900., 700.));
                for page in book.pages.iter().flatten() {
                    for y in [page.y - 1., page.y, page.bottom() - 0.25, page.bottom()] {
                        for x in [0., page.x, page.right()] {
                            let view = Area { x, y, width: 900., height: 1. };
                            let mut expected: Vec<_> = book.pages.iter().enumerate()
                                .filter_map(|(i, area)| area.filter(|a| a.intersects(&view)).map(|_| i))
                                .collect();
                            expected.sort_by(|&a, &b| {
                                let distance = |i| {
                                    let area = book.page_area(i).unwrap();
                                    (area.y + area.height / 2. - (y + 0.5)).abs()
                                };
                                distance(a).total_cmp(&distance(b))
                            });
                            assert_eq!(book.visible_pages(&view), expected, "{mode:?} {view:?}");
                            assert_eq!(book.current_page(&view).is_none(), expected.is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn round_three_reading_line_sweeps_mixed_packets() {
        let view = Area {
            width: 900.0,
            height: 616.0,
            ..Area::default()
        };
        for heights in [
            &[1800, 200][..],
            &[200, 1800],
            &[1800, 85, 65],
            &[240, 240],
            &[350, 400],
            &[85, 85],
        ] {
            let sizes: Vec<_> = heights
                .iter()
                .map(|h| Size::new(600.0, *h as f32))
                .collect();
            let layout = layout(
                ViewMode::Continuous,
                &sizes,
                0,
                1.0,
                Size::new(view.width, view.height),
            );
            let range = layout.content.height - view.height;
            if range == 0.0 {
                assert_eq!(
                    layout.current_page(&view),
                    layout.visible_pages(&view).first().copied()
                );
                continue;
            }
            let mut last_line = -1.0;
            let mut visited = Vec::new();
            for y in 0..=range.ceil() as usize {
                let v = Area {
                    y: (y as f32).min(range),
                    ..view
                };
                let line = layout.reading_line(&v);
                assert!(line > last_line, "{heights:?} at {y}");
                last_line = line;
                let page = layout.current_page(&v).unwrap();
                if visited.last() != Some(&page) {
                    assert!(visited.last().is_none_or(|last| *last < page));
                    visited.push(page);
                }
                let paper = layout.page_area(page).unwrap();
                if !paper.meaningfully_visible(&v) {
                    assert!(
                        layout
                            .pages
                            .iter()
                            .flatten()
                            .all(|other| !other.meaningfully_visible(&v)
                                && other.visible_height(&v) <= paper.visible_height(&v))
                    );
                }
            }
            assert_eq!(layout.reading_line(&view), 0.0);
            assert!((last_line - layout.content.height).abs() < 0.001);
            assert_eq!(visited, (0..heights.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn round_three_visibility_and_motion_boundaries() {
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        for (height, threshold) in [(40.0, 20.0), (100.0, 50.0), (160.0, 50.0)] {
            for (delta, meaningful) in [(-0.01, false), (0.0, true), (0.01, true)] {
                let overlap = threshold + delta;
                for y in [view.bottom() - overlap, overlap - height] {
                    let page = Area { y, height, ..view };
                    assert_eq!(page.meaningfully_visible(&view), meaningful);
                }
            }
        }
        assert!(!Area { x: 100.0, ..view }.meaningfully_visible(&view));
        let requested = Area {
            x: 20.67,
            y: 813.33,
            ..view
        };
        let drawn = requested.drawn();
        assert_eq!((drawn.x, drawn.y), (21.0, 813.0));
        assert_eq!(
            (drawn.width, drawn.height),
            (requested.width, requested.height)
        );
    }

    #[test]
    fn continuous_stacks_and_centres_pages() {
        let sizes = [LETTER, LANDSCAPE, LETTER];
        let layout = layout(
            ViewMode::Continuous,
            &sizes,
            0,
            1.0,
            Size::new(800.0, 600.0),
        );
        let first = layout.page_area(0).unwrap();
        let second = layout.page_area(1).unwrap();
        assert_eq!(first.width, 816.0, "612 points at 96 dpi");
        assert_eq!(second.y, first.bottom() + PAGE_GAP);
        assert!(
            (first.x + first.width / 2.0 - (second.x + second.width / 2.0)).abs() < 0.01,
            "centered"
        );
        assert_eq!(
            layout.content.width,
            1056.0 + 2.0 * SIDE_MARGIN + BAR_RESERVE,
            "widest page plus margins and the scroll bar's track"
        );
    }

    #[test]
    fn fit_width_reserves_room_for_paper_even_in_a_narrow_split() {
        for (placement, normal, narrow) in [
            (Placement::Edge, 0., 0.),
            (Placement::Reading, 4., 4.),
            (Placement::Wide, 48., 20.),
            (Placement::ExtraWide, 96., 30.),
        ] {
            for (width, margin) in [(1000., normal), (208., narrow)] {
                let viewport = Size::new(width, 720.);
                let mode = ViewMode::Continuous;
                let zoom = zoom_for(placement, Fit::Width, mode, &[LETTER], 0, None, viewport);
                let layout = layout_for(placement, mode, &[LETTER], 0, zoom, viewport);
                let page = layout.page_area(0).unwrap();
                let slack = if margin == 0. { 0. } else { 0.25 };
                let right = width - page.right() - placement.bar_reserve();
                assert!((page.x - margin - slack).abs() < 0.01);
                assert!((right - page.x).abs() < 0.01);
                assert!((layout.content.width - width).abs() < 0.01);
                assert!(page.width >= 139.);
            }
            for width in [0., 1., 8., 16., 64., 128.] {
                assert!(placement.reading_width(width) > 0.);
            }
        }
    }

    #[test]
    fn fits() {
        let sizes = [LETTER, LETTER];
        let viewport = Size::new(1000.0, 800.0);
        let width = resolve_zoom(Fit::Width, ViewMode::Continuous, &sizes, 0, viewport);
        let page = resolve_zoom(Fit::Page, ViewMode::Continuous, &sizes, 0, viewport);
        let fitted = layout(ViewMode::Continuous, &sizes, 0, width, viewport);
        assert!(
            (fitted.page_area(0).unwrap().width
                - (1000.0 - 2.0 * SIDE_MARGIN - BAR_RESERVE - FIT_SLACK))
                .abs()
                < 0.01
        );
        let fitted = layout(ViewMode::Continuous, &sizes, 0, page, viewport);
        assert!(fitted.page_area(0).unwrap().height <= 800.0 - TOP_MARGIN - MARGIN + 0.5);
        assert!(page < width);
        assert_eq!(
            resolve_zoom(Fit::Zoom(100.0), ViewMode::Continuous, &sizes, 0, viewport),
            MAX_ZOOM
        );
    }

    /// Wish 152: the zoom at which pages stop fitting is exactly where the
    /// layout first grows past the view, across and down, in every mode,
    /// with pages of mixed sizes and an odd last page alone in a pair.
    #[test]
    fn pages_stop_fitting_exactly_where_the_layout_passes_the_view() {
        let sizes = [LETTER, LANDSCAPE, LETTER, Size::new(300.0, 500.0), LETTER];
        let viewport = Size::new(1100.0, 760.0);
        for placement in [Placement::Reading, Placement::Centered] {
            for mode in [
                ViewMode::Continuous,
                ViewMode::TwoPages,
                ViewMode::SinglePage,
            ] {
                for current in [0, 1, 3, 4] {
                    let at = |zoom| layout_for(placement, mode, &sizes, current, zoom, viewport);
                    let across =
                        fits_across_until(placement, mode, &sizes, current, viewport.width, None)
                            .unwrap();
                    let fits = at(across * 0.999);
                    let fills = at(across);
                    let passes = at(across * 1.001);
                    let case = format!("{mode:?} page {current}");
                    assert!(fits.content.width <= viewport.width + 0.01, "{case}");
                    assert!(
                        (fills.content.width - viewport.width).abs() < 0.01,
                        "{case}"
                    );
                    assert!(passes.content.width > viewport.width + 0.01, "{case}");
                    let down =
                        fits_down_until(placement, mode, &sizes, current, viewport.height).unwrap();
                    let fits = at(down * 0.999);
                    let fills = at(down);
                    let passes = at(down * 1.001);
                    assert!(fits.content.height <= viewport.height + 0.01, "{case}");
                    assert!(
                        (fills.content.height - viewport.height).abs() < 0.01,
                        "{case}: {} tall",
                        fills.content.height
                    );
                    assert!(passes.content.height > viewport.height + 0.01, "{case}");
                }
            }
        }
        assert_eq!(
            fits_across_until(
                Placement::Reading,
                ViewMode::Continuous,
                &[],
                0,
                900.0,
                None
            ),
            None
        );
        assert_eq!(
            fits_down_until(Placement::Reading, ViewMode::SinglePage, &[], 0, 700.0),
            None
        );
    }

    /// Wish 154, the reader on a narrow page beside the sidebar: "to me if feels
    /// offcentered", then "yes centre it between the sidebar and scroll
    /// bar". The space from the sidebar (or the window's left edge) to the
    /// pages equals the space from the pages to the scroll bar's resting
    /// track, 4.5 + 3.5 pt in from the right edge, in every mode. The view
    /// here is the reading pane, so its left edge is the sidebar's edge
    /// when the sidebar is open; the widths are the reader's 1512 pt MacBook
    /// screen, windowed and full screen, with the 232 pt sidebar open.
    ///
    /// Wish 168, the reader on centring a zoomed-out page between the window's
    /// left edge and the scroll bar: "we need to do this without the
    /// sidebar like preview", and on #157's 17.5 pt Preview strip, "i dont
    /// really care about this we can skip". So with the sidebar closed too,
    /// the space left of the pages equals the space from them to the track.
    #[test]
    fn narrow_pages_centre_between_the_sidebar_and_the_scroll_bar_track() {
        const SIDEBAR: f32 = 232.0;
        let sizes = [LETTER, LETTER, LETTER, LETTER];
        for (screen, window) in [("windowed", 1200.0), ("full screen", 1512.0)] {
            for (sidebar, pane) in [
                ("sidebar open", window - SIDEBAR),
                ("sidebar closed", window),
            ] {
                let placement = Placement::Reading;
                let viewport = Size::new(pane, 860.0);
                let track = pane - 4.5 - 3.5;
                for mode in [
                    ViewMode::Continuous,
                    ViewMode::SinglePage,
                    ViewMode::TwoPages,
                ] {
                    // About 15% of the window wide, like the reader's page.
                    let zoom = 0.15 * window / points_to_pixels(1.0) / LETTER.width;
                    let layout = layout_for(placement, mode, &sizes, 0, zoom, viewport);
                    let left = layout.page_area(0).unwrap();
                    let right = match mode {
                        ViewMode::TwoPages => layout.page_area(1).unwrap(),
                        _ => left,
                    };
                    let case = format!("{screen}, {sidebar}, {mode:?}");
                    assert!(
                        (left.x - (track - right.right())).abs() < 0.01,
                        "{case}: {:.2} to the page, {:.2} from it to the track",
                        left.x,
                        track - right.right()
                    );
                    assert_eq!(
                        layout.content.width, pane,
                        "{case}: nothing to scroll sideways"
                    );
                }
            }
        }
    }

    /// Wish 167, the reader on a Fit Width page with the sidebar closed: "why is
    /// that so off the space". Fit Width leaves the same gap left of the
    /// pages (to the sidebar or the window edge) as right of them (to the
    /// scroll bar's resting track), sidebar open or closed, windowed or full
    /// screen, in every mode. Wish 168, the reader: "yes make fit width tight like
    /// preview": that gap is only `SIDE_MARGIN`, 4 pt (half a pixel more
    /// for the slack that keeps a sideways bar away). Zooming from a narrow
    /// page up to Fit Width and past it moves the page's left edge
    /// smoothly: never more than half as far as the page grows.
    #[test]
    fn fit_width_is_tight_with_equal_gaps_and_zooming_to_it_never_jumps() {
        const SIDEBAR: f32 = 232.0;
        let sizes = [LETTER, LETTER, LETTER, LETTER];
        for (screen, window) in [("windowed", 1200.0), ("full screen", 1512.0)] {
            for (sidebar, pane) in [
                ("sidebar open", window - SIDEBAR),
                ("sidebar closed", window),
            ] {
                let placement = Placement::Reading;
                let viewport = Size::new(pane, 860.0);
                let track = pane - 4.5 - 3.5;
                for mode in [
                    ViewMode::Continuous,
                    ViewMode::SinglePage,
                    ViewMode::TwoPages,
                ] {
                    let case = format!("{screen}, {sidebar}, {mode:?}");
                    let edges = |zoom| {
                        let layout = layout_for(placement, mode, &sizes, 0, zoom, viewport);
                        let left = layout.page_area(0).unwrap();
                        let right = match mode {
                            ViewMode::TwoPages => layout.page_area(1).unwrap(),
                            _ => left,
                        };
                        (left.x, right.right(), layout.content.width)
                    };
                    let fit = zoom_for(placement, Fit::Width, mode, &sizes, 0, Some(0), viewport);
                    let (x, right, content) = edges(fit);
                    assert!(
                        (x - (track - right)).abs() < 0.01,
                        "{case}: {x:.2} to the page, {:.2} from it to the track",
                        track - right
                    );
                    assert!(
                        (4.0..=4.5).contains(&x),
                        "{case}: the page nearly touches both sides, {x:.2} pt from the left"
                    );
                    assert_eq!(content, pane, "{case}: nothing to scroll sideways");
                    let mut before = edges(fit * 0.5);
                    for step in 1..=400 {
                        let zoom = fit * (0.5 + 0.6 * step as f32 / 400.0);
                        let now = edges(zoom);
                        let grew = (now.1 - now.0) - (before.1 - before.0);
                        assert!(
                            (now.0 - before.0).abs() <= grew / 2.0 + 0.001,
                            "{case}: at zoom {zoom} the page's left edge moved {} as it grew {grew}",
                            now.0 - before.0
                        );
                        before = now;
                    }
                }
            }
        }
    }

    /// Wish 154: a page wider than the reading area scrolls to both edges,
    /// and at the right end it stops a full side margin clear of the
    /// resting scroll bar track, so the track never covers it.
    #[test]
    fn a_wide_page_scrolls_clear_of_the_scroll_bar_track() {
        let viewport = Size::new(900.0, 700.0);
        let layout = layout(ViewMode::Continuous, &[LETTER], 0, 2.0, viewport);
        let page = layout.page_area(0).unwrap();
        assert_eq!(page.x, SIDE_MARGIN, "the left edge scrolls into view");
        let scrolled = layout.content.width - viewport.width;
        let right_on_screen = page.right() - scrolled;
        let track = viewport.width - 4.5 - 3.5;
        assert!(
            (track - right_on_screen - SIDE_MARGIN).abs() < 0.01,
            "scrolled right, the page ends {SIDE_MARGIN} pt short of the track: {}",
            track - right_on_screen
        );
    }

    /// Wish 155: in a book of portrait pages with a few wide ones, Fit
    /// Width fits the portrait pages, and the pages' column is as wide as
    /// the widest row the view reaches. It widens and narrows by whole
    /// pixels on each side, so a view moved by as much keeps the pages put
    /// on screen though iced scrolls by whole pixels.
    #[test]
    fn the_column_follows_the_rows_in_view_by_whole_pixels() {
        let wide = Size::new(960.0, 792.0);
        let mut sizes = vec![LETTER; 9];
        sizes[4] = wide;
        let viewport = Size::new(1280.0, 860.0);
        let reading = Placement::Reading.reading_width(viewport.width);
        let fit = resolve_zoom(Fit::Width, ViewMode::Continuous, &sizes, 0, viewport);
        let mut layout = layout(ViewMode::Continuous, &sizes, 0, fit, viewport);
        assert!((layout.page_area(0).unwrap().width - (reading - FIT_SLACK)).abs() < 0.01);
        assert!(layout.content.width > viewport.width, "every row counts");
        for zoom in [fit, fit * 0.7, fit * 0.85] {
            layout = super::layout(ViewMode::Continuous, &sizes, 0, zoom, viewport);
            let mut view = Area {
                width: viewport.width,
                height: viewport.height,
                ..Area::default()
            };
            layout.centre_across(Some(layout.shown(&view)));
            let narrow = layout.content.width;
            assert_eq!(narrow, viewport.width, "{zoom}: portrait pages fit");
            view.y = layout.page_area(4).unwrap().y - viewport.height / 2.0;
            let moved = layout.centre_across(Some(layout.shown(&view)));
            let grown = layout.content.width - narrow;
            let spare = wide.width * points_to_pixels(zoom) - reading;
            assert_eq!(moved.fract(), 0.0, "{zoom}: moved {moved}");
            assert_eq!(grown, 2.0 * moved);
            assert!(grown >= spare && grown < spare + 2.0, "{zoom}: {grown}");
            view.y = layout.page_area(7).unwrap().y;
            assert_eq!(layout.centre_across(Some(layout.shown(&view))), -moved);
            assert_eq!(layout.content.width, narrow);
        }
        // Pages all of one width keep the column exactly as wide as they are.
        let uniform = super::layout(ViewMode::Continuous, &[LETTER; 3], 0, 2.0, viewport);
        assert_eq!(
            uniform.content.width,
            LETTER.width * points_to_pixels(2.0) + 2.0 * SIDE_MARGIN + BAR_RESERVE
        );
    }

    /// Photos and slides have no reading scroll bar beside them, so they
    /// stay centred in the whole width.
    #[test]
    fn photos_and_slides_stay_centred_in_the_whole_width() {
        let viewport = Size::new(1000.0, 700.0);
        let layout = layout_for(
            Placement::Centered,
            ViewMode::SinglePage,
            &[LETTER],
            0,
            0.3,
            viewport,
        );
        let page = layout.page_area(0).unwrap();
        assert!((page.x - (viewport.width - page.right())).abs() < 0.01);
    }

    /// The gap between a pair stays 12 pixels at any zoom, so fitting
    /// the width leaves nothing to scroll sideways, at small zooms too.
    #[test]
    fn two_pages_fit_the_width_exactly() {
        let sizes = vec![Size::new(612.0, 792.0); 4];
        for width in [600.0, 1000.0, 1360.0, 2400.0] {
            let viewport = Size::new(width, 700.0);
            let zoom = resolve_zoom(Fit::Width, ViewMode::TwoPages, &sizes, 0, viewport);
            let layout = layout(ViewMode::TwoPages, &sizes, 0, zoom, viewport);
            assert!(
                (layout.content.width - width).abs() < 0.5,
                "{width}: content {} wide",
                layout.content.width
            );
        }
    }

    #[test]
    fn two_pages_pairs_from_the_first_page() {
        let sizes = [LETTER; 5];
        let layout = layout(ViewMode::TwoPages, &sizes, 0, 1.0, Size::new(800.0, 600.0));
        let areas: Vec<Area> = (0..5)
            .map(|index| layout.page_area(index).unwrap())
            .collect();
        assert_eq!(areas[0].y, areas[1].y, "pages 1 and 2 share a row");
        assert!(areas[1].x > areas[0].x);
        assert_eq!(areas[2].y, areas[3].y);
        assert!(areas[4].y > areas[3].y, "the last page is alone");
        assert_eq!(spread_of(ViewMode::TwoPages, 3), (2, Some(3)));
    }

    #[test]
    fn reading_starts_flush_and_shorter_sheets_stay_centred_in_a_spread() {
        let sizes = [Size::new(520.0, 1280.0), Size::new(520.0, 440.0)];
        let viewport = Size::new(1512.0, 680.0);
        for mode in [
            ViewMode::Continuous,
            ViewMode::SinglePage,
            ViewMode::TwoPages,
        ] {
            let zoom = resolve_zoom(Fit::Page, mode, &sizes, 0, viewport);
            let layout = layout(mode, &sizes, 0, zoom, viewport);
            let first = layout.page_area(0).unwrap();
            assert_eq!(first.y, 0.0);
            if mode == ViewMode::Continuous {
                assert_eq!(layout.page_area(1).unwrap().y - first.bottom(), PAGE_GAP);
            } else {
                assert_eq!(layout.content.height, viewport.height);
                assert!(first.bottom() <= viewport.height - MARGIN);
            }
            if mode == ViewMode::TwoPages {
                let shorter = layout.page_area(1).unwrap();
                assert_eq!(shorter.y, (first.height - shorter.height) / 2.0);
            }
        }
    }

    #[test]
    fn single_page_shows_only_the_current_page() {
        let sizes = [LETTER; 3];
        let layout = layout(
            ViewMode::SinglePage,
            &sizes,
            1,
            0.5,
            Size::new(800.0, 900.0),
        );
        assert!(layout.page_area(0).is_none() && layout.page_area(2).is_none());
        let area = layout.page_area(1).unwrap();
        assert_eq!(area.y, TOP_MARGIN);
        let centered = layout_for(
            Placement::Centered,
            ViewMode::SinglePage,
            &sizes,
            1,
            0.5,
            Size::new(800.0, 900.0),
        );
        let area = centered.page_area(1).unwrap();
        assert!(
            (area.y - (900.0 - area.height) / 2.0).abs() < 0.01,
            "vertically centered"
        );
    }

    #[test]
    fn row_search_agrees_with_full_scan_in_gaps_and_wide_margins() {
        let sizes = [
            LETTER,
            Size::new(110., 120.),
            Size::new(900., 130.),
            LETTER,
            Size::new(90., 750.),
        ];
        for mode in [
            ViewMode::Continuous,
            ViewMode::TwoPages,
            ViewMode::SinglePage,
        ] {
            let layout = layout(mode, &sizes, 1, 1., Size::new(900., 600.));
            for x in [-500., 0., 50., 400., 1100., 1900.] {
                for y in (-200..4300).step_by(17) {
                    let y = y as f32;
                    let pages = layout
                        .pages
                        .iter()
                        .enumerate()
                        .filter_map(|(i, p)| Some((i, p.as_ref()?)));
                    let expected = pages
                        .clone()
                        .min_by(|(_, a), (_, b)| {
                            distance_to(a, x, y).total_cmp(&distance_to(b, x, y))
                        })
                        .map(|(i, _)| i);
                    assert_eq!(layout.hit_nearest(x, y).map(|p| p.0), expected);
                    assert_eq!(layout.anchor_nearest(x, y).map(|p| p.0), expected);
                    let hit = pages
                        .clone()
                        .find_map(|(i, area)| area.contains(x, y).then_some(i));
                    assert_eq!(layout.hit(x, y).map(|p| p.0), hit);
                }
            }
        }
    }

    #[test]
    fn visible_pages_and_hits() {
        let sizes = [LETTER; 10];
        let layout = layout(
            ViewMode::Continuous,
            &sizes,
            0,
            1.0,
            Size::new(900.0, 700.0),
        );
        let second = layout.page_area(1).unwrap();
        let view = Area {
            x: 0.0,
            y: second.y + 500.0,
            width: 900.0,
            height: 700.0,
        };
        assert_eq!(layout.current_page(&view), Some(1));
        let visible = layout.visible_pages(&view);
        assert!(visible.contains(&1) && visible.contains(&2) && !visible.contains(&0));

        let (page, point) = layout.hit(second.x + 96.0, second.y + 48.0).unwrap();
        assert_eq!(page, 1);
        assert!(
            (point.x - 72.0).abs() < 0.01 && (point.y - 36.0).abs() < 0.01,
            "{point:?}"
        );
        assert_eq!(layout.hit(second.x - 5.0, second.y), None);
        let (page, point) = layout.hit_nearest(second.x - 5.0, second.y + 48.0).unwrap();
        assert_eq!((page, point.x), (1, 0.0));
        let (x, y) = layout.to_document(1, Point::new(72.0, 36.0)).unwrap();
        assert!((x - (second.x + 96.0)).abs() < 0.01 && (y - (second.y + 48.0)).abs() < 0.01);
    }

    #[test]
    fn tiles_cover_the_visible_part_of_a_page() {
        let page = Area {
            x: 16.0,
            y: 16.0,
            width: 816.0,
            height: 1056.0,
        };
        let view = Area {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0,
        };
        let tiles = visible_tiles(&page, &view, 2.0);
        // 1632 x 1056 device pixels of the page are visible: 4 x 3 tiles.
        assert_eq!(tiles.len(), 12);
        let last_column = tiles.iter().map(|tile| tile.x).max().unwrap();
        assert_eq!(last_column, 1536);
        assert!(tiles.iter().all(|tile| tile.x as u32 + tile.width <= 1632));
        assert!(
            visible_tiles(
                &page,
                &Area {
                    x: 0.0,
                    y: 5000.0,
                    width: 10.0,
                    height: 10.0
                },
                1.0
            )
            .is_empty()
        );
    }
}
