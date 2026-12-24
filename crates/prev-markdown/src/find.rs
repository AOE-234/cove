//! Finding text in a Markdown document: marking matches in the spans each
//! paragraph, heading and code line is drawn from, and scrolling to the
//! current match.

use crate::bar::results::{List, Snippet};
use crate::ui::reading::search::Pattern;
use iced::widget::text_editor::{Cursor, Position};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::Arc;

use iced::advanced::layout::Layout;
use iced::advanced::text::Highlight;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::advanced::widget::{Tree, Widget};
use iced::widget::Id;
use iced::widget::markdown::Uri;
use iced::widget::text::Span;
use iced::{Color, Element, Rectangle, Theme, Vector, border};

#[derive(Default)]
pub struct Results {
    pub open: bool,
    pub reference: bool,
    pub generation: u64,
    pub list: List,
    pub lines: RefCell<Vec<Match>>,
}

pub struct Match {
    text: Arc<str>,
    range: Range<usize>,
    line: usize,
}

impl Match {
    pub fn cursor(&self) -> Cursor {
        let pos = |column| Position {
            line: self.line,
            column,
        };
        Cursor {
            position: pos(self.range.end),
            selection: Some(pos(self.range.start)),
        }
    }

    pub fn snippet(&self) -> Snippet {
        let prefix = &self.text[..self.range.start];
        let suffix = &self.text[self.range.end..];
        let start = prefix.char_indices().rev().nth(54).map_or(0, |(i, _)| i);
        let end = suffix
            .char_indices()
            .nth(80)
            .map_or(suffix.len(), |(i, _)| i);
        Snippet {
            prefix: prefix[start..].replace(['\n', '\r'], " "),
            matched: self.text[self.range.clone()].to_owned(),
            suffix: suffix[..end].replace(['\n', '\r'], " "),
        }
    }
}

fn record(lines: &mut Vec<Match>, line: usize, text: &str, ranges: &[Range<usize>]) {
    if ranges.is_empty() {
        return;
    }
    let text: Arc<str> = text.into();
    lines.extend(ranges.iter().cloned().map(|range| Match {
        text: text.clone(),
        line,
        range,
    }));
}

impl Results {
    pub fn index_source(
        &mut self,
        content: &mut iced::widget::text_editor::Content,
        query: &str,
        from_view: bool,
    ) -> Option<usize> {
        let lines = self.lines.get_mut();
        for n in 0..content.line_count() {
            if let Some(line) = content.line(n) {
                record(lines, n, &line.text, &find_all(&line.text, query));
            }
        }
        if lines.is_empty() {
            return None;
        }
        if from_view {
            // The caret may be pages away after scrolling. Hit-test at the
            // top of the editor before moving the selection to the result.
            content.perform(iced::widget::text_editor::Action::Click(
                iced::Point::ORIGIN,
            ));
        }
        let at = content.cursor().position;
        lines
            .iter()
            .position(|hit| (hit.line, hit.range.end) >= (at.line, at.column))
            .or_else(|| lines.len().checked_sub(1))
    }
}

pub type Spans = Vec<Span<'static, Uri>>;

/// How matches are marked: a soft rounded tint behind every
/// match, and behind the current one a warmer tint with a thin ring. As a
/// match becomes current its tint and ring fade in from the plain mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub match_color: Color,
    pub current_color: Color,
    pub ring: Color,
}

impl Look {
    /// The marks for `theme`, with the current match's focus `focus` of
    /// the way in (0 to 1).
    pub fn new(theme: &Theme, focus: f32) -> Self {
        use crate::ui::reading::{self as bar, find_marks};
        let match_color = bar::search_match(theme, false);
        let ring = bar::search_match_ring(theme);
        Self {
            match_color,
            current_color: find_marks::mix(match_color, bar::search_match(theme, true), focus),
            ring: Color {
                a: ring.a * focus,
                ..ring
            },
        }
    }
}

/// Rounding of the marks' corners, and the current match's ring.
pub const MARK_RADIUS: f32 = 3.0;
pub const RING_WIDTH: f32 = 1.0;

#[derive(Default)]
pub struct Index(RefCell<std::collections::HashMap<String, Arc<[Range<usize>]>>>);

impl Index {
    pub fn clear(&mut self) {
        self.0.get_mut().clear();
    }
}

pub type Marks = Vec<(Range<usize>, Highlight)>;

/// The search as the document is drawn: what to find, which match is the
/// current one, and a count of the matches drawn so far, which numbers
/// them in document order. The count lives with the window, so it can be
/// read once the document is drawn.
#[derive(Clone)]
pub struct Finder<'a> {
    pattern: Option<Pattern>,
    index: Option<&'a Index>,
    current: Option<usize>,
    count: &'a Cell<usize>,
    look: Look,
    pane: Option<Id>,
    lines: Option<&'a RefCell<Vec<Match>>>,
}

