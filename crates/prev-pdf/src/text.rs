//! Page text in reading order, and text selection between two points.

use std::borrow::Borrow;

use crate::geometry::{Point, Quad, Rect, Size};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub lines: Vec<TextLine>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub bounds: Rect,
    pub chars: Vec<TextChar>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub character: char,
    pub quad: Quad,
}

/// A position between characters: before `chars[offset]` of `lines[line]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Caret {
    pub line: usize,
    pub offset: usize,
}

/// One selected slice of a single line: `chars[start..end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineRange {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// Selected text as a half-open range of carets in reading order, or a list of
/// per-line slices when a 2D diagram/table drag skips unrelated off-lane text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub start: Caret,
    pub end: Caret,
    segments: Option<Vec<LineRange>>,
    same_row: bool,
}

impl Selection {
    pub fn range(start: Caret, end: Caret) -> Self {
        Self {
            start,
            end,
            segments: None,
            same_row: false,
        }
    }

    fn from_segments(segments: Vec<LineRange>, same_row: bool) -> Option<Self> {
        let first = segments.first()?;
        let last = segments.last()?;
        let start = Caret {
            line: first.line,
            offset: first.start,
        };
        let end = Caret {
            line: last.line,
            offset: last.end,
        };
        Some(Self {
            start,
            end,
            segments: Some(segments),
            same_row,
        })
    }

    pub fn is_empty(&self) -> bool {
        match &self.segments {
            Some(segments) => segments.iter().all(|seg| seg.start >= seg.end),
            None => self.start == self.end,
        }
    }
}

fn interval_gap(val: f32, lo: f32, hi: f32) -> f32 {
    if val < lo {
        lo - val
    } else if val > hi {
        val - hi
    } else {
        0.0
    }
}

/// Exact oriented convex-quad containment (works at 0°, 45°, 90°, 180°, 270°
/// and either CW or CCW winding so empty AABB corners of slanted diagram labels
/// never falsely match).
fn quad_contains_point(quad: Quad, point: Point) -> bool {
    let bounds = quad.bounds();
    if !bounds.contains(point) {
        return false;
    }
    let edges = [
        (quad.ul, quad.ur),
        (quad.ur, quad.lr),
        (quad.lr, quad.ll),
        (quad.ll, quad.ul),
    ];
    let scale = bounds.width().max(bounds.height()).max(1.0);
    let eps = 1e-3 * scale;
    let mut non_neg = true;
    let mut non_pos = true;
    for (a, b) in edges {
        let cross = (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x);
        if cross < -eps {
            non_neg = false;
        }
        if cross > eps {
            non_pos = false;
        }
    }
    non_neg || non_pos
}

#[derive(Clone, Copy)]
struct OrientedLine {
    /// Unit vector along the line's reading direction.
    u: (f32, f32),
    /// Unit vector perpendicular to `u`, pointing toward the next line below.
    d: (f32, f32),
    u_min: f32,
    u_max: f32,
    d_min: f32,
    d_max: f32,
    thickness: f32,
    d_mid: f32,
}

impl OrientedLine {
    fn from_line(line: &TextLine) -> Option<Self> {
        if line.chars.is_empty() {
            return None;
        }
        let u = TextLayout::line_direction(&line.chars);
        let d = TextLayout::line_down(&line.chars, u);
        let (u_min, u_max, d_min, d_max) = Self::extents(line, u, d, None);
        if !u_min.is_finite() || !d_min.is_finite() {
            return None;
        }
        Some(Self {
            u,
            d,
            u_min,
            u_max,
            d_min,
            d_max,
            thickness: (d_max - d_min).max(1.0),
            d_mid: 0.5 * (d_min + d_max),
        })
    }

    fn project(&self, p: Point) -> (f32, f32) {
        (p.x * self.u.0 + p.y * self.u.1, p.x * self.d.0 + p.y * self.d.1)
    }

    /// A line has already been measured in its own axes. Nearby angles can
    /// belong to the same paragraph, but only identical axes give the same box.
    fn extents(
        line: &TextLine,
        u: (f32, f32),
        d: (f32, f32),
        measured: Option<&Self>,
    ) -> (f32, f32, f32, f32) {
        if let Some(m) = measured
            && m.u == u && m.d == d
        {
            return (m.u_min, m.u_max, m.d_min, m.d_max);
        }
        let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
        for ch in &line.chars {
            let q = ch.quad;
            for p in [q.ul, q.ur, q.ll, q.lr] {
                let pu = p.x * u.0 + p.y * u.1;
                let pd = p.x * d.0 + p.y * d.1;
                u_min = u_min.min(pu);
                u_max = u_max.max(pu);
                d_min = d_min.min(pd);
                d_max = d_max.max(pd);
            }
        }
        (u_min, u_max, d_min, d_max)
    }

    fn project_line_extents(&self, line: &TextLine, measured: &Self) -> (f32, f32, f32, f32) {
        Self::extents(line, self.u, self.d, Some(measured))
    }

    fn distance_to(&self, p: Point) -> (f32, f32, f32) {
        let (pu, pd) = self.project(p);
        let along = interval_gap(pu, self.u_min, self.u_max);
        let cross = interval_gap(pd, self.d_min, self.d_max);
        let center_cross = (pd - self.d_mid).abs();
        (along, cross, center_cross)
    }
}

struct VisualBlock {
    lines: Vec<usize>,
    u: (f32, f32),
    d: (f32, f32),
    u_min: f32,
    u_max: f32,
    d_min: f32,
    d_max: f32,
    mean_thickness: f32,
    bounds: Rect,
    first_index: usize,
    is_horizontal: bool,
}

impl VisualBlock {
    fn distance_to(&self, p: Point) -> (f32, f32, f32) {
        let pu = p.x * self.u.0 + p.y * self.u.1;
        let pd = p.x * self.d.0 + p.y * self.d.1;
        let along = interval_gap(pu, self.u_min, self.u_max);
        let cross = interval_gap(pd, self.d_min, self.d_max);
        (along * along + cross * cross, along, cross)
    }
}

/// One Find match: a box for each line it spans, in reading order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hit {
    pub quads: Vec<Quad>,
    pub snippet: Snippet,
    pub from_ocr: bool,
}

/// The original spelling on either side of a Find mark. Kept with the
/// boxes so that a page arriving late can never shift a preview to another hit.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snippet {
    pub prefix: String,
    pub matched: String,
    pub suffix: String,
}

impl Hit {
    /// The smallest rectangle holding every line of the match.
    pub fn bounds(&self) -> Rect {
        let mut quads = self.quads.iter().map(Quad::bounds);
        let first = quads.next().unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        quads.fold(first, |all, rect| all.union(&rect))
    }

    /// Whether `other` covers nearly the same place: the same words drawn
    /// twice, which a reader sees once.
    pub fn same_place(&self, other: &Hit) -> bool {
        if self.quads.len() != other.quads.len() {
            return false;
        }
        self.quads.iter().zip(&other.quads).all(|(a, b)| {
            let (a, b) = (a.bounds(), b.bounds());
            let overlap_w = (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0);
            let overlap_h = (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0);
            let smaller = (a.width() * a.height()).min(b.width() * b.height());
            smaller > 0.0 && overlap_w * overlap_h >= 0.7 * smaller
        })
    }
}

impl From<Quad> for Hit {
    fn from(quad: Quad) -> Self {
        Hit { quads: vec![quad], ..Hit::default() }
    }
}

impl From<Rect> for Hit {
    fn from(rect: Rect) -> Self {
        Hit {
            quads: vec![rect.into()],
            ..Hit::default()
        }
    }
}

/// Read outwards from the match, stopping at the last whole word.
fn context_words(chars: impl Iterator<Item = char>, limit: usize) -> Vec<char> {
    let mut out = Vec::new();
    for ch in chars {
        let ch = if ch.is_whitespace() { ' ' } else { ch };
        if ch == ' ' && out.last() == Some(&' ') {
            continue;
        }
        if out.len() == limit {
            if ch != ' ' && out.last() != Some(&' ')
                && let Some(space) = out.iter().rposition(|&c| c == ' ')
            {
                out.truncate(space);
            }
            while out.last() == Some(&' ') {
                out.pop();
            }
            if !out.is_empty() {
                out.push('…');
            }
            break;
        }
        out.push(ch);
    }
    out
}

/// A selection index belongs to exactly one immutable page snapshot.
/// The snapshot prevents in-place changes, including rotation and reading
/// order normalization. Replacing it (also via Arc::make_mut) invalidates
/// the index without changing TextLayout's public construction API.
#[derive(Default)]
pub struct SelectionCache {
    page: Option<std::sync::Arc<TextLayout>>,
    index: std::sync::OnceLock<SelectionIndex>,
}

struct SelectionIndex {
    oriented: Vec<Option<OrientedLine>>,
    blocks: Vec<VisualBlock>,
    line_to_block: Vec<usize>,
}

impl SelectionCache {
    pub fn select(
        &mut self,
        page: &std::sync::Arc<TextLayout>,
        from: Point,
        to: Point,
    ) -> Option<Selection> {
        if !self
            .page
            .as_ref()
            .is_some_and(|old| std::sync::Arc::ptr_eq(old, page))
        {
            self.page = Some(page.clone());
            self.index.take();
        }
        let index = self.index.get_or_init(|| page.selection_index(true));
        page.select_indexed(index, from, to)
    }
}

/// A page with common line axes can be searched by vertical extent.
/// Mixed axes need the full projection test. Preserve source order for
/// ties, including candidates whose center distances differ by <0.5 pt.
struct VerticalIndex {
    order: Vec<(f32, usize)>,
    radius: f32,
}

impl VerticalIndex {
    fn new(lines: &[Option<OrientedLine>]) -> Option<Self> {
        let first = lines.iter().flatten().next()?;
        let mut order = Vec::new();
        let mut radius = 0_f32;
        for (i, line) in lines.iter().enumerate() {
            let Some(line) = line else { continue };
            if first.u != line.u || first.d != line.d || !line.d_mid.is_finite() {
                return None;
            }
            radius = radius.max(line.thickness);
            order.push((line.d_mid, i));
        }
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        Some(Self { order, radius })
    }

    fn nearby(&self, center: f32, distance: f32) -> &[(f32, usize)] {
        let lo = self
            .order
            .partition_point(|&(y, _)| y < center - distance - 1.);
        let hi = self
            .order
            .partition_point(|&(y, _)| y <= center + distance + 1.);
        &self.order[lo..hi]
    }
}

