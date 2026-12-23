//! Remember the actual height of each Notes row. Expanded text, wrapping
//! and folder indentation make a fixed row height inaccurate.
use super::*;
use iced::Theme;
use iced::advanced::{
    layout,
    widget::{Tree, Widget},
};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Row {
    Folder,
    Card {
        index: usize,
        expanded: bool,
        inset: bool,
    },
}

#[derive(Default)]
pub(super) struct Heights {
    width: f32,
    height: f32,
    filter: NoteFilter,
    rows: Vec<(Row, f32)>,
}

pub(super) struct Rows<'a> {
    cache: &'a RefCell<Heights>,
    keys: Vec<Row>,
    size: iced::Size,
    offset: f32,
    filter: NoteFilter,
    top: Option<f32>,
}

impl<'a> Rows<'a> {
    pub fn new(window: &'a PdfWindow, size: iced::Size) -> Self {
        let cache = &window.results.note_heights;
        let last = cache.borrow();
        Self {
            cache,
            keys: Vec::new(),
            size,
            // After filtering or collapsing a folder the old scroll
            // offset can lie beyond the end. The scroller clamps it too.
            offset: window
                .results
                .rail_y
                .min((last.height - size.height).max(0.)),
            filter: window.note_filter,
            top: (window.note_drag.is_none()
                && window.note_color_strip.is_none()
                && last.width == size.width
                && last.filter == window.note_filter)
                .then_some(12.),
        }
    }

    /// A gap the exact height of a row outside the view. When a row
    /// changes, lay out that row and the rest to recover exact positions.
    pub fn gap(&mut self, key: Row) -> Option<f32> {
        let index = self.keys.len();
        self.keys.push(key);
        let top = self.top.take()?;
        let &(was, height) = self.cache.borrow().rows.get(index)?;
        if was != key {
            return None;
        }
        self.top = Some(top + height + 4.);
        const BUFFER: f32 = 250.;
        (top + height < self.offset - BUFFER || top > self.offset + self.size.height + BUFFER)
            .then_some(height)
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
        cache.width = self.rows.size.width;
        cache.height = node.size().height;
        cache.filter = self.rows.filter;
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