impl<'a> Finder<'a> {
    pub fn new(query: &'a str, current: Option<usize>, count: &'a Cell<usize>, look: Look) -> Self {
        count.set(0);
        Self {
            pattern: Pattern::new(query),
            index: None,
            current,
            count,
            look,
            pane: None,
            lines: None,
        }
    }

    pub fn in_pane(mut self, pane: Id, lines: Option<&'a RefCell<Vec<Match>>>) -> Self {
        if let Some(lines) = lines {
            lines.borrow_mut().clear();
        }
        self.pane = Some(pane);
        self.lines = lines;
        self
    }

    pub fn indexed(mut self, index: Option<&'a Index>) -> Self {
        self.index = index;
        self
    }

    /// Count code lines even when the widget itself is reused. Replay
    /// without recording the results a second time when it needs rebuilding.
    pub fn code_key(&self, source: &str) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        self.pattern.as_ref()?;
        let first = self.count();
        let colors = [self.look.current_color, self.look.ring].map(iced::Color::into_rgba8);
        let mut hash = DefaultHasher::new();
        (first, self.current, colors).hash(&mut hash);
        for (line, text) in source.lines().enumerate() {
            for (range, _) in self.mark_text(text) {
                (line, range).hash(&mut hash);
            }
        }
        (self.count() != first).then(|| hash.finish())
    }

    pub fn replay<'b>(&'b self, count: &'b Cell<usize>) -> Finder<'b> {
        Finder {
            count,
            lines: None,
            ..self.clone()
        }
    }

    /// How many matches were drawn.
    pub fn count(&self) -> usize {
        self.count.get()
    }

    /// Counts matches inside an opaque rendered block (such as a Mermaid
    /// diagram or display equation) so Find includes its source text and
    /// scrolls to the current match.
    pub fn count_block(&self, source: &str) -> (bool, bool) {
        let Some(pattern) = &self.pattern else {
            return (false, false);
        };
        let found = pattern.ranges(source);
        if let Some(lines) = self.lines {
            record(&mut lines.borrow_mut(), 0, source, &found);
        }
        if found.is_empty() {
            return (false, false);
        }
        let first = self.count.get();
        self.count.set(first + found.len());
        let current = self
            .current
            .is_some_and(|current| (first..first + found.len()).contains(&current));
        (true, current)
    }

    pub fn mark(&self, spans: &[Span<'static, Uri>]) -> Marks {
        if self.pattern.is_none() {
            return Vec::new();
        }
        let text: String = spans.iter().map(|span| span.text.as_ref()).collect();
        self.mark_text(&text)
    }

    pub fn mark_text(&self, text: &str) -> Marks {
        let Some(pattern) = &self.pattern else {
            return Vec::new();
        };
        let found: Arc<[Range<usize>]> = if let Some(index) = self.index {
            let mut cache = index.0.borrow_mut();
            cache.get(text).cloned().unwrap_or_else(|| {
                let ranges: Arc<[_]> = pattern.ranges(text).into();
                cache.insert(text.to_owned(), ranges.clone());
                ranges
            })
        } else {
            pattern.ranges(text).into()
        };
        if let Some(lines) = self.lines {
            record(&mut lines.borrow_mut(), 0, text, &found);
        }
        let first = self.count.get();
        self.count.set(first + found.len());
        found
            .iter()
            .enumerate()
            .map(|(i, range)| {
                let current = self.current == Some(first + i);
                let highlight = Highlight {
                    background: if current {
                        self.look.current_color
                    } else {
                        self.look.match_color
                    }
                    .into(),
                    border: if current {
                        border::rounded(MARK_RADIUS)
                            .width(RING_WIDTH)
                            .color(self.look.ring)
                    } else {
                        border::rounded(MARK_RADIUS)
                    },
                };
                (range.clone(), highlight)
            })
            .collect()
    }
}

/// Where `needle` occurs/// Where `needle` occurs in `haystack`, without overlaps, matched as Find
/// matches everywhere in Cove: ignoring case and accents, with curly and
/// straight quotes alike and any run of spaces matching a space.
pub fn find_all(haystack: &str, needle: &str) -> Vec<Range<usize>> {
    crate::ui::reading::search::find_in(haystack, needle)
}

/// Report actual laid-out bounds, including individual list items and code lines.
pub struct Current<'a, Message> {
    content: Element<'a, Message>,
    hits: Range<usize>,
    pane: Option<Id>,
}

impl Finder<'_> {
    pub fn track<'a, M: 'a>(
        &self,
        first: usize,
        content: impl Into<Element<'a, M>>,
    ) -> Element<'a, M> {
        let hits = first..self.count();
        let content = content.into();
        // Keep matched blocks in the same widget tree when stepping. Removing
        // their wrappers would discard text layout throughout the document.
        Element::new(Current {
            content,
            hits,
            pane: self.pane.clone(),
        })
    }
}