impl TextLayout {
    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.chars.is_empty())
    }

    /// True when enough of the page's letters are ones the file does not
    /// name (they read as U+FFFD) to be words worth reading from the
    /// picture of the page: at least four, and at least one letter in
    /// twenty. A few unnamed maths symbols are not worth it.
    pub fn has_unreadable(&self) -> bool {
        let (mut unreadable, mut letters) = (0usize, 0usize);
        for ch in self.lines.iter().flat_map(|line| line.chars.iter()) {
            if ch.character.is_whitespace() {
                continue;
            }
            letters += 1;
            if ch.character == '\u{FFFD}' {
                unreadable += 1;
            }
        }
        unreadable >= 4 && unreadable * 20 >= letters
    }

    /// Empty pages and tiny watermarks or page numbers can hide a scan.
    pub fn looks_scanned(&self) -> bool {
        self.non_whitespace_char_count() < 16
    }

    /// Find reads scans only when their own words did not match. On
    /// ordinary pages unreadable letters can add hits above a native hit.
    pub fn needs_reading(&self, matched: bool) -> bool {
        if self.looks_scanned() {
            !matched
        } else {
            self.has_unreadable()
        }
    }

    /// Number of non-whitespace characters on the page.
    pub fn non_whitespace_char_count(&self) -> usize {
        self.lines
            .iter()
            .flat_map(|line| line.chars.iter())
            .filter(|ch| !ch.character.is_whitespace())
            .count()
    }

    /// Every match of `needle` in reading order, matched as Find matches
    /// (see [`crate::find`]): one hit per match, with a box for each line it
    /// spans. Text drawn twice in the same place (a shadow, or fake bold
    /// drawn as two copies) gives one hit, not two.
    pub fn search(&self, needle: &str) -> Vec<Hit> {
        let Some(pattern) = crate::find::Pattern::new(needle) else {
            return Vec::new();
        };
        let units = self.find_units();
        let ranges = crate::find::find(&units, &pattern);
        let mut hits: Vec<Hit> = Vec::with_capacity(ranges.len());
        for range in ranges {
            // Most hits span one line. A wrapped phrase can still grow.
            let mut quads = Vec::with_capacity(1);
            let mut current: Option<(usize, Rect)> = None;
            for unit in &units[range.clone()] {
                let Some((line, index)) = unit.source else {
                    continue;
                };
                let ch = &self.lines[line].chars[index];
                if unit.joiner || ch.character.is_whitespace() {
                    continue;
                }
                let bounds = ch.quad.bounds();
                current = Some(match current {
                    Some((at, rect)) if at == line => (line, rect.union(&bounds)),
                    other => {
                        if let Some((_, rect)) = other {
                            quads.push(rect.into());
                        }
                        (line, bounds)
                    }
                });
            }
            if let Some((_, rect)) = current {
                quads.push(rect.into());
            }
            let mut hit = Hit { quads, ..Hit::default() };
            let Some(first) = hit.quads.first() else {
                continue;
            };
            // Each quad above is an axis-aligned rectangle. Duplicates
            // must overlap on their first line before any later lines matter.
            let duplicate = hits.iter().any(|earlier| {
                let other = &earlier.quads[0];
                other.lr.y > first.ul.y
                    && other.ul.y < first.lr.y
                    && other.lr.x > first.ul.x
                    && other.ul.x < first.lr.x
                    && earlier.same_place(&hit)
            });
            if !duplicate {
                hit.snippet = self.snippet(&units, range);
                hits.push(hit);
            }
        }
        hits
    }

    fn snippet(
        &self,
        units: &[crate::find::Unit<Option<(usize, usize)>>],
        range: std::ops::Range<usize>,
    ) -> Snippet {
        // Each folded unit points back to a glyph. Read just the nearby
        // units, skipping line-break hyphens and repeated units of a ligature.
        let original = |i: usize| {
            let unit = &units[i];
            if unit.joiner || (i > 0 && unit.source.is_some() && unit.source == units[i - 1].source) {
                return None;
            }
            Some(unit.source.map_or(' ', |(line, at)| self.lines[line].chars[at].character))
        };
        let mut start = range.start;
        while start > 0 && units[start].source.is_some() && units[start - 1].source == units[start].source {
            start -= 1;
        }
        let mut matched = String::new();
        for ch in (start..range.end).filter_map(original) {
            if ch.is_whitespace() {
                if !matched.ends_with(' ') {
                    matched.push(' ');
                }
            } else {
                matched.push(ch);
            }
        }
        let room = 56usize.saturating_sub(matched.chars().count());
        let before = (0..start).rev().filter_map(original);
        let after = (range.end..units.len()).filter_map(original);
        let mut prefix = context_words(before.clone(), room / 2);
        let suffix = context_words(after, room.saturating_sub(prefix.len()));
        if suffix.len() < room / 2 {
            prefix = context_words(before, room - suffix.len());
        }
        Snippet {
            prefix: prefix.into_iter().rev().collect(),
            matched,
            suffix: suffix.into_iter().collect(),
        }
    }

    /// The page's characters folded for Find, in reading order, with a
    /// space between lines. A hyphen ending a line before a line that
    /// starts with a letter, and the break after it, are joiners.
    fn find_units(&self) -> Vec<crate::find::Unit<Option<(usize, usize)>>> {
        use crate::find::{Unit, fold};
        // One unit per letter and line break is a close estimate even
        // when folding drops soft hyphens or expands a ligature.
        let capacity = self.lines.iter().map(|line| line.chars.len() + 1).sum();
        let mut units: Vec<Unit<Option<(usize, usize)>>> = Vec::with_capacity(capacity);
        // A soft hyphen (U+00AD) marks a word broken across lines; Find
        // drops it, so remember it to join the word's two halves.
        let mut soft_hyphen = false;
        for (line_index, line) in self.lines.iter().enumerate() {
            let Some(first) = line.chars.iter().find(|ch| !ch.character.is_whitespace()) else {
                continue;
            };
            if !units.is_empty() {
                let last = units.iter().rposition(|unit| unit.ch != ' ');
                let soft = soft_hyphen && first.character.is_alphabetic();
                let hyphenated = soft
                    || last.is_some_and(|last| {
                        units[last].ch == '-' && first.character.is_alphabetic()
                    });
                if hyphenated
                    && !soft
                    && let Some(last) = last
                {
                    for unit in &mut units[last..] {
                        unit.joiner = true;
                    }
                }
                units.push(Unit {
                    ch: ' ',
                    source: None,
                    joiner: hyphenated,
                });
            }
            soft_hyphen = line
                .chars
                .iter()
                .rev()
                .find(|ch| !ch.character.is_whitespace())
                .is_some_and(|ch| ch.character == '\u{AD}');
            for (index, ch) in line.chars.iter().enumerate() {
                fold(ch.character, &mut |folded| {
                    units.push(Unit {
                        ch: folded,
                        source: Some((line_index, index)),
                        joiner: false,
                    })
                });
            }
        }
        units
    }

    /// Turns every letter and line on a page of `size` clockwise by
    /// `quarter_turns`, as the page itself would turn.
    pub fn turn(&mut self, size: Size, quarter_turns: i32) {
        let mut size = size;
        for _ in 0..quarter_turns.rem_euclid(4) {
            let height = size.height;
            let point = |p: Point| Point::new(height - p.y, p.x);
            for line in &mut self.lines {
                for ch in &mut line.chars {
                    ch.quad = Quad {
                        ul: point(ch.quad.ul),
                        ur: point(ch.quad.ur),
                        ll: point(ch.quad.ll),
                        lr: point(ch.quad.lr),
                    };
                }
                let b = line.bounds;
                line.bounds = Rect::new(height - b.y1, b.x0, height - b.y0, b.x1);
            }
            size = Size::new(size.height, size.width);
        }
    }

    /// How many quarter turns clockwise would make most of the text run
    /// left to right: 0 for an ordinary page, 3 for text running down the
    /// page, 2 for text upside down, 1 for text running up.
    pub fn quarter_turns_to_level(&self) -> i32 {
        let (mut right, mut down) = (0.0f32, 0.0f32);
        for ch in self.lines.iter().flat_map(|line| line.chars.iter()) {
            if ch.character.is_whitespace() {
                continue;
            }
            let (dx, dy) = (ch.quad.ur.x - ch.quad.ul.x, ch.quad.ur.y - ch.quad.ul.y);
            let length = (dx * dx + dy * dy).sqrt();
            if length > 0.0 {
                right += dx / length;
                down += dy / length;
            }
        }
        if right.abs() >= down.abs() {
            if right >= 0.0 { 0 } else { 2 }
        } else if down > 0.0 {
            3
        } else {
            1
        }
    }

    /// Reconciles raw PDF content-stream order with visual reading order:
    /// 1. Folds floating inline fragments (such as superscripts, badges, or
    ///    overlay symbols emitted in a later layer) into their visual line.
    /// 2. Orders lines top-to-bottom within any horizontally overlapping lane
    ///    while preserving multi-column reading order.
    /// 3. Keeps one copy of letters printed over themselves.
    pub fn normalize_reading_order(&mut self) {
        if self.lines.len() > 1 {
            self.merge_inline_fragments();
            self.sort_columns_top_to_bottom();
        }
        self.drop_overprinted_letters();
    }

    /// Keeps one copy of a letter printed over itself: some PDFs make
    /// bold by drawing the same words twice a hair apart, which would
    /// otherwise read (and be found and copied) as "bboolldd".
    fn drop_overprinted_letters(&mut self) {
        for line in &mut self.lines {
            let mut kept: Vec<TextChar> = Vec::with_capacity(line.chars.len());
            for ch in line.chars.drain(..) {
                let bounds = ch.quad.bounds();
                let overprinted = kept.iter().rev().take(4).any(|earlier| {
                    if earlier.character != ch.character {
                        return false;
                    }
                    let other = earlier.quad.bounds();
                    let across = (bounds.x1.min(other.x1) - bounds.x0.max(other.x0)).max(0.0);
                    let down = (bounds.y1.min(other.y1) - bounds.y0.max(other.y0)).max(0.0);
                    let narrower = bounds.width().min(other.width());
                    let shorter = bounds.height().min(other.height());
                    narrower > 0.0
                        && shorter > 0.0
                        && across >= 0.8 * narrower
                        && down >= 0.5 * shorter
                });
                if !overprinted {
                    kept.push(ch);
                }
            }
            line.chars = kept;
        }
    }

    fn is_horizontal(line: &TextLine) -> bool {
        let mut horiz = 0usize;
        let mut vert = 0usize;
        for ch in &line.chars {
            let dx = (ch.quad.ur.x - ch.quad.ul.x).abs();
            let dy = (ch.quad.ur.y - ch.quad.ul.y).abs();
            if dx >= dy {
                horiz += 1;
            } else {
                vert += 1;
            }
        }
        horiz > vert
    }

    /// Set level, give or take a slight skew: lines at a slant (labels
    /// drawn at 45° along a diagram) have tall square outlines that would
    /// otherwise look like one row and be shuffled together.
    fn is_level(line: &TextLine) -> bool {
        let (mut across, mut down) = (0.0f32, 0.0f32);
        for ch in &line.chars {
            across += (ch.quad.ur.x - ch.quad.ul.x).abs();
            down += (ch.quad.ur.y - ch.quad.ul.y).abs();
        }
        down <= 0.25 * across
    }

    fn merge_inline_fragments(&mut self) {
        let is_rtl = |line: &TextLine| {
            line.chars.len() >= 2
                && line.chars.first().unwrap().quad.bounds().center().x
                    > line.chars.last().unwrap().quad.bounds().center().x
        };
        let horiz_gap = |a: Rect, b: Rect| {
            if b.x0 > a.x1 {
                b.x0 - a.x1
            } else if a.x0 > b.x1 {
                a.x0 - b.x1
            } else {
                0.0
            }
        };
        let same_row = |host: Rect, cand: Rect| {
            let h_host = (host.y1 - host.y0).max(1.0);
            let h_cand = (cand.y1 - cand.y0).max(1.0);
            let overlap = (host.y1.min(cand.y1) - host.y0.max(cand.y0)).max(0.0);
            if overlap >= 0.4 * h_host.min(h_cand) {
                return true;
            }
            let mid = (cand.y0 + cand.y1) * 0.5;
            h_cand <= h_host * 1.1
                && mid >= host.y0 - 0.35 * h_host
                && mid <= host.y1 + 0.15 * h_host
        };
        // At most a letter's worth of the two lines' widths overlaps.
        let beside = |host: Rect, cand: Rect| {
            let across = (host.x1.min(cand.x1) - host.x0.max(cand.x0)).max(0.0);
            let tall = (host.y1 - host.y0).min(cand.y1 - cand.y0).max(1.0);
            across <= 0.6 * tall
        };
        // Some letter of one line stands over a letter of the other, side
        // by side or one above the other, so sorting them left to right
        // would interleave them. (A raised or lowered mark sits after its
        // letter, not over it.)
        let letters_collide = |host: &TextLine, cand: &TextLine| {
            let boxes = |line: &TextLine| {
                let mut boxes: Vec<Rect> = line
                    .chars
                    .iter()
                    .filter(|ch| !ch.character.is_whitespace())
                    .map(|ch| ch.quad.bounds())
                    .collect();
                boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
                boxes
            };
            let (host, cand) = (boxes(host), boxes(cand));
            let widest = host.iter().map(|b| b.width()).fold(0.0f32, f32::max);
            cand.iter().any(|letter| {
                let from = host.partition_point(|b| b.x0 < letter.x0 - widest);
                host[from..]
                    .iter()
                    .take_while(|b| b.x0 < letter.x1)
                    .any(|b| {
                        let across = b.x1.min(letter.x1) - b.x0.max(letter.x0);
                        across > 0.3 * b.width().min(letter.width())
                    })
            })
        };
        // Lines of very different heights: the shorter must be a mark.
        let small_beside_tall = |host: &TextLine, cand: &TextLine| {
            let (h_host, h_cand) = (host.bounds.height(), cand.bounds.height());
            let shorter = if h_host < h_cand { host } else { cand };
            h_host.max(h_cand) <= 1.8 * h_host.min(h_cand).max(1.0)
                || shorter
                    .chars
                    .iter()
                    .filter(|ch| !ch.character.is_whitespace())
                    .count()
                    <= 3
        };
        // Most of the shorter line's height is shared.
        let level = |host: Rect, cand: Rect| {
            let down = (host.y1.min(cand.y1) - host.y0.max(cand.y0)).max(0.0);
            let tall = (host.y1 - host.y0).min(cand.y1 - cand.y0).max(1.0);
            down >= 0.7 * tall
        };

        loop {
            let mut merged_any = false;
            let mut kept: Vec<TextLine> = Vec::with_capacity(self.lines.len());
            for cand in std::mem::take(&mut self.lines) {
                if cand.chars.is_empty() || !Self::is_level(&cand) {
                    kept.push(cand);
                    continue;
                }
                let cand_rtl = is_rtl(&cand);
                let cand_mid_y = (cand.bounds.y0 + cand.bounds.y1) * 0.5;
                let target = kept
                    .iter()
                    .enumerate()
                    .filter(|(_, host)| {
                        if host.chars.is_empty() || !Self::is_level(host) {
                            return false;
                        }
                        if cand.chars.len() > 1 && host.chars.len() > 1 && cand_rtl != is_rtl(host)
                        {
                            return false;
                        }
                        if !same_row(host.bounds, cand.bounds) {
                            return false;
                        }
                        // Lines spanning the same stretch of the page are
                        // separate lines unless they share a baseline: slides
                        // set tightly enough that one line's box reaches into
                        // the next would otherwise read as their letters
                        // shuffled together.
                        if !beside(host.bounds, cand.bounds) && !level(host.bounds, cand.bounds) {
                            return false;
                        }
                        // Beside a much taller letter, such as a drop-cap
                        // section number spanning two lines, only a short
                        // mark (a footnote number, a "+") joins: whole lines
                        // of text beside it stay lines of their own.
                        if !small_beside_tall(host, &cand) {
                            return false;
                        }
                        // Joining lines whose letters stand over one another
                        // would shuffle them together ("aciRd)CHO").
                        if letters_collide(host, &cand) {
                            return false;
                        }
                        let h_host = (host.bounds.y1 - host.bounds.y0).max(1.0);
                        // Stay well below table-cell and column gutters so separate
                        // cells/columns are never merged, while still catching inline
                        // superscripts and single-space-separated deferred spans.
                        let max_gap = (h_host * 0.65).clamp(4.0, 9.0);
                        horiz_gap(host.bounds, cand.bounds) <= max_gap
                    })
                    .min_by(|(_, a), (_, b)| {
                        let key = |h: &TextLine| {
                            let gap = horiz_gap(h.bounds, cand.bounds);
                            let dy = ((h.bounds.y0 + h.bounds.y1) * 0.5 - cand_mid_y).abs();
                            (gap, dy)
                        };
                        key(a)
                            .partial_cmp(&key(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(index, _)| index);

                if let Some(index) = target {
                    let host = &mut kept[index];
                    let h_host = (host.bounds.y1 - host.bounds.y0).max(1.0);
                    let rtl = if host.chars.len() >= 2 {
                        is_rtl(host)
                    } else {
                        cand_rtl
                    };
                    let mut tagged: Vec<(TextChar, bool)> = host
                        .chars
                        .drain(..)
                        .map(|ch| (ch, false))
                        .chain(cand.chars.into_iter().map(|ch| (ch, true)))
                        .collect();
                    tagged.sort_by(|(a, _), (b, _)| {
                        let ax = a.quad.bounds().center().x;
                        let bx = b.quad.bounds().center().x;
                        if rtl {
                            bx.total_cmp(&ax)
                        } else {
                            ax.total_cmp(&bx)
                        }
                    });
                    // Preserve word boundaries when two visually spaced runs merge.
                    let space_threshold = (h_host * 0.18).max(1.5);
                    let mut merged = Vec::with_capacity(tagged.len() + 2);
                    for (idx, (ch, from_cand)) in tagged.iter().copied().enumerate() {
                        if idx > 0 {
                            let (prev, prev_from_cand) = tagged[idx - 1];
                            if prev_from_cand != from_cand
                                && !prev.character.is_whitespace()
                                && !ch.character.is_whitespace()
                            {
                                let pb = prev.quad.bounds();
                                let cb = ch.quad.bounds();
                                let (gap, sx0, sx1) = if rtl {
                                    (pb.x0 - cb.x1, cb.x1, pb.x0)
                                } else {
                                    (cb.x0 - pb.x1, pb.x1, cb.x0)
                                };
                                let both_word_side = prev.character.is_alphanumeric()
                                    && ch.character.is_alphanumeric();
                                let punct_then_word = !prev.character.is_alphanumeric()
                                    && ch.character.is_alphanumeric();
                                if gap >= space_threshold && (both_word_side || punct_then_word) {
                                    merged.push(TextChar {
                                        character: ' ',
                                        quad: Rect::new(
                                            sx0,
                                            pb.y0.min(cb.y0),
                                            sx1,
                                            pb.y1.max(cb.y1),
                                        )
                                        .into(),
                                    });
                                }
                            }
                        }
                        merged.push(ch);
                    }
                    host.chars = merged;
                    host.bounds = host.bounds.union(&cand.bounds);
                    merged_any = true;
                } else {
                    kept.push(cand);
                }
            }
            self.lines = kept;
            if !merged_any {
                break;
            }
        }
    }

    fn sort_columns_top_to_bottom(&mut self) {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;

        let n = self.lines.len();
        if n <= 1 {
            return;
        }
        let oriented = self.oriented_lines();
        let blocks = self.build_visual_blocks(&oriented, 1.05, 2.1);
        let m = blocks.len();
        if m <= 1 {
            if let Some(only) = blocks.into_iter().next() {
                let mut slots: Vec<Option<TextLine>> = self.lines.drain(..).map(Some).collect();
                self.lines = only
                    .lines
                    .into_iter()
                    .filter_map(|index| slots[index].take())
                    .collect();
            }
            return;
        }
        let mut adj = vec![Vec::new(); m];
        let mut in_degree = vec![0usize; m];
        for i in 0..m {
            if !blocks[i].is_horizontal {
                continue;
            }
            let a = blocks[i].bounds;
            let ya = (a.y0 + a.y1) * 0.5;
            let wa = (a.x1 - a.x0).max(0.0);
            for j in (i + 1)..m {
                if !blocks[j].is_horizontal {
                    continue;
                }
                let b = blocks[j].bounds;
                let wb = (b.x1 - b.x0).max(0.0);
                let x_overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
                let min_overlap = (wa.min(wb) * 0.1).min(1.0);
                if x_overlap <= min_overlap {
                    continue;
                }
                let yb = (b.y0 + b.y1) * 0.5;
                let tol = 0.25 * blocks[i].mean_thickness.min(blocks[j].mean_thickness);
                if ya + tol < yb {
                    adj[i].push(j);
                    in_degree[j] += 1;
                } else if yb + tol < ya {
                    adj[j].push(i);
                    in_degree[i] += 1;
                }
            }
        }

        let mut ready: BinaryHeap<Reverse<(usize, usize)>> = in_degree
            .iter()
            .enumerate()
            .filter_map(|(index, &deg)| {
                (deg == 0).then_some(Reverse((blocks[index].first_index, index)))
            })
            .collect();
        let mut block_order = Vec::with_capacity(m);
        while let Some(Reverse((_, u))) = ready.pop() {
            block_order.push(u);
            for &v in &adj[u] {
                in_degree[v] -= 1;
                if in_degree[v] == 0 {
                    ready.push(Reverse((blocks[v].first_index, v)));
                }
            }
        }
        if block_order.len() != m {
            for (index, &deg) in in_degree.iter().enumerate() {
                if deg > 0 {
                    block_order.push(index);
                }
            }
        }
        let mut slots: Vec<Option<TextLine>> = self.lines.drain(..).map(Some).collect();
        self.lines = block_order
            .into_iter()
            .flat_map(|bi| blocks[bi].lines.iter().copied())
            .filter_map(|index| slots[index].take())
            .collect();
    }

    /// Whether `point` is over a character, for the text cursor.
    pub fn is_over_text(&self, point: Point) -> bool {
        self.lines
            .iter()
            .filter(|line| line.bounds.contains(point))
            .any(|line| {
                line.chars
                    .iter()
                    .any(|char| quad_contains_point(char.quad, point))
            })
    }

    fn line_direction(chars: &[TextChar]) -> (f32, f32) {
        let first = chars[0].quad.bounds().center();
        let last = chars[chars.len() - 1].quad.bounds().center();
        let (vx, vy) = (last.x - first.x, last.y - first.y);
        let len = vx.hypot(vy);
        if len > 0.5 {
            (vx / len, vy / len)
        } else {
            let q = chars[0].quad;
            let (qx, qy) = (q.ur.x - q.ul.x, q.ur.y - q.ul.y);
            let qlen = qx.hypot(qy);
            if qlen > 0.5 {
                (qx / qlen, qy / qlen)
            } else {
                (1.0, 0.0)
            }
        }
    }

    fn line_down(chars: &[TextChar], u: (f32, f32)) -> (f32, f32) {
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for ch in chars {
            sx += ch.quad.ll.x - ch.quad.ul.x;
            sy += ch.quad.ll.y - ch.quad.ul.y;
        }
        let dot = sx * u.0 + sy * u.1;
        let (ox, oy) = (sx - dot * u.0, sy - dot * u.1);
        let len = ox.hypot(oy);
        if len > 0.5 {
            (ox / len, oy / len)
        } else {
            (-u.1, u.0)
        }
    }

    fn oriented_lines(&self) -> Vec<Option<OrientedLine>> {
        self.lines.iter().map(OrientedLine::from_line).collect()
    }

    /// Groups closely stacked, same-orientation lines belonging to the same
    /// paragraph, column, or diagram callout box into 1-to-1 vertical chains.
    /// Keeps side-by-side diagram labels, spanning titles/footers, and rotated
    /// axis labels as separate blocks so selection and reading order never
    /// interleave unrelated diagram boxes.
    fn build_visual_blocks(
        &self,
        oriented: &[Option<OrientedLine>],
        max_gap_ratio: f32,
        max_center_ratio: f32,
    ) -> Vec<VisualBlock> {
        self.group_lines(oriented, max_gap_ratio, max_center_ratio, true)
    }

    fn group_lines(
        &self,
        oriented: &[Option<OrientedLine>],
        max_gap_ratio: f32,
        max_center_ratio: f32,
        indexed: bool,
    ) -> Vec<VisualBlock> {
        let vertical = indexed.then(|| VerticalIndex::new(oriented)).flatten();
        let n = self.lines.len();
        let mut next: Vec<Option<(usize, f32, f32)>> = vec![None; n];
        let mut prev: Vec<Option<(usize, f32, f32)>> = vec![None; n];

        let same_orientation = |a: &OrientedLine, b: &OrientedLine| {
            a.u.0 * b.u.0 + a.u.1 * b.u.1 > 0.95 && a.d.0 * b.d.0 + a.d.1 * b.d.1 > 0.95
        };

        let spans_two_columns = |wide_idx: usize,
                                 wide: &OrientedLine,
                                 narrow_idx: usize,
                                 n_u_min: f32,
                                 n_u_max: f32,
                                 n_d_min: f32,
                                 n_d_max: f32,
                                 n_d_mid: f32,
                                 max_h: f32| {
            let row = vertical.as_ref().map(|v| v.nearby(n_d_mid, v.radius * 2.));
            for pos in 0..row.map_or(n, |r| r.len()) {
                let c_idx = row.map_or(pos, |r| r[pos].1);
                let oc = &oriented[c_idx];
                if c_idx == wide_idx || c_idx == narrow_idx {
                    continue;
                }
                let Some(oc) = oc else {
                    continue;
                };
                if !same_orientation(wide, oc) {
                    continue;
                }
                let (cu_min, cu_max, cd_min, cd_max) = wide.project_line_extents(&self.lines[c_idx], oc);
                let cd_mid = 0.5 * (cd_min + cd_max);
                let same_row = (cd_min < n_d_max && cd_max > n_d_min)
                    || (cd_mid - n_d_mid).abs() <= 0.5 * max_h;
                if !same_row {
                    continue;
                }
                let disjoint_from_narrow = cu_max <= n_u_min || cu_min >= n_u_max;
                let overlaps_wide = wide.u_max.min(cu_max) - wide.u_min.max(cu_min) > 0.0;
                if disjoint_from_narrow && overlaps_wide {
                    return true;
                }
            }
            false
        };

        let mut candidates = Vec::new();
        for a_idx in 0..n {
            let Some(oa) = oriented[a_idx] else {
                continue;
            };
            let a_w = (oa.u_max - oa.u_min).max(1.0);
            let a_u_mid = 0.5 * (oa.u_min + oa.u_max);
            candidates.clear();
            if let Some(v) = &vertical {
                candidates.extend(
                    v.nearby(oa.d_mid, max_center_ratio * v.radius)
                        .iter()
                        .map(|&(_, i)| i),
                );
                candidates.sort_unstable();
            } else {
                candidates.extend(0..n);
            }
            for &b_idx in &candidates {
                if a_idx == b_idx {
                    continue;
                }
                let Some(ob) = oriented[b_idx] else {
                    continue;
                };
                if !same_orientation(&oa, &ob) {
                    continue;
                }
                let min_h = oa.thickness.min(ob.thickness);
                let max_h = oa.thickness.max(ob.thickness);
                if max_h > 1.8 * min_h {
                    continue;
                }
                let (bu_min, bu_max, bd_min, bd_max) = oa.project_line_extents(&self.lines[b_idx], &ob);
                let bd_mid = 0.5 * (bd_min + bd_max);
                let center_dy = bd_mid - oa.d_mid;
                if center_dy <= 0.35 * min_h || bd_min < oa.d_min - 0.15 * min_h {
                    continue;
                }
                let gap = (bd_min - oa.d_max).max(0.0);
                if gap > max_gap_ratio * max_h || center_dy > max_center_ratio * max_h {
                    continue;
                }
                let b_w = (bu_max - bu_min).max(1.0);
                let b_u_mid = 0.5 * (bu_min + bu_max);
                let overlap = oa.u_max.min(bu_max) - oa.u_min.max(bu_min);
                if overlap <= 0.0 {
                    continue;
                }
                let aligned = (oa.u_min - bu_min).abs() <= 2.0 * max_h
                    || (oa.u_max - bu_max).abs() <= 2.0 * max_h
                    || (a_u_mid - b_u_mid).abs() <= 1.5 * max_h
                    || overlap >= 0.5 * a_w.max(b_w);
                if !aligned {
                    continue;
                }
                let (au_min, au_max, ad_min, ad_max) = ob.project_line_extents(&self.lines[a_idx], &oa);
                let ad_mid = 0.5 * (ad_min + ad_max);
                if spans_two_columns(a_idx, &oa, b_idx, bu_min, bu_max, bd_min, bd_max, bd_mid, max_h)
                    || spans_two_columns(
                        b_idx, &ob, a_idx, au_min, au_max, ad_min, ad_max, ad_mid, max_h,
                    )
                {
                    continue;
                }
                let better = |cur: Option<(usize, f32, f32)>| match cur {
                    None => true,
                    Some((_, cur_dy, cur_ov)) => {
                        center_dy + 0.5 < cur_dy
                            || ((center_dy - cur_dy).abs() <= 0.5 && overlap > cur_ov)
                    }
                };
                if better(next[a_idx]) {
                    next[a_idx] = Some((b_idx, center_dy, overlap));
                }
                if better(prev[b_idx]) {
                    prev[b_idx] = Some((a_idx, center_dy, overlap));
                }
            }
        }

        // Keep only mutual 1-to-1 links so chains never branch or merge columns.
        let mut link_next: Vec<Option<usize>> = vec![None; n];
        let mut has_prev = vec![false; n];
        for a_idx in 0..n {
            if let Some((b_idx, _, _)) = next[a_idx]
                && prev[b_idx].is_some_and(|(p, _, _)| p == a_idx)
            {
                link_next[a_idx] = Some(b_idx);
                has_prev[b_idx] = true;
            }
        }

        let mut visited = vec![false; n];
        let mut blocks = Vec::new();
        for start in 0..n {
            if visited[start] || has_prev[start] {
                continue;
            }
            let mut chain = Vec::new();
            let mut cur = Some(start);
            while let Some(idx) = cur {
                if visited[idx] {
                    break;
                }
                visited[idx] = true;
                chain.push(idx);
                cur = link_next[idx];
            }
            blocks.push(self.make_visual_block(chain, oriented));
        }
        // Defensively collect any remaining lines (cannot happen for strict `d_mid`).
        for (idx, seen) in visited.iter().enumerate() {
            if !seen {
                blocks.push(self.make_visual_block(vec![idx], oriented));
            }
        }
        blocks
    }

    fn make_visual_block(
        &self,
        lines: Vec<usize>,
        oriented: &[Option<OrientedLine>],
    ) -> VisualBlock {
        let first_index = lines.iter().copied().min().unwrap_or(0);
        let first_o = lines.iter().find_map(|&idx| oriented[idx]);
        let (u, d) = first_o.map_or(((1.0, 0.0), (0.0, 1.0)), |o| (o.u, o.d));
        let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut thickness_sum = 0.0f32;
        let mut thickness_count = 0usize;
        let mut bounds: Option<Rect> = None;
        let mut horizontal_count = 0usize;
        let mut non_empty_count = 0usize;
        for &idx in &lines {
            let line = &self.lines[idx];
            if line.chars.is_empty() {
                continue;
            }
            non_empty_count += 1;
            if Self::is_horizontal(line) {
                horizontal_count += 1;
            }
            bounds = Some(match bounds {
                Some(acc) => acc.union(&line.bounds),
                None => line.bounds,
            });
            if let Some(o) = oriented[idx] {
                thickness_sum += o.thickness;
                thickness_count += 1;
            }
            let (left, right, top, bottom) =
                OrientedLine::extents(line, u, d, oriented[idx].as_ref());
            u_min = u_min.min(left);
            u_max = u_max.max(right);
            d_min = d_min.min(top);
            d_max = d_max.max(bottom);
        }
        if !u_min.is_finite() {
            u_min = 0.0;
            u_max = 0.0;
            d_min = 0.0;
            d_max = 0.0;
        }
        VisualBlock {
            lines,
            u,
            d,
            u_min,
            u_max,
            d_min,
            d_max,
            mean_thickness: if thickness_count > 0 {
                (thickness_sum / thickness_count as f32).max(1.0)
            } else {
                1.0
            },
            bounds: bounds.unwrap_or_default(),
            first_index,
            is_horizontal: non_empty_count > 0 && horizontal_count * 2 >= non_empty_count,
        }
    }

    fn caret_on_line(&self, line: usize, point: Point) -> Caret {
        let chars = &self.lines[line].chars;
        if chars.is_empty() {
            return Caret { line, offset: 0 };
        }
        let first = chars[0].quad.bounds().center();
        let (ux, uy) = Self::line_direction(chars);
        let proj = |p: Point| (p.x - first.x) * ux + (p.y - first.y) * uy;
        let target = proj(point);
        let offset = chars
            .iter()
            .position(|char| proj(char.quad.bounds().center()) > target)
            .unwrap_or(chars.len());
        Caret { line, offset }
    }

    /// Resolves `point` to the best line index and whether `point` directly hit
    /// a character quad or tight oriented line strip (as opposed to snapping
    /// from surrounding whitespace).
    fn hit_line(&self, point: Point, oriented: &[Option<OrientedLine>]) -> Option<(usize, bool)> {
        // Tier 0: direct hit inside an oriented character quad. When multiple
        // tight or overlapping lines contain `point`, prefer the one whose
        // baseline center (then hit character center) is closest.
        let mut best_char: Option<(usize, f32, f32)> = None;
        for (idx, line) in self.lines.iter().enumerate() {
            if line.chars.is_empty() || !line.bounds.contains(point) {
                continue;
            }
            let Some(o) = oriented[idx] else {
                continue;
            };
            let mut min_char_d2: Option<f32> = None;
            for ch in &line.chars {
                if quad_contains_point(ch.quad, point) {
                    let c = ch.quad.bounds().center();
                    let d2 = (point.x - c.x).powi(2) + (point.y - c.y).powi(2);
                    min_char_d2 = Some(min_char_d2.map_or(d2, |prev| prev.min(d2)));
                }
            }
            if let Some(char_d2) = min_char_d2 {
                let (_, _, center_cross) = o.distance_to(point);
                let replace = best_char.is_none_or(|(_, best_cc, best_d2)| {
                    center_cross + 0.25 < best_cc
                        || ((center_cross - best_cc).abs() <= 0.25 && char_d2 < best_d2)
                });
                if replace {
                    best_char = Some((idx, center_cross, char_d2));
                }
            }
        }
        if let Some((idx, _, _)) = best_char {
            return Some((idx, true));
        }

        // Tier 1: inside a line's tight oriented strip (spaces or tiny kerning
        // gaps inside a line, without letting slanted AABB corners hijack hits).
        let mut best_strip: Option<(usize, f32, f32)> = None;
        for (idx, o) in oriented.iter().enumerate() {
            let Some(o) = o else {
                continue;
            };
            let (along, cross, center_cross) = o.distance_to(point);
            if along == 0.0 && cross == 0.0 {
                let char_d2 = self.lines[idx]
                    .chars
                    .iter()
                    .map(|ch| {
                        let c = ch.quad.bounds().center();
                        (point.x - c.x).powi(2) + (point.y - c.y).powi(2)
                    })
                    .fold(f32::INFINITY, f32::min);
                let replace = best_strip.is_none_or(|(_, best_cc, best_d2)| {
                    center_cross + 0.25 < best_cc
                        || ((center_cross - best_cc).abs() <= 0.25 && char_d2 < best_d2)
                });
                if replace {
                    best_strip = Some((idx, center_cross, char_d2));
                }
            }
        }
        if let Some((idx, _, _)) = best_strip {
            return Some((idx, true));
        }

        None
    }

    fn nearest_line_in_block(
        &self,
        block: &VisualBlock,
        oriented: &[Option<OrientedLine>],
        point: Point,
    ) -> Option<usize> {
        block
            .lines
            .iter()
            .copied()
            .filter_map(|idx| {
                let o = oriented[idx]?;
                let (along, cross, center_cross) = o.distance_to(point);
                Some((idx, (cross, along, center_cross)))
            })
            .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(idx, _)| idx)
    }

    fn nearest_block_for_point(
        &self,
        blocks: &[VisualBlock],
        oriented: &[Option<OrientedLine>],
        point: Point,
    ) -> Option<usize> {
        blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| block.lines.iter().any(|&idx| oriented[idx].is_some()))
            .min_by(|(_, a), (_, b)| {
                let key = |block: &VisualBlock| {
                    let (block_d2, _, _) = block.distance_to(point);
                    let line_d2 = block
                        .lines
                        .iter()
                        .filter_map(|&idx| oriented[idx])
                        .map(|o| {
                            let (along, cross, _) = o.distance_to(point);
                            along * along + cross * cross
                        })
                        .fold(f32::INFINITY, f32::min);
                    (block_d2, line_d2)
                };
                key(a)
                    .partial_cmp(&key(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(bi, _)| bi)
    }

    /// The caret nearest to `point`: on the closest line, before the first
    /// character whose center lies ahead of `point` along that line's reading
    /// direction (supporting upright 0°, upside-down 180°, slanted diagram
    /// labels, and rotated 90°/270° vertical lines equally).
    pub fn caret_at(&self, point: Point) -> Option<Caret> {
        let oriented = self.oriented_lines();
        if let Some((line, _)) = self.hit_line(point, &oriented) {
            return Some(self.caret_on_line(line, point));
        }
        let line = self.nearest_line_with(point, &oriented)?;
        Some(self.caret_on_line(line, point))
    }

    fn nearest_line_with(&self, point: Point, oriented: &[Option<OrientedLine>]) -> Option<usize> {
        let blocks = self.build_visual_blocks(oriented, 1.15, 2.2);
        let bi = self.nearest_block_for_point(&blocks, oriented, point)?;
        self.nearest_line_in_block(&blocks[bi], oriented, point)
    }

    /// Text between `from` (drag anchor) and `to` (drag focus), smoothly
    /// handling 2D diagrams, multi-line callout boxes, rotated/slanted labels,
    /// and standard prose alike.
    pub fn select(&self, from: Point, to: Point) -> Option<Selection> {
        self.select_indexed(&self.selection_index(true), from, to)
    }

    fn selection_index(&self, indexed: bool) -> SelectionIndex {
        let oriented = self.oriented_lines();
        let blocks = self.group_lines(&oriented, 1.15, 2.2, indexed);
        let mut line_to_block = vec![0usize; self.lines.len()];
        for (bi, block) in blocks.iter().enumerate() {
            for &li in &block.lines {
                line_to_block[li] = bi;
            }
        }

        SelectionIndex {
            oriented,
            blocks,
            line_to_block,
        }
    }

    fn select_indexed(&self, index: &SelectionIndex, from: Point, to: Point) -> Option<Selection> {
        let SelectionIndex {
            oriented,
            blocks,
            line_to_block,
        } = index;
        if blocks.is_empty() {
            return None;
        }
        let (a_line, a_direct) = match self.hit_line(from, oriented) {
            Some(hit) => hit,
            None => {
                let bi = self.nearest_block_for_point(blocks, oriented, from)?;
                let line = self.nearest_line_in_block(&blocks[bi], oriented, from)?;
                (line, false)
            }
        };
        let a_block = line_to_block[a_line];
        let a_caret = self.caret_on_line(a_line, from);

        let b_line = match self.hit_line(to, oriented) {
            Some((line, _)) => line,
            None => {
                let nearest_bi = self.nearest_block_for_point(blocks, oriented, to)?;
                let ab = &blocks[a_block];
                let (a_dist_sq, _, _) = ab.distance_to(from);
                let anchor_near_block = a_direct || a_dist_sq <= (1.5 * ab.mean_thickness).powi(2);
                let (_, _, focus_cross_a) = ab.distance_to(to);
                let mut chosen_bi = nearest_bi;
                if anchor_near_block
                    && nearest_bi != a_block
                    && focus_cross_a <= 0.75 * ab.mean_thickness
                {
                    let nb = &blocks[nearest_bi];
                    let (nb_dist_sq, _, nb_cross) = nb.distance_to(to);
                    if nb_dist_sq > 0.0 {
                        // Stay pinned to the anchor's label/box while dragging
                        // into empty whitespace along its row until the pointer
                        // either enters another block's row or reaches a
                        // same-row neighbor label's edge.
                        if nb_cross > 0.0 && focus_cross_a <= 0.25 * ab.mean_thickness {
                            chosen_bi = a_block;
                        } else {
                            let (mut nb_u_min, mut nb_u_max) = (f32::INFINITY, f32::NEG_INFINITY);
                            for &li in &nb.lines {
                                for ch in &self.lines[li].chars {
                                    let q = ch.quad;
                                    for p in [q.ul, q.ur, q.ll, q.lr] {
                                        let pu = p.x * ab.u.0 + p.y * ab.u.1;
                                        nb_u_min = nb_u_min.min(pu);
                                        nb_u_max = nb_u_max.max(pu);
                                    }
                                }
                            }
                            let anchor_u = from.x * ab.u.0 + from.y * ab.u.1;
                            let focus_u = to.x * ab.u.0 + to.y * ab.u.1;
                            let before_neighbor = if focus_u >= anchor_u {
                                focus_u < nb_u_min
                            } else {
                                focus_u > nb_u_max
                            };
                            if before_neighbor {
                                chosen_bi = a_block;
                            }
                        }
                    }
                }
                self.nearest_line_in_block(&blocks[chosen_bi], oriented, to)?
            }
        };
        let b_block = line_to_block[b_line];
        let b_caret = self.caret_on_line(b_line, to);

        let start = a_caret.min(b_caret);
        let end = a_caret.max(b_caret);
        if a_block == b_block {
            return Some(Selection::range(start, end));
        }

        // Cross-block selection on a 2D diagram/table:
        // 1. Same-row horizontal drag across standalone single-line labels:
        //    select only the labels along that horizontal row in visual order
        //    instead of sweeping through labels far above or below. Multi-line
        //    stacked blocks (ordinary two-column prose) keep continuous reading
        //    order across columns.
        if let (Some(oa), Some(ob)) = (oriented[a_line], oriented[b_line])
            && oa.u.0 * ob.u.0 + oa.u.1 * ob.u.1 > 0.95
            && oa.d.0 * ob.d.0 + oa.d.1 * ob.d.1 > 0.95
        {
            let (bu_min, bu_max, bd_min, bd_max) = oa.project_line_extents(&self.lines[b_line], &ob);
            let min_h = oa.thickness.min(ob.thickness);
            let max_h = oa.thickness.max(ob.thickness);
            let bd_mid = 0.5 * (bd_min + bd_max);
            let d_overlap = oa.d_max.min(bd_max) - oa.d_min.max(bd_min);
            let row_d_min = oa.d_min.min(bd_min);
            let row_d_max = oa.d_max.max(bd_max);
            let (_, from_d) = oa.project(from);
            let (_, to_d) = oa.project(to);
            let both_standalone_labels =
                blocks[a_block].lines.len() == 1 && blocks[b_block].lines.len() == 1;
            let same_row = both_standalone_labels
                && (d_overlap >= 0.25 * min_h || (oa.d_mid - bd_mid).abs() <= 0.6 * max_h)
                && from_d >= row_d_min - 0.5 * max_h
                && from_d <= row_d_max + 0.5 * max_h
                && to_d >= row_d_min - 0.5 * max_h
                && to_d <= row_d_max + 0.5 * max_h;
            let a_u_mid = 0.5 * (oa.u_min + oa.u_max);
            let b_u_mid = 0.5 * (bu_min + bu_max);
            if same_row && (a_u_mid - b_u_mid).abs() > 0.5 {
                let (left_caret, left_u_mid, right_caret, right_u_mid) = if a_u_mid <= b_u_mid {
                    (a_caret, a_u_mid, b_caret, b_u_mid)
                } else {
                    (b_caret, b_u_mid, a_caret, a_u_mid)
                };
                let mut row_lines: Vec<(f32, usize)> = Vec::new();
                for (idx, oc) in oriented.iter().enumerate() {
                    let Some(oc) = oc else {
                        continue;
                    };
                    if idx == left_caret.line {
                        row_lines.push((left_u_mid, idx));
                        continue;
                    }
                    if idx == right_caret.line {
                        row_lines.push((right_u_mid, idx));
                        continue;
                    }
                    if oa.u.0 * oc.u.0 + oa.u.1 * oc.u.1 <= 0.95
                        || oa.d.0 * oc.d.0 + oa.d.1 * oc.d.1 <= 0.95
                    {
                        continue;
                    }
                    let (cu_min, cu_max, cd_min, cd_max) = oa.project_line_extents(&self.lines[idx], oc);
                    let cd_mid = 0.5 * (cd_min + cd_max);
                    let cu_mid = 0.5 * (cu_min + cu_max);
                    if cd_mid >= row_d_min - 0.25 * max_h
                        && cd_mid <= row_d_max + 0.25 * max_h
                        && cu_mid >= left_u_mid - 1.0
                        && cu_mid <= right_u_mid + 1.0
                    {
                        row_lines.push((cu_mid, idx));
                    }
                }
                row_lines.sort_by(|(au, ai), (bu, bi)| au.total_cmp(bu).then_with(|| ai.cmp(bi)));
                let mut segments = Vec::with_capacity(row_lines.len());
                for (_, idx) in row_lines {
                    let len = self.lines[idx].chars.len();
                    let s = if idx == left_caret.line {
                        left_caret.offset.min(len)
                    } else {
                        0
                    };
                    let e = if idx == right_caret.line {
                        right_caret.offset.min(len)
                    } else {
                        len
                    };
                    if s < e {
                        segments.push(LineRange {
                            line: idx,
                            start: s,
                            end: e,
                        });
                    }
                }
                if let Some(selection) = Selection::from_segments(segments, true) {
                    return Some(selection);
                }
                return Some(Selection::range(left_caret, left_caret));
            }

            // 2. Multi-row cross-block drag: exclude stray intermediate labels
            //    sitting in a completely unrelated off-lane diagram column.
            if start.line + 1 < end.line {
                let ab = &blocks[a_block];
                let bb = &blocks[b_block];
                let (from_u, from_d) = oa.project(from);
                let (to_u, to_d) = oa.project(to);
                let block_extents_in_a = |block: &VisualBlock| {
                    let (mut u0, mut u1) = (f32::INFINITY, f32::NEG_INFINITY);
                    let (mut d0, mut d1) = (f32::INFINITY, f32::NEG_INFINITY);
                    for &li in &block.lines {
                        let (lu0, lu1, ld0, ld1) = OrientedLine::extents(&self.lines[li], oa.u, oa.d, oriented[li].as_ref());
                        u0 = u0.min(lu0);
                        u1 = u1.max(lu1);
                        d0 = d0.min(ld0);
                        d1 = d1.max(ld1);
                    }
                    (u0, u1, d0, d1)
                };
                let (au0, au1, _, _) = block_extents_in_a(ab);
                let (bu0, bu1, _, _) = block_extents_in_a(bb);
                let lane_u_min = au0.min(bu0).min(from_u).min(to_u);
                let lane_u_max = au1.max(bu1).max(from_u).max(to_u);
                let band_d_min = oa.d_min.min(bd_min).min(from_d).min(to_d);
                let band_d_max = oa.d_max.max(bd_max).max(from_d).max(to_d);
                let blocks_share_lane = au1.min(bu1) - au0.max(bu0) > 0.0;

                let mut excluded_any = false;
                let mut segments = Vec::with_capacity(end.line - start.line + 1);
                for li in start.line..=end.line {
                    let len = self.lines[li].chars.len();
                    let s = if li == start.line {
                        start.offset.min(len)
                    } else {
                        0
                    };
                    let e = if li == end.line {
                        end.offset.min(len)
                    } else {
                        len
                    };
                    if li != start.line
                        && li != end.line
                        && let Some(ol) = oriented[li]
                    {
                        let (lu0, lu1, ld0, ld1) = oa.project_line_extents(&self.lines[li], &ol);
                        let h = oa.thickness.max(ol.thickness);
                        let u_gap = if lu1 < lane_u_min {
                            lane_u_min - lu1
                        } else if lu0 > lane_u_max {
                            lu0 - lane_u_max
                        } else {
                            0.0
                        };
                        let d_outside = blocks_share_lane
                            && (ld1 < band_d_min - 1.5 * h || ld0 > band_d_max + 1.5 * h);
                        if u_gap > 1.5 * h || d_outside {
                            excluded_any = true;
                            continue;
                        }
                    }
                    segments.push(LineRange {
                        line: li,
                        start: s,
                        end: e,
                    });
                }
                if excluded_any {
                    return Selection::from_segments(segments, false);
                }
            }
        } else if start.line + 1 < end.line {
            // Mixed orientations (e.g. a rotated diagram axis label and a
            // nearby horizontal label): keep intermediate lines only if they
            // sit inside the drag corridor spanned by the two endpoints.
            let ab = &blocks[a_block];
            let bb = &blocks[b_block];
            let corridor = ab
                .bounds
                .union(&bb.bounds)
                .union(&Rect::new(
                    from.x.min(to.x),
                    from.y.min(to.y),
                    from.x.max(to.x),
                    from.y.max(to.y),
                ));
            let mut excluded_any = false;
            let mut segments = Vec::with_capacity(end.line - start.line + 1);
            for (li, line) in self
                .lines
                .iter()
                .enumerate()
                .take(end.line + 1)
                .skip(start.line)
            {
                let len = line.chars.len();
                let s = if li == start.line {
                    start.offset.min(len)
                } else {
                    0
                };
                let e = if li == end.line {
                    end.offset.min(len)
                } else {
                    len
                };
                if li != start.line && li != end.line {
                    let b = line.bounds;
                    let overlaps = b.x1 >= corridor.x0
                        && b.x0 <= corridor.x1
                        && b.y1 >= corridor.y0
                        && b.y0 <= corridor.y1;
                    if !overlaps {
                        excluded_any = true;
                        continue;
                    }
                }
                segments.push(LineRange {
                    line: li,
                    start: s,
                    end: e,
                });
            }
            if excluded_any {
                return Selection::from_segments(segments, false);
            }
        }

        Some(Selection::range(start, end))
    }

    /// The word under `point`, for double-click.
    pub fn select_word(&self, point: Point) -> Option<Selection> {
        let caret = self.caret_at(point)?;
        let chars = &self.lines[caret.line].chars;
        let is_word = |index: usize| {
            chars
                .get(index)
                .is_some_and(|char| char.character.is_alphanumeric())
        };
        let anchor = if is_word(caret.offset) {
            caret.offset
        } else {
            caret.offset.checked_sub(1)?
        };
        if !is_word(anchor) {
            return None;
        }
        let start = (0..=anchor)
            .rev()
            .take_while(|index| is_word(*index))
            .last()?;
        let end = (anchor..chars.len())
            .take_while(|index| is_word(*index))
            .last()?
            + 1;
        Some(Selection::range(
            Caret {
                line: caret.line,
                offset: start,
            },
            Caret {
                line: caret.line,
                offset: end,
            },
        ))
    }

    /// The word right under `point`, with its first character's quad,
    /// for Look Up: nothing between words or off the text.
    pub fn word_at(&self, point: Point) -> Option<(String, Quad)> {
        if !self.is_over_text(point) {
            return None;
        }
        let selection = self.select_word(point)?;
        let chars = &self.lines[selection.start.line].chars;
        let word = chars[selection.start.offset..selection.end.offset]
            .iter()
            .map(|char| char.character)
            .collect();
        Some((word, chars[selection.start.offset].quad))
    }

    /// The word right under `point`, its full bounding box across all of its
    /// characters, and whether its line runs vertically (90°/270° rotated text).
    pub fn word_rect_at(&self, point: Point) -> Option<(String, Rect, bool)> {
        if !self.is_over_text(point) {
            return None;
        }
        let selection = self.select_word(point)?;
        let chars = &self.lines[selection.start.line].chars;
        let slice = &chars[selection.start.offset..selection.end.offset];
        let mut rect = slice.first()?.quad.bounds();
        for ch in &slice[1..] {
            let b = ch.quad.bounds();
            rect.x0 = rect.x0.min(b.x0);
            rect.y0 = rect.y0.min(b.y0);
            rect.x1 = rect.x1.max(b.x1);
            rect.y1 = rect.y1.max(b.y1);
        }
        let (ux, uy) = Self::line_direction(chars);
        let word = slice.iter().map(|char| char.character).collect();
        Some((word, rect, uy.abs() > ux.abs()))
    }

    /// The whole line under `point`, for triple-click.
    pub fn select_line(&self, point: Point) -> Option<Selection> {
        let caret = self.caret_at(point)?;
        let line = caret.line;
        Some(Selection::range(
            Caret { line, offset: 0 },
            Caret {
                line,
                offset: self.lines[line].chars.len(),
            },
        ))
    }

    pub fn select_all(&self) -> Option<Selection> {
        let last = self.lines.len().checked_sub(1)?;
        let selection = Selection::range(
            Caret { line: 0, offset: 0 },
            Caret {
                line: last,
                offset: self.lines[last].chars.len(),
            },
        );
        (!selection.is_empty()).then_some(selection)
    }

    fn line_ranges(&self, selection: &Selection) -> Vec<(usize, usize, usize)> {
        if let Some(segments) = &selection.segments {
            return segments
                .iter()
                .filter_map(|seg| {
                    let len = self.lines.get(seg.line)?.chars.len();
                    Some((seg.line, seg.start.min(len), seg.end.min(len)))
                })
                .collect();
        }
        if self.lines.is_empty() || selection.start.line >= self.lines.len() {
            return Vec::new();
        }
        let last = selection.end.line.min(self.lines.len().saturating_sub(1));
        if selection.start.line > last {
            return Vec::new();
        }
        (selection.start.line..=last)
            .map(|line| {
                let len = self.lines[line].chars.len();
                let start = if line == selection.start.line {
                    selection.start.offset.min(len)
                } else {
                    0
                };
                let end = if line == selection.end.line {
                    selection.end.offset.min(len)
                } else {
                    len
                };
                (line, start, end)
            })
            .collect()
    }

    /// One highlight rectangle per selected line.
    pub fn highlight(&self, selection: impl Borrow<Selection>) -> Vec<Rect> {
        self.line_ranges(selection.borrow())
            .into_iter()
            .filter(|(_, start, end)| start < end)
            .filter_map(|(line, start, end)| {
                self.lines[line].chars[start..end]
                    .iter()
                    .map(|char| char.quad.bounds())
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    }

    /// One oriented highlight quad per selected line, preserving rotated and
    /// slanted text baselines (such as 90°/270° scanned pages and diagonal
    /// diagram labels) so highlights follow the text direction cleanly instead
    /// of flaring into an axis-aligned box.
    pub fn highlight_quads(&self, selection: impl Borrow<Selection>) -> Vec<Quad> {
        self.line_ranges(selection.borrow())
            .into_iter()
            .filter(|(_, start, end)| start < end)
            .filter_map(|(line, start, end)| {
                let slice = &self.lines[line].chars[start..end];
                let first = slice.first()?.quad;
                let last = slice.last()?.quad;
                let rect = slice
                    .iter()
                    .map(|ch| ch.quad.bounds())
                    .reduce(|a, b| a.union(&b))?;
                let dx = (first.ur.x - first.ul.x).abs() + (last.ur.x - last.ul.x).abs();
                let dy = (first.ur.y - first.ul.y).abs() + (last.ur.y - last.ul.y).abs();
                if dy > 0.25 * dx {
                    let u = Self::line_direction(slice);
                    let d = Self::line_down(slice, u);
                    let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
                    let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
                    for ch in slice {
                        let q = ch.quad;
                        for p in [q.ul, q.ur, q.ll, q.lr] {
                            let pu = p.x * u.0 + p.y * u.1;
                            let pd = p.x * d.0 + p.y * d.1;
                            u_min = u_min.min(pu);
                            u_max = u_max.max(pu);
                            d_min = d_min.min(pd);
                            d_max = d_max.max(pd);
                        }
                    }
                    let pt = |pu: f32, pd: f32| {
                        Point::new(u.0 * pu + d.0 * pd, u.1 * pu + d.1 * pd)
                    };
                    Some(Quad {
                        ul: pt(u_min, d_min),
                        ur: pt(u_max, d_min),
                        ll: pt(u_min, d_max),
                        lr: pt(u_max, d_max),
                    })
                } else {
                    Some(Quad::from(rect))
                }
            })
            .collect()
    }

    /// The selected text, with a newline between stacked lines (and a space
    /// between separate same-row diagram/table labels selected horizontally).
    pub fn text(&self, selection: impl Borrow<Selection>) -> String {
        let selection = selection.borrow();
        let separator = if selection.same_row { ' ' } else { '\n' };
        let mut text = String::new();
        for (idx, (line, start, end)) in self.line_ranges(selection).into_iter().enumerate() {
            if idx > 0 {
                text.push(separator);
            }
            text.extend(
                self.lines[line].chars[start..end]
                    .iter()
                    .map(|char| char.character),
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of monospaced text, 10 points per character and 20 per line.
    fn layout(lines: &[&str]) -> TextLayout {
        TextLayout {
            lines: lines
                .iter()
                .enumerate()
                .map(|(row, content)| {
                    let y = row as f32 * 20.0;
                    let chars: Vec<TextChar> = content
                        .chars()
                        .enumerate()
                        .map(|(column, character)| TextChar {
                            character,
                            quad: Rect::new(
                                column as f32 * 10.0,
                                y,
                                column as f32 * 10.0 + 10.0,
                                y + 12.0,
                            )
                            .into(),
                        })
                        .collect();
                    let width = content.chars().count() as f32 * 10.0;
                    TextLine {
                        bounds: Rect::new(0.0, y, width, y + 12.0),
                        chars,
                    }
                })
                .collect(),
        }
    }

    #[test]
    fn selects_within_a_line_in_either_direction() {
        let text = layout(&["hello world"]);
        let forward = text
            .select(Point::new(1.0, 5.0), Point::new(52.0, 5.0))
            .unwrap();
        assert_eq!(text.text(&forward), "hello");
        let backward = text
            .select(Point::new(52.0, 5.0), Point::new(1.0, 5.0))
            .unwrap();
        assert_eq!(forward, backward);
        assert_eq!(
            text.highlight(&forward),
            vec![Rect::new(0.0, 0.0, 50.0, 12.0)]
        );
    }

    #[test]
    fn selects_across_lines() {
        let text = layout(&["first line", "second line", "third"]);
        let selection = text
            .select(Point::new(62.0, 5.0), Point::new(22.0, 45.0))
            .unwrap();
        assert_eq!(text.text(&selection), "line\nsecond line\nth");
        assert_eq!(text.highlight(&selection).len(), 3);
    }

    #[test]
    fn points_outside_text_snap_to_the_nearest_line() {
        let text = layout(&["abc", "def"]);
        let caret = text.caret_at(Point::new(500.0, 25.0)).unwrap();
        assert_eq!(caret, Caret { line: 1, offset: 3 });
        let above = text.caret_at(Point::new(-5.0, -50.0)).unwrap();
        assert_eq!(above, Caret { line: 0, offset: 0 });
        assert!(text.is_over_text(Point::new(5.0, 5.0)));
        assert!(!text.is_over_text(Point::new(5.0, 15.0)));
    }

    #[test]
    fn word_and_line_selection() {
        let text = layout(&["one two, three"]);
        let word = text.select_word(Point::new(55.0, 5.0)).unwrap();
        assert_eq!(text.text(word), "two");
        assert_eq!(
            text.select_word(Point::new(75.0, 5.0))
                .map(|word| text.text(word)),
            None
        );
        let line = text.select_line(Point::new(5.0, 5.0)).unwrap();
        assert_eq!(text.text(line), "one two, three");
    }

    #[test]
    fn select_all_and_empty_layouts() {
        let text = layout(&["a", "", "b"]);
        assert_eq!(text.text(text.select_all().unwrap()), "a\n\nb");
        let empty = TextLayout::default();
        assert!(empty.is_empty());
        assert_eq!(
            empty.select(Point::new(0.0, 0.0), Point::new(1.0, 1.0)),
            None
        );
        assert_eq!(empty.select_all(), None);
    }

    fn line_at(content: &str, x0: f32, y0: f32, char_w: f32, h: f32) -> TextLine {
        let chars: Vec<TextChar> = content
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let cx0 = x0 + i as f32 * char_w;
                TextChar {
                    character,
                    quad: Rect::new(cx0, y0, cx0 + char_w, y0 + h).into(),
                }
            })
            .collect();
        let x1 = x0 + content.chars().count() as f32 * char_w;
        TextLine {
            bounds: Rect::new(x0, y0, x1, y0 + h),
            chars,
        }
    }

    #[test]
    fn line_extents_use_the_comparing_lines_axes_even_for_a_small_slant() {
        let flat = line_at("level", 50., 90., 8., 11.);
        let mut tilted = line_at("label", 200., 140., 9., 12.);
        for ch in &mut tilted.chars {
            let q = &mut ch.quad;
            for p in [&mut q.ul, &mut q.ur, &mut q.ll, &mut q.lr] {
                p.y += 0.05 * p.x;
            }
        }
        for axes in [&flat, &tilted] {
            let axes = OrientedLine::from_line(axes).unwrap();
            for line in [&flat, &tilted] {
                let corners = line.chars.iter().flat_map(|ch| {
                    let q = ch.quad;
                    [q.ul, q.ur, q.ll, q.lr]
                });
                let mut expected = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
                for (u, d) in corners.map(|p| axes.project(p)) {
                    expected = (expected.0.min(u), expected.1.max(u), expected.2.min(d), expected.3.max(d));
                }
                let measured = OrientedLine::from_line(line).unwrap();
                assert_eq!(axes.project_line_extents(line, &measured), expected);
            }
        }
    }

    #[test]
    fn late_overlay_markers_fold_into_their_visual_line_instead_of_selecting_the_page() {
        // Simulates a handout whose superscript `+` markers sit in a later
        // PDF layer emitted after the body items and bottom diagram.
        let mut text = TextLayout {
            lines: vec![
                line_at(
                    "1. Lowering plasma volume and pressure.",
                    100.0,
                    200.0,
                    6.0,
                    12.0,
                ),
                line_at(
                    "2. The juxtaglomerular apparatus releases renin.",
                    100.0,
                    230.0,
                    6.0,
                    12.0,
                ),
                line_at(
                    "Diagram: liver -> angiotensinogen -> renin",
                    100.0,
                    500.0,
                    6.0,
                    12.0,
                ),
                // Superscript `+` drawn right after "pressure." (`x1 = 334`), emitted last.
                line_at("+", 336.0, 198.0, 5.0, 8.0),
            ],
        };
        // Even before normalization, same-row diagram-safe selection refuses
        // to sweep through item 2 and the diagram at y = 500.
        let raw = text
            .select(Point::new(102.0, 206.0), Point::new(340.0, 202.0))
            .unwrap();
        assert!(!text.text(&raw).contains("Diagram"));
        assert_eq!(text.lines.len(), 4);

        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 3);
        let fixed = text
            .select(Point::new(102.0, 206.0), Point::new(380.0, 206.0))
            .unwrap();
        let selected = text.text(fixed);
        assert_eq!(selected, "1. Lowering plasma volume and pressure.+");
        assert!(!selected.contains("juxtaglomerular"));
        assert!(!selected.contains("Diagram"));
    }

    #[test]
    fn out_of_order_blocks_sort_top_to_bottom_without_interleaving_two_columns() {
        let mut text = TextLayout {
            lines: vec![
                line_at("Footer across both columns", 40.0, 740.0, 16.0, 12.0),
                line_at("Left column line 2", 40.0, 140.0, 7.0, 12.0),
                line_at("Left column line 1", 40.0, 120.0, 7.0, 12.0),
                line_at("Right column line 1", 320.0, 120.0, 7.0, 12.0),
                line_at("Right column line 2", 320.0, 140.0, 7.0, 12.0),
                line_at(
                    "Full-width title across both columns",
                    40.0,
                    40.0,
                    12.0,
                    14.0,
                ),
            ],
        };
        text.normalize_reading_order();
        let ordered: Vec<String> = text
            .lines
            .iter()
            .map(|l| l.chars.iter().map(|c| c.character).collect())
            .collect();
        assert_eq!(
            ordered,
            vec![
                "Full-width title across both columns",
                "Left column line 1",
                "Left column line 2",
                "Right column line 1",
                "Right column line 2",
                "Footer across both columns",
            ]
        );
    }

    #[test]
    fn rtl_inline_fragment_merge_preserves_right_to_left_order() {
        let rtl_chars = vec![
            TextChar {
                character: 'א',
                quad: Rect::new(220.0, 100.0, 230.0, 112.0).into(),
            },
            TextChar {
                character: 'ב',
                quad: Rect::new(210.0, 100.0, 220.0, 112.0).into(),
            },
        ];
        let extra = TextLine {
            bounds: Rect::new(200.0, 100.0, 208.0, 112.0),
            chars: vec![TextChar {
                character: 'ג',
                quad: Rect::new(200.0, 100.0, 208.0, 112.0).into(),
            }],
        };
        let mut text = TextLayout {
            lines: vec![
                TextLine {
                    bounds: Rect::new(210.0, 100.0, 230.0, 112.0),
                    chars: rtl_chars,
                },
                extra,
            ],
        };
        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 1);
        let word: String = text.lines[0].chars.iter().map(|c| c.character).collect();
        assert_eq!(word, "אבג");
    }

    #[test]
    fn table_cells_and_rotated_labels_stay_distinct_while_spaced_spans_keep_word_spaces() {
        // 1. Ruled table cells `15` and `30` separated by 13.6 pt must stay distinct.
        let mut table = TextLayout {
            lines: vec![
                line_at("15", 100.0, 200.0, 6.0, 12.0),
                line_at("30", 125.6, 200.0, 6.0, 12.0),
            ],
        };
        table.normalize_reading_order();
        assert_eq!(table.lines.len(), 2);
        let word = table.select_word(Point::new(105.0, 206.0)).unwrap();
        assert_eq!(table.text(word), "15");
        let line = table.select_line(Point::new(105.0, 206.0)).unwrap();
        assert_eq!(table.text(line), "15");

        // 2. Deferred bold word `renal` emitted after `Grade` and `work` with visible word spaces.
        let mut spans = TextLayout {
            lines: vec![
                line_at("Grade", 100.0, 200.0, 6.0, 12.0),
                line_at("work", 168.0, 200.0, 6.0, 12.0),
                line_at("Next paragraph", 100.0, 240.0, 6.0, 12.0),
                line_at("renal", 134.0, 200.0, 6.0, 12.0),
            ],
        };
        spans.normalize_reading_order();
        let word = spans.select_word(Point::new(145.0, 206.0)).unwrap();
        assert_eq!(spans.text(word), "renal");
        let line = spans.select_line(Point::new(145.0, 206.0)).unwrap();
        assert_eq!(spans.text(line), "Grade renal work");

        // 3. Rotated 90-degree vertical `AXIS` label beside horizontal `Score`.
        let vert_chars: Vec<TextChar> = "AXIS"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let y = 216.0 - i as f32 * 8.0;
                TextChar {
                    character,
                    quad: Quad {
                        ul: Point::new(80.0, y),
                        ur: Point::new(80.0, y - 8.0),
                        ll: Point::new(92.0, y),
                        lr: Point::new(92.0, y - 8.0),
                    },
                }
            })
            .collect();
        let mut rotated = TextLayout {
            lines: vec![
                TextLine {
                    bounds: Rect::new(80.0, 184.0, 92.0, 216.0),
                    chars: vert_chars,
                },
                line_at("Score", 96.0, 198.0, 6.0, 12.0),
            ],
        };
        rotated.normalize_reading_order();
        assert_eq!(rotated.lines.len(), 2);
        let word = rotated.select_word(Point::new(105.0, 204.0)).unwrap();
        assert_eq!(rotated.text(word), "Score");
        let line = rotated.select_line(Point::new(105.0, 204.0)).unwrap();
        assert_eq!(rotated.text(line), "Score");
    }

    #[test]
    fn letters_printed_over_themselves_read_once() {
        let mut line = line_at("bold", 60.0, 100.0, 6.0, 12.0);
        let shifted = line_at("bold", 60.3, 100.0, 6.0, 12.0);
        let mut chars = Vec::new();
        for (a, b) in line.chars.iter().zip(&shifted.chars) {
            chars.push(*a);
            chars.push(*b);
        }
        line.chars = chars;
        let mut text = TextLayout { lines: vec![line] };
        text.normalize_reading_order();
        let read: String = text.lines[0].chars.iter().map(|ch| ch.character).collect();
        assert_eq!(read, "bold");
        // Real double letters sit side by side and both stay.
        let mut doubled = TextLayout {
            lines: vec![line_at("dull", 0.0, 0.0, 6.0, 12.0)],
        };
        doubled.normalize_reading_order();
        assert_eq!(doubled.lines[0].chars.len(), 4);
        // So do double letters in a font whose letter boxes are wider
        // than the letters' spacing (an MCAT sheet's "Ecell").
        let mut wide = line_at("cell", 0.0, 0.0, 1.9, 12.0);
        for ch in &mut wide.chars {
            let b = ch.quad.bounds();
            ch.quad = Rect::new(b.x0, b.y0, b.x0 + 6.1, b.y1).into();
        }
        let mut wide = TextLayout { lines: vec![wide] };
        wide.normalize_reading_order();
        assert_eq!(wide.search("cell").len(), 1);
    }

    #[test]
    fn turning_a_page_moves_its_letters_with_it_and_back() {
        let mut text = layout(&["glycogen"]);
        let before = text.clone();
        let size = Size::new(600.0, 800.0);
        text.turn(size, 1);
        // A quarter turn clockwise: (x, y) on 600×800 goes to (800 - y, x).
        let first = text.lines[0].chars[0].quad;
        assert_eq!(first.ul, Point::new(800.0, 0.0));
        assert_eq!(text.lines[0].bounds, Rect::new(788.0, 0.0, 800.0, 80.0));
        assert_eq!(text.quarter_turns_to_level(), 3, "it now runs down the page");
        text.turn(Size::new(800.0, 600.0), 3);
        assert_eq!(text, before);
        assert_eq!(text.quarter_turns_to_level(), 0);
    }

    #[test]
    fn a_word_broken_by_a_soft_hyphen_is_found_whole() {
        // A textbook breaks "en-ergy" with a soft hyphen (U+00AD), which
        // Find otherwise skips as invisible.
        let text = layout(&["postulated that en\u{AD}", "ergy-yielding substances"]);
        assert_eq!(text.search("energy").len(), 1);
    }

    #[test]
    fn labels_whose_letters_overlap_are_not_shuffled_together() {
        // Two chemistry labels set on one baseline, the second starting
        // over the end of the first, read "aciRd)CHO" when joined.
        let mut text = TextLayout {
            lines: vec![
                line_at("(carboxylic acid)", 100.0, 300.0, 6.0, 12.0),
                line_at("RCHO (aldehyde)", 190.0, 300.0, 6.0, 12.0),
            ],
        };
        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 2);
        assert_eq!(text.search("acid").len(), 1);
        assert_eq!(text.search("RCHO").len(), 1);
    }

    #[test]
    fn a_small_word_set_just_above_a_line_stays_its_own_line() {
        // MCAT sheet: a small "water" under a formula's ρ sits just above
        // "Archimedes' Principle", in a maths font whose letter boxes are
        // far taller than its letters, so the two look like one row.
        let mut principle = line_at("Archimedes' Principle", 287.7, 664.3, 5.5, 42.6);
        // A larger ρ further along the line reaches a little higher, and
        // lower.
        principle.bounds.y0 = 659.0;
        principle.bounds.y1 = 710.2;
        let mut text = TextLayout {
            lines: vec![principle, line_at("water", 345.0, 620.7, 2.8, 42.7)],
        };
        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 2);
        assert_eq!(text.search("water").len(), 1);
        assert_eq!(text.search("Principle").len(), 1);
    }

    #[test]
    fn labels_set_at_a_slant_are_not_shuffled_together() {
        // Two diagram labels drawn at 45°, one starting below the end of
        // the other: their square outlines overlap, their letters do not.
        let slanted = |content: &str, x0: f32, y0: f32| {
            let step = 4.0;
            let chars = content
                .chars()
                .enumerate()
                .map(|(i, character)| {
                    let (x, y) = (x0 + i as f32 * step, y0 - i as f32 * step);
                    TextChar {
                        character,
                        quad: Quad {
                            ul: Point::new(x - 6.0, y - 6.0),
                            ur: Point::new(x - 2.0, y - 10.0),
                            ll: Point::new(x, y),
                            lr: Point::new(x + 4.0, y - 4.0),
                        },
                    }
                })
                .collect::<Vec<_>>();
            let bounds = chars
                .iter()
                .map(|ch: &TextChar| ch.quad.bounds())
                .reduce(|a, b| a.union(&b))
                .unwrap();
            TextLine { bounds, chars }
        };
        let mut text = TextLayout {
            lines: vec![
                slanted("RCO2H (carboxylic acid)", 79.0, 381.0),
                slanted("RCHO (aldehyde)", 156.0, 381.0),
            ],
        };
        text.normalize_reading_order();
        assert_eq!(text.lines.len(), 2);
        assert_eq!(text.search("acid").len(), 1);
        assert_eq!(text.search("RCHO").len(), 1);
    }

    #[test]
    fn lines_beside_a_drop_cap_number_stay_whole_lines() {
        // A scanned class reading starts each section with a number two
        // lines tall. Joined to it, the two lines beside it read shuffled
        // and Find missed a "Mary" there that the old search found.
        let mut text = TextLayout {
            lines: vec![
                line_at("And he found a cave there and brought", 51.0, 233.0, 4.6, 10.0),
                line_at("18", 17.0, 233.0, 13.0, 27.0),
                line_at("her into it, and said to Mary, come", 51.0, 245.0, 4.8, 10.0),
            ],
        };
        text.normalize_reading_order();
        let read: Vec<String> = text
            .lines
            .iter()
            .map(|line| line.chars.iter().map(|ch| ch.character).collect())
            .collect();
        assert!(read.contains(&"And he found a cave there and brought".to_string()), "{read:?}");
        assert!(read.contains(&"her into it, and said to Mary, come".to_string()), "{read:?}");
        assert_eq!(text.search("Mary").len(), 1);
        // A footnote mark beside a word still joins its line.
        let mut marked = TextLayout {
            lines: vec![
                line_at("glycogen", 100.0, 200.0, 6.0, 12.0),
                line_at("12", 148.5, 196.0, 3.0, 7.0),
            ],
        };
        marked.normalize_reading_order();
        assert_eq!(marked.lines.len(), 1);
    }

    #[test]
    fn tightly_set_lines_stay_whole_lines() {
        // A slide in the reader's lecture deck sets these lines 7–8 pt apart in
        // boxes 11 pt tall. Shuffled together they read "…cium STIM…" and
        // Find marked a stray "mM" there.
        let mut text = TextLayout {
            lines: vec![
                line_at(
                    "Low calcium concentration in ER activates STIM1",
                    705.9,
                    299.6,
                    4.7,
                    11.3,
                ),
                line_at(
                    "protein which promotes opening of ORAI calcium",
                    705.9,
                    306.8,
                    4.9,
                    11.3,
                ),
                line_at("channel in plasma membrane", 705.9, 314.7, 5.2, 11.4),
            ],
        };
        text.normalize_reading_order();
        let read: Vec<String> = text
            .lines
            .iter()
            .map(|line| line.chars.iter().map(|ch| ch.character).collect())
            .collect();
        assert_eq!(
            read,
            [
                "Low calcium concentration in ER activates STIM1",
                "protein which promotes opening of ORAI calcium",
                "channel in plasma membrane",
            ]
        );
        assert!(text.search("mM").is_empty());
        assert_eq!(text.search("STIM1 protein").len(), 1);
    }

    #[test]
    fn repeated_phrases_only_collapse_when_every_line_overlaps() {
        let mut text = layout(&["one", "two", "one", "two", "one", "two", "one", "two"]);
        // Two distinct places, then a duplicate of the first across
        // both lines, then a phrase sharing only the first line.
        text.lines[4] = text.lines[0].clone();
        text.lines[5] = text.lines[1].clone();
        text.lines[6] = text.lines[0].clone();
        let hits = text.search("one two");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].quads[1].bounds().y0, 20.);
        assert_eq!(hits[1].quads[1].bounds().y0, 60.);
        assert_eq!(hits[2].quads[1].bounds().y0, 140.);
    }

    #[test]
    fn search_context_keeps_word_boundaries_original_glyphs_and_each_match() {
        let text = layout(&["Café on the shore near the quiet cove and its old harbor",
            "in the middle of a very long afternoon Café by the sea Café"]);
        let hits = text.search("cafe");
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].snippet.prefix, "");
        assert_eq!(hits[0].snippet.matched, "Café");
        assert!(hits[0].snippet.suffix.ends_with("harbor…"));
        assert!(hits[1].snippet.prefix.ends_with("afternoon "));
        assert_eq!(hits[1].snippet.suffix, " by the sea Café");
        assert_eq!(hits[2].snippet.suffix, "");
        assert!(hits.iter().all(|h| !h.from_ocr));
        let wrapped = layout(&["in ﬂower glyco-", "gen levels rose"]);
        let hit = &wrapped.search("glycogen")[0].snippet;
        assert_eq!((&*hit.prefix, &*hit.matched, &*hit.suffix), ("in ﬂower ", "glycogen", " levels rose"));
        assert_eq!(wrapped.search("flower")[0].snippet.matched, "ﬂower");
        assert_eq!(wrapped.search("levels rose")[0].snippet.suffix, "");
    }

    #[test]
    fn search_finds_case_insensitive_and_cross_line_matches() {
        let text = layout(&["Delta morphology", "site notes for", "delta region"]);
        let hits = text.search("DELTA");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].bounds(), Rect::new(0.0, 0.0, 50.0, 12.0));
        assert_eq!(hits[1].bounds(), Rect::new(0.0, 40.0, 50.0, 52.0));

        // A phrase across a line break is one match, with a box per line.
        let cross = text.search("morphology site");
        assert_eq!(cross.len(), 1);
        assert_eq!(cross[0].quads.len(), 2);
        assert_eq!(
            cross[0].quads[0].bounds(),
            Rect::new(60.0, 0.0, 160.0, 12.0)
        );
        assert_eq!(cross[0].quads[1].bounds(), Rect::new(0.0, 20.0, 40.0, 32.0));

        // A word broken by a hyphen at the end of a line is found whole,
        // without the hyphen in its box.
        let broken = layout(&["stores glyco-", "gen in liver"]);
        let hits = broken.search("glycogen");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].quads[0].bounds(), Rect::new(70.0, 0.0, 120.0, 12.0));
        assert_eq!(hits[0].quads[1].bounds(), Rect::new(0.0, 20.0, 30.0, 32.0));
        assert_eq!(broken.search("glyco-gen").len(), 1);

        assert!(text.search("   ").is_empty());
        assert_eq!(text.non_whitespace_char_count(), 38);
    }

    #[test]
    fn word_hit_and_selection_work_at_all_four_page_rotations() {
        let base_line = "Source page 1";
        // Build "Source page 1" rotated by 0, 90, 180, and 270 degrees around (200, 200).
        let rotate = |p: Point, deg: i32| -> Point {
            let (dx, dy) = (p.x - 200.0, p.y - 200.0);
            match deg {
                90 => Point::new(200.0 - dy, 200.0 + dx),
                180 => Point::new(200.0 - dx, 200.0 - dy),
                270 => Point::new(200.0 + dy, 200.0 - dx),
                _ => p,
            }
        };
        for deg in [0, 90, 180, 270] {
            let mut min_x = f32::INFINITY;
            let mut min_y = f32::INFINITY;
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            let chars: Vec<TextChar> = base_line
                .chars()
                .enumerate()
                .map(|(i, character)| {
                    let x0 = 100.0 + i as f32 * 10.0;
                    let x1 = x0 + 10.0;
                    let y0 = 190.0;
                    let y1 = 204.0;
                    let quad = Quad {
                        ul: rotate(Point::new(x0, y0), deg),
                        ur: rotate(Point::new(x1, y0), deg),
                        ll: rotate(Point::new(x0, y1), deg),
                        lr: rotate(Point::new(x1, y1), deg),
                    };
                    let b = quad.bounds();
                    min_x = min_x.min(b.x0);
                    min_y = min_y.min(b.y0);
                    max_x = max_x.max(b.x1);
                    max_y = max_y.max(b.y1);
                    TextChar { character, quad }
                })
                .collect();
            let u_center = chars[2].quad.bounds().center();
            assert_eq!(chars[2].character, 'u');
            let text = TextLayout {
                lines: vec![TextLine {
                    bounds: Rect::new(min_x, min_y, max_x, max_y),
                    chars,
                }],
            };
            let (word, _) = text
                .word_at(u_center)
                .unwrap_or_else(|| panic!("deg {deg}: expected word under 'u'"));
            assert_eq!(
                word, "Source",
                "deg {deg}: clicking 'u' must select 'Source'"
            );
            let (rect_word, word_rect, vertical) = text.word_rect_at(u_center).unwrap();
            assert_eq!(rect_word, "Source");
            assert_eq!(vertical, deg == 90 || deg == 270);
            let font_h = if vertical {
                word_rect.x1 - word_rect.x0
            } else {
                word_rect.y1 - word_rect.y0
            };
            assert!(
                (font_h - 14.0).abs() < 0.01,
                "deg {deg}: cross-axis font height must be 14.0 pt, got {font_h}"
            );
            let sel = text.select_word(u_center).unwrap();
            assert_eq!(
                text.text(sel),
                "Source",
                "deg {deg}: select_word on 'u' must select 'Source'"
            );
        }
    }

    #[test]
    fn diagram_vertical_drift_and_rotated_axis_do_not_hijack_label_selection() {
        // Wish #214: drifting 1-2 pt above or below a diagram label must never
        // snap horizontally across the figure to a distant label or a vertical
        // axis label spanning the same y band.
        let vert_chars: Vec<TextChar> = "Concentration"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let y = 300.0 - i as f32 * 12.0;
                TextChar {
                    character,
                    quad: Quad {
                        ul: Point::new(30.0, y),
                        ur: Point::new(30.0, y - 12.0),
                        ll: Point::new(42.0, y),
                        lr: Point::new(42.0, y - 12.0),
                    },
                }
            })
            .collect();
        let axis = TextLine {
            bounds: Rect::new(30.0, 144.0, 42.0, 300.0),
            chars: vert_chars,
        };
        let mut text = TextLayout {
            lines: vec![
                axis,
                line_at("Glucose", 100.0, 200.0, 6.0, 12.0),
                line_at("Pyruvate", 380.0, 195.0, 6.0, 12.0),
            ],
        };
        text.normalize_reading_order();

        // Drift 2 pt above "Glucose" (y = 198 sits inside both axis and Pyruvate's y span).
        let above = text
            .select(Point::new(101.0, 206.0), Point::new(141.0, 198.0))
            .unwrap();
        assert_eq!(text.text(&above), "Glucose");

        // Drift 2 pt below "Glucose" (y = 214 still inside axis's y span).
        let below = text
            .select(Point::new(101.0, 206.0), Point::new(124.0, 214.0))
            .unwrap();
        assert_eq!(text.text(&below), "Gluc");
    }

    #[test]
    fn diagram_whitespace_overshoot_stays_on_anchor_label_until_entering_neighbor() {
        // Wish #214: overshooting slightly into the empty gap between "Glucose"
        // and "ATP" must stay cleanly on "Glucose" rather than jumping to "ATP"
        // and sweeping across unrelated labels stored between them in stream order.
        let text = TextLayout {
            lines: vec![
                line_at("Glucose", 100.0, 100.0, 6.0, 12.0),       // x: 100..142
                line_at("Hexokinase", 100.0, 150.0, 6.0, 12.0),    // far below
                line_at("Fructose-6-P", 100.0, 210.0, 6.0, 12.0),  // far below
                line_at("ATP", 180.0, 100.0, 6.0, 12.0),           // x: 180..198
            ],
        };

        // Cursor at x = 168 is closer to ATP (12 pt) than Glucose (26 pt),
        // yet has not entered ATP: must keep only "Glucose".
        let overshoot = text
            .select(Point::new(101.0, 106.0), Point::new(168.0, 106.0))
            .unwrap();
        assert_eq!(text.text(&overshoot), "Glucose");

        // Once the cursor enters ATP (x = 190), select the same-row labels ONLY
        // and never grab "Hexokinase" or "Fructose-6-P" far below.
        let into_atp = text
            .select(Point::new(101.0, 106.0), Point::new(191.0, 106.0))
            .unwrap();
        assert_eq!(text.text(&into_atp), "Glucose AT");

        // Dragging all the way past ATP (x = 220) still keeps both "Glucose ATP"
        // without snapping back to Glucose alone.
        let past_atp = text
            .select(Point::new(101.0, 106.0), Point::new(220.0, 106.0))
            .unwrap();
        assert_eq!(text.text(&past_atp), "Glucose ATP");

        // Dragging horizontally past "Glucose" directly above a staggered off-row
        // label sitting 9 pt below must stay on "Glucose" instead of jumping down.
        let staggered = TextLayout {
            lines: vec![
                line_at("Glucose", 100.0, 100.0, 6.0, 12.0),     // x: 100..142, y: 100..112
                line_at("Hexokinase", 155.0, 115.0, 6.0, 12.0),  // x: 155..215, y: 115..127
            ],
        };
        let horiz_over = staggered
            .select(Point::new(101.0, 106.0), Point::new(165.0, 106.0))
            .unwrap();
        assert_eq!(staggered.text(&horiz_over), "Glucose");
    }

    #[test]
    fn diagram_interleaved_callout_boxes_stay_contiguous_and_never_flicker_in_line_gaps() {
        // Wish #214: two side-by-side multi-line callout boxes emitted row-by-row
        // with staggered right-box y coordinates.
        let mut text = TextLayout {
            lines: vec![
                line_at("Low blood", 60.0, 100.0, 6.0, 12.0),
                line_at("Angiotensin II", 300.0, 108.0, 6.0, 12.0),
                line_at("pressure triggers", 60.0, 116.0, 6.0, 12.0),
                line_at("constricts vessels", 300.0, 124.0, 6.0, 12.0),
                line_at("renin release", 60.0, 132.0, 6.0, 12.0),
            ],
        };
        text.normalize_reading_order();

        // Crossing the 4 pt inter-line gap at y = 114 inside the left box must
        // stay in the left box (never flicker onto "Angiotensin II" at x = 300).
        let in_gap = text
            .select(Point::new(61.0, 106.0), Point::new(100.0, 114.0))
            .unwrap();
        let in_gap_text = text.text(&in_gap);
        assert!(
            !in_gap_text.contains("Angiotensin"),
            "inter-line gap flickered to right box: {in_gap_text:?}"
        );

        // Selecting all three lines of the left callout box must exclude the right box.
        let left_box = text
            .select(Point::new(61.0, 106.0), Point::new(140.0, 138.0))
            .unwrap();
        assert_eq!(
            text.text(&left_box),
            "Low blood\npressure triggers\nrenin release"
        );
    }

    #[test]
    fn diagram_vertical_branch_excludes_off_column_branch_and_slanted_label_uses_oriented_quad() {
        // Wish #214: dragging down a left pathway branch (boxes separated by arrows)
        // excludes an interleaved right pathway branch far to the right.
        let pathway = TextLayout {
            lines: vec![
                line_at("Glucose", 80.0, 100.0, 6.0, 12.0),
                line_at("Glycogen", 340.0, 105.0, 6.0, 12.0),
                line_at("Glucose-6-P", 80.0, 160.0, 6.0, 12.0),
                line_at("Glucose-1-P", 340.0, 165.0, 6.0, 12.0),
                line_at("Fructose-6-P", 80.0, 220.0, 6.0, 12.0),
            ],
        };
        let left_branch = pathway
            .select(Point::new(82.0, 106.0), Point::new(150.0, 226.0))
            .unwrap();
        assert_eq!(
            pathway.text(&left_branch),
            "Glucose\nGlucose-6-P\nFructose-6-P"
        );

        // 45° slanted diagram label beside a horizontal label sitting inside the
        // empty corner of the slanted label's axis-aligned bounding box.
        let step = 5.0;
        let slanted_chars: Vec<TextChar> = "Oxidation"
            .chars()
            .enumerate()
            .map(|(i, character)| {
                let (x, y) = (100.0 + i as f32 * step, 200.0 - i as f32 * step);
                TextChar {
                    character,
                    quad: Quad {
                        ul: Point::new(x - 6.0, y - 6.0),
                        ur: Point::new(x - 1.0, y - 11.0),
                        ll: Point::new(x, y),
                        lr: Point::new(x + 5.0, y - 5.0),
                    },
                }
            })
            .collect();
        let slanted_bounds = slanted_chars
            .iter()
            .map(|c| c.quad.bounds())
            .reduce(|a, b| a.union(&b))
            .unwrap();
        let diagram = TextLayout {
            lines: vec![
                TextLine {
                    bounds: slanted_bounds,
                    chars: slanted_chars,
                },
                // Sits inside the empty top-left corner of `slanted_bounds` (`x=94..145, y=149..200`).
                line_at("NAD+", 96.0, 152.0, 6.0, 10.0),
            ],
        };
        // Hovering in empty corner (135, 195) of slanted label must NOT claim text.
        assert!(!diagram.is_over_text(Point::new(135.0, 195.0)));
        // Selecting "NAD+" inside the slanted label's AABB hits "NAD+", not "Oxidation".
        let nad = diagram
            .select(Point::new(97.0, 157.0), Point::new(121.0, 157.0))
            .unwrap();
        assert_eq!(diagram.text(&nad), "NAD+");

        // Selecting along the 45° slanted label produces an oriented diagonal quad
        // whose thickness is ~10 pt rather than a ~50×50 square.
        let diag_sel = diagram
            .select(Point::new(99.0, 196.0), Point::new(141.0, 154.0))
            .unwrap();
        assert_eq!(diagram.text(&diag_sel), "Oxidation");
        let quads = diagram.highlight_quads(&diag_sel);
        assert_eq!(quads.len(), 1);
        let q = quads[0];
        let thickness = (q.ll.x - q.ul.x).hypot(q.ll.y - q.ul.y);
        assert!(
            thickness < 15.0,
            "slanted highlight quad should follow the diagonal thickness (~8.5 pt), got {thickness}"
        );
    }

    #[test]
    fn property_p8_cached_drag_ranges_match_exhaustive_geometry() {
        use std::sync::Arc;
        let mut rng = crate::random::Rng::new(0xc06e_0008);
        let mut cache = SelectionCache::default();
        for _ in 0..5 {
            let mut lines = Vec::new();
            for row in 0..20 {
                for x in [20., 310.] {
                    lines.push(line_at(
                        "mixed fonts and widths",
                        x + rng.usize(25) as f32,
                        15. + row as f32 * 28. + rng.usize(5) as f32,
                        4. + rng.usize(7) as f32,
                        8. + rng.usize(13) as f32,
                    ));
                }
            }
            let mut page = Arc::new(TextLayout { lines });
            for turn in 0..4 {
                let brute = page.selection_index(false);
                for drag in 0..50 {
                    let mut point =
                        || Point::new(rng.usize(1200) as f32 / 2., rng.usize(1200) as f32 / 2.);
                    let (from, to) = (point(), point());
                    assert_eq!(
                        cache.select(&page, from, to),
                        page.select_indexed(&brute, from, to),
                        "turn {turn} drag {drag}: {from:?} to {to:?}"
                    );
                }
                Arc::make_mut(&mut page).turn(
                    Size {
                        width: 600.,
                        height: 600.,
                    },
                    1,
                );
                Arc::make_mut(&mut page).normalize_reading_order();
            }
        }
    }

    #[test]
    fn indexed_selection_matches_exhaustive_columns_tables_and_rotation() {
        use std::sync::Arc;
        let mut cache = SelectionCache::default();
        for columns in [2, 4] {
            let mut page = Arc::new(TextLayout {
                lines: (0..12)
                    .flat_map(|row| {
                        (0..columns).map(move |col| {
                            line_at(
                                "cell text",
                                20. + 120. * col as f32,
                                15. + 17. * row as f32,
                                6.,
                                12.,
                            )
                        })
                    })
                    .collect(),
            });
            for _ in 0..4 {
                let reference = page.selection_index(false);
                for a in page.lines.iter().step_by(3) {
                    for b in page.lines.iter().step_by(5) {
                        let from = a.bounds.center();
                        let to = b.bounds.center();
                        let expected = page.select_indexed(&reference, from, to);
                        assert_eq!(cache.select(&page, from, to), expected);
                    }
                }
                Arc::make_mut(&mut page).turn(
                    Size {
                        width: 600.,
                        height: 600.,
                    },
                    1,
                );
                Arc::make_mut(&mut page).normalize_reading_order();
            }
        }
    }

    #[test]
    fn prose_short_last_line_and_two_column_flow_remain_natural() {
        // Long line above a short last line: dragging into the whitespace to the
        // right of the short last line (or the right margin) still selects it.
        let prose = TextLayout {
            lines: vec![
                line_at("This is a full line of body prose", 60.0, 100.0, 6.0, 12.0),
                line_at("short.", 60.0, 118.0, 6.0, 12.0),
            ],
        };
        let in_block = prose
            .select(Point::new(62.0, 106.0), Point::new(220.0, 124.0))
            .unwrap();
        assert_eq!(
            prose.text(&in_block),
            "This is a full line of body prose\nshort."
        );
        let in_margin = prose
            .select(Point::new(62.0, 106.0), Point::new(340.0, 124.0))
            .unwrap();
        assert_eq!(
            prose.text(&in_margin),
            "This is a full line of body prose\nshort."
        );

        // Two-column prose: dragging from left column bottom into right column top
        // still follows column reading order across both columns.
        let mut two_col = TextLayout {
            lines: vec![
                line_at("Left line one", 50.0, 100.0, 6.0, 12.0),
                line_at("Left line two", 50.0, 118.0, 6.0, 12.0),
                line_at("Left line three", 50.0, 136.0, 6.0, 12.0),
                line_at("Right line one", 320.0, 100.0, 6.0, 12.0),
                line_at("Right line two", 320.0, 118.0, 6.0, 12.0),
            ],
        };
        two_col.normalize_reading_order();
        let cross_col = two_col
            .select(Point::new(52.0, 124.0), Point::new(408.0, 106.0))
            .unwrap();
        assert_eq!(
            two_col.text(&cross_col),
            "Left line two\nLeft line three\nRight line one"
        );

        // Aligned-row drag across two multi-line prose columns preserves full
        // continuous reading order in both drag directions.
        let aligned_fwd = two_col
            .select(Point::new(52.0, 106.0), Point::new(408.0, 106.0))
            .unwrap();
        assert_eq!(
            two_col.text(&aligned_fwd),
            "Left line one\nLeft line two\nLeft line three\nRight line one"
        );
        let aligned_rev = two_col
            .select(Point::new(408.0, 106.0), Point::new(52.0, 106.0))
            .unwrap();
        assert_eq!(aligned_fwd, aligned_rev);

        // Even when the second column has only one final line, dragging across
        // from a multi-line first column keeps continuous reading order.
        let mut uneven_col = TextLayout {
            lines: vec![
                line_at("Left line one", 50.0, 100.0, 6.0, 12.0),
                line_at("Left line two", 50.0, 118.0, 6.0, 12.0),
                line_at("Right only", 320.0, 100.0, 6.0, 12.0),
            ],
        };
        uneven_col.normalize_reading_order();
        let uneven = uneven_col
            .select(Point::new(52.0, 106.0), Point::new(385.0, 106.0))
            .unwrap();
        assert_eq!(
            uneven_col.text(&uneven),
            "Left line one\nLeft line two\nRight only"
        );
    }
}
