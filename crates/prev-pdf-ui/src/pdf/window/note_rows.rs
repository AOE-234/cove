//! Remember the actual height of each Notes row. Expanded text, wrapping
//! and folder indentation make a fixed row height inaccurate.
use super::*;
use iced::Theme;
use iced::advanced::{
    layout,
    widget::{Tree, Widget},
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

const TOP: f32 = 12.;
const SPACING: f32 = 4.;
/// How far past the view rows are still built.
const BUFFER: f32 = 250.;

/// A row by all that its height depends on, besides the width: one that moves
/// or changes only its color is not measured again.
#[derive(Clone, Copy)]
pub(super) struct Row {
    key: u64,
    /// The least and most it can take up until it has been laid out.
    range: (f32, f32),
    /// Built even out of view.
    kept: bool,
}

impl Row {
    pub fn folder() -> Self {
        Self {
            key: 0,
            range: (0., 80.),
            kept: true,
        }
    }

    /// `kept` holds the card on which a menu stands.
    pub fn card(
        note: &prev_pdf::annotation::Annotation,
        expanded: bool,
        inset: bool,
        kept: bool,
    ) -> Self {
        let title = note.subject.as_deref().unwrap_or_default();
        let mut hasher = DefaultHasher::new();
        (title, &note.contents, expanded, inset).hash(&mut hasher);
        std::mem::discriminant(&note.kind).hash(&mut hasher);
        // At least eight letters fit a line of the narrowest sidebar.
        let lines = |words: &str| (words.len() / 8 + words.lines().count() + 1) as f32;
        let body = if expanded { lines(&note.contents) } else { 4. };
        Self {
            key: hasher.finish(),
            range: (0., 80. + 18. * (lines(title) + body)),
            kept,
        }
    }
}

#[derive(Default)]
pub(super) struct Heights {
    width: f32,
    rows: HashMap<u64, f32>,
}

pub(super) struct Rows<'a> {
    cache: &'a RefCell<Heights>,
    keys: Vec<u64>,
    /// The height of each row that is out of view, in order.
    gaps: std::vec::IntoIter<Option<f32>>,
    width: f32,
}

impl<'a> Rows<'a> {
    pub fn new(window: &'a PdfWindow, size: iced::Size, rows: &[Row]) -> Self {
        let cache = &window.results.note_heights;
        let last = cache.borrow();
        let known = |row: &Row| {
            let height = (last.width == size.width).then(|| last.rows.get(&row.key));
            height.flatten().copied()
        };
        // Where each row can begin and end. A row not laid out yet leaves only
        // those below it uncertain, by what it can take up.
        let mut end = (TOP, TOP);
        let spans: Vec<_> = (rows.iter())
            .map(|row| {
                let height = known(row);
                let (least, most) = height.map_or(row.range, |height| (height, height));
                let span = (end.0, end.1 + most, height.filter(|_| !row.kept));
                end = (end.0 + least + SPACING, end.1 + most + SPACING);
                span
            })
            .collect();
        // After filtering or collapsing a folder the old scroll offset can
        // lie beyond the end. The scroller clamps it too.
        let offset = |end: f32| window.results.rail_y.min((end - size.height).max(0.));
        let (above, below) = (offset(end.0) - BUFFER, offset(end.1) + size.height + BUFFER);
        // The card being dragged must stay under the hand.
        let still = window.note_drag.as_ref().is_none_or(|drag| !drag.moving);
        let gaps: Vec<_> = (spans.into_iter())
            .map(|(top, bottom, height)| {
                height.filter(|_| still && (bottom < above || top > below))
            })
            .collect();
        Self {
            cache,
            keys: rows.iter().map(|row| row.key).collect(),
            gaps: gaps.into_iter(),
            width: size.width,
        }
    }

    /// The exact height of the next row if it is out of view.
    pub fn gap(&mut self) -> Option<f32> {
        self.gaps.next().flatten()
    }

    pub fn measure(self, content: Element<'a, Message>) -> Element<'a, Message> {
        Element::new(Measured {
            rows: self,
            content,
        })
    }
}

struct Measured<'a> {
    rows: Rows<'a>,
    content: Element<'a, Message>,
}

impl Widget<Message, Theme, iced::Renderer> for Measured<'_> {
    crate::delegate_widget!(
        self.content,
        Message => children, diff, size, size_hint, operate, update, mouse_interaction, draw, overlay
    );

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let mut cache = self.rows.cache.borrow_mut();
        cache.width = self.rows.width;
        cache.rows.clear();
        cache.rows.extend(
            self.rows
                .keys
                .iter()
                .copied()
                .zip(node.children().iter().map(|row| row.size().height)),
        );
        node
    }
}