struct CurrentMatch(Range<usize>);

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Current<'a, Message> {
    prev_chrome::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, layout, update, draw, mouse_interaction, overlay
    );

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.custom(
            self.pane.as_ref(),
            layout.bounds(),
            &mut CurrentMatch(self.hits.clone()),
        );
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
}

/// Finds how far to scroll the scrollable `id` so the current match sits a
/// third of the way down, when it is not already in view.
pub struct Reveal {
    id: Id,
    scroll: Option<(Rectangle, Rectangle, Vector)>,
    current: Option<usize>,
    target: Option<(usize, Rectangle)>,
}

impl Reveal {
    pub fn new(id: Id, current: Option<usize>) -> Self {
        Self {
            id,
            scroll: None,
            target: None,
            current,
        }
    }
}

pub type Target = Option<(usize, Option<f32>)>;

impl Operation<Target> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Target>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.id) {
            self.scroll = Some((bounds, content_bounds, translation));
        }
    }

    fn custom(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if id != Some(&self.id) {
            return;
        }
        let (Some((_, content, offset)), Some(CurrentMatch(hits))) =
            (self.scroll, state.downcast_ref::<CurrentMatch>())
        else {
            return;
        };
        if hits.is_empty() || self.current.is_some_and(|i| !hits.contains(&i)) {
            return;
        }
        let top = content.y + offset.y;
        // Keep replacing earlier matches until the first visible or later one.
        if self
            .target
            .is_none_or(|(_, rect)| rect.y + rect.height <= top)
        {
            let index = self.current.unwrap_or_else(|| {
                if bounds.y + bounds.height <= top {
                    hits.end - 1
                } else {
                    hits.start
                }
            });
            self.target = Some((index, bounds));
        }
    }

    fn finish(&self) -> Outcome<Target> {
        let (Some((bounds, content, translation)), Some((index, target))) =
            (self.scroll, self.target)
        else {
            return Outcome::Some(None);
        };
        // The match's place in the content, and the part now in view.
        let top = target.y - content.y;
        let shown = translation.y..translation.y + bounds.height;
        if top >= shown.start && top + target.height <= shown.end {
            return Outcome::Some(Some((index, None)));
        }
        Outcome::Some(Some((index, Some((top - bounds.height / 3.0).max(0.0)))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_mark_dimensions() {
        assert_eq!(MARK_RADIUS, 3.0);
        assert_eq!(RING_WIDTH, 1.0);
    }

    fn look() -> Look {
        Look {
            match_color: Color::BLACK,
            current_color: Color::WHITE,
            ring: Color::WHITE,
        }
    }

    #[test]
    fn finds_every_match_ignoring_case() {
        assert_eq!(find_all("Rust and rust", "RUST"), vec![0..4, 9..13]);
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        assert!(find_all("text", "").is_empty());
    }

    #[test]
    fn marks_matches_across_spans() {
        let count = Cell::new(0);
        let finder = Finder::new("ld te", None, &count, look());
        let spans: Spans = vec![Span::new("bold"), Span::new(" text")];
        let marked = finder.mark(&spans);
        assert_eq!(marked.len(), 1);
        assert_eq!(marked[0].0, 2..7);
        assert_eq!(marked[0].1.border.width, 0.);
        assert_eq!(finder.count(), 1);
    }

    #[test]
    fn stepping_reveals_only_the_requested_block() {
        let id = Id::unique();
        let mut reveal = Reveal::new(id.clone(), Some(2));
        let viewport = Rectangle {
            height: 90.,
            width: 100.,
            ..Default::default()
        };
        reveal.scroll = Some((
            viewport,
            Rectangle {
                height: 800.,
                ..viewport
            },
            Vector::ZERO,
        ));
        for (y, hits) in [(0., 0..2), (400., 2..3), (700., 3..4)] {
            reveal.custom(
                Some(&id),
                Rectangle { y, ..viewport },
                &mut CurrentMatch(hits),
            );
        }
        assert!(matches!(
            reveal.finish(),
            Outcome::Some(Some((2, Some(370.))))
        ));
    }

    #[test]
    fn numbers_matches_in_drawing_order() {
        let count = Cell::new(0);
        let finder = Finder::new("a", Some(2), &count, look());
        let one: Spans = vec![Span::new("a a")];
        let two: Spans = vec![Span::new("a")];
        assert!(
            finder
                .mark(&one)
                .iter()
                .all(|(_, mark)| mark.border.width == 0.)
        );
        assert_eq!(finder.mark(&two)[0].1.border.width, RING_WIDTH);
        assert_eq!(finder.count(), 3);
    }
}
