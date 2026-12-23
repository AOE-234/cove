//! Page text in reading order, and text selection between two points.

use std::borrow::Borrow;

use crate::geometry::{Point, Quad, Rect, Size};

mod columns;
mod lines;
mod selection;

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
        (
            p.x * self.u.0 + p.y * self.u.1,
            p.x * self.d.0 + p.y * self.d.1,
        )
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
            && m.u == u
            && m.d == d
        {
            return (m.u_min, m.u_max, m.d_min, m.d_max);
        }
        Self::span(&line.chars, u, d)
    }

    /// The first and last places of `letters` along `u`, and along `d`.
    fn span(letters: &[TextChar], u: (f32, f32), d: (f32, f32)) -> (f32, f32, f32, f32) {
        let (mut u_min, mut u_max) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut d_min, mut d_max) = (f32::INFINITY, f32::NEG_INFINITY);
        for ch in letters {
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
        Hit {
            quads: vec![quad],
            ..Hit::default()
        }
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
            if ch != ' '
                && out.last() != Some(&' ')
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
    anchor: Option<Anchor>,
    highlights: Vec<Option<HighlightLine>>,
}

#[derive(Clone, Copy)]
struct Anchor {
    point: Point,
    caret: Caret,
    direct: bool,
}

#[derive(Clone, Copy)]
struct HighlightLine {
    start: usize,
    end: usize,
    quad: Quad,
}

struct SelectionIndex {
    oriented: Vec<Option<OrientedLine>>,
    blocks: Vec<VisualBlock>,
    line_to_block: Vec<usize>,
}

impl SelectionCache {
    fn use_page(&mut self, page: &std::sync::Arc<TextLayout>) {
        if self
            .page
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, page))
        {
            *self = Self {
                page: Some(page.clone()),
                ..Self::default()
            };
        }
    }

    /// The selected lines to draw or commit on this exact page.
    pub fn highlight_quads(
        &mut self,
        page: &std::sync::Arc<TextLayout>,
        selection: &Selection,
    ) -> Vec<Quad> {
        self.use_page(page);
        // One slice per line, bounded by this one immutable snapshot.
        // Crossing a line and then coming back changes its offsets.
        self.highlights.resize(page.lines.len(), None);
        page.collect_quads(selection, &mut self.highlights)
    }

    pub fn select(
        &mut self,
        page: &std::sync::Arc<TextLayout>,
        from: Point,
        to: Point,
    ) -> Option<Selection> {
        self.use_page(page);
        let index = self.index.get_or_init(|| page.selection_index(true));
        if self.anchor.is_none_or(|a| a.point != from) {
            self.anchor = page.selection_anchor(index, from);
        }
        page.select_from(index, self.anchor?, to)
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

    /// The page's words as [`crate::find::letters`] gives them.
    pub(crate) fn letters(&self) -> String {
        let chars = self.lines.iter().flat_map(|line| &line.chars);
        crate::find::letters(chars.map(|ch| ch.character))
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
            let mut hit = Hit {
                quads,
                ..Hit::default()
            };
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
            if unit.joiner || (i > 0 && unit.source.is_some() && unit.source == units[i - 1].source)
            {
                return None;
            }
            Some(
                unit.source
                    .map_or(' ', |(line, at)| self.lines[line].chars[at].character),
            )
        };
        let mut start = range.start;
        while start > 0
            && units[start].source.is_some()
            && units[start - 1].source == units[start].source
        {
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
}

#[cfg(test)]
mod tests;
