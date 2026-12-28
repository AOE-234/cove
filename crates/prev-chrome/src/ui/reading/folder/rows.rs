//! The folder's list of files. A folder can hold hundreds, so only the rows in
//! sight are built. The others keep their room in the list, and their
//! checkmarks their turn at the Tab key.
use super::{Action, Folder, Item};
use crate::ui::key_button;
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable, scrollable};
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};
use std::{ops::Range, path::PathBuf};

/// How tall each file's row is.
pub(super) const ROW: f32 = 26.;
/// Rows built past each end of the view, so that a short scroll needs no more.
const SPARE: usize = 4;

pub(super) struct Rows<'a> {
    folder: &'a Folder,
    side: bool,
    /// How tall the view is, and how far down the list it starts out.
    height: f32,
    start: f32,
    built: Vec<Item<'a>>,
}

struct State {
    /// How far down the list the view is.
    offset: f32,
    /// The file the first built row shows.
    first: usize,
    /// The file whose checkmark has the keyboard.
    focus: Option<PathBuf>,
}

/// The scroller around the list.
pub(super) fn list() -> iced::widget::Id {
    iced::widget::Id::new("cove-folder-files")
}

/// Scrolls the list just far enough to show the checkmark that has the
/// keyboard, which the Tab key may have given to a row out of sight.
pub fn show_focused<T: 'static>() -> impl Operation<T> {
    #[derive(Default)]
    struct Show {
        entered: Option<(Rectangle, f32)>,
        inside: Option<(Rectangle, f32)>,
        to: Option<f32>,
    }
    impl<T: 'static> Operation<T> for Show {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            let outside = self.inside;
            self.inside = self.entered.take().or(outside);
            operate(self);
            self.inside = outside;
        }
        fn scrollable(
            &mut self,
            id: Option<&iced::widget::Id>,
            view: Rectangle,
            _: Rectangle,
            offset: Vector,
            _: &mut dyn Scrollable,
        ) {
            self.entered = (id == Some(&list())).then_some((view, offset.y));
        }
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            row: Rectangle,
            state: &mut dyn Focusable,
        ) {
            if let Some((view, offset)) = self.inside
                && state.is_focused()
            {
                let top = row.y - view.y;
                let to = offset.min(top).max(top + row.height - view.height);
                self.to = (to != offset).then_some(to);
            }
        }
        fn finish(&self) -> Outcome<T> {
            self.to.map_or(Outcome::None, |y| {
                let to = scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(y),
                };
                Outcome::Chain(Box::new(scrollable::scroll_to(list(), to)))
            })
        }
    }
    Show::default()
}

/// A checkmark's turn at the keyboard, whether or not its row is built.
struct Turn<'a> {
    path: &'a PathBuf,
    focus: &'a mut Option<PathBuf>,
}

impl Focusable for Turn<'_> {
    fn is_focused(&self) -> bool {
        self.focus.as_ref() == Some(self.path)
    }
    fn focus(&mut self) {
        *self.focus = Some(self.path.clone());
    }
    fn unfocus(&mut self) {
        if self.is_focused() {
            *self.focus = None;
        }
    }
}

impl<'a> Rows<'a> {
    pub fn new(folder: &'a Folder, side: bool, height: f32, start: f32) -> Self {
        Self {
            folder,
            side,
            height,
            start,
            built: Vec::new(),
        }
    }

    /// The rows a view `height` tall shows when `offset` down the list.
    fn in_sight(&self, offset: f32, height: f32) -> Range<usize> {
        let count = self.folder.files.len();
        let offset = offset.min(count as f32 * ROW - height).max(0.);
        let end = ((offset + height) / ROW).ceil() as usize;
        (offset / ROW) as usize..end.min(count)
    }

    /// Where the checkmark of file `i` is in the list at `list`.
    fn check(list: Rectangle, i: usize) -> Rectangle {
        Rectangle {
            x: list.x + list.width - ROW,
            y: list.y + i as f32 * ROW,
            width: ROW,
            height: ROW,
        }
    }
}

impl Widget<Action, Theme, iced::Renderer> for Rows<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            offset: self.start,
            first: 0,
            focus: None,
        })
    }

    /// The rows are built, and matched to the last ones, once laid out.
    fn diff(&self, _: &mut Tree) {}

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let files = &self.folder.files;
        let state = tree.state.downcast_mut::<State>();
        let checkmarks = self.folder.prefs.checkmarks;
        state.focus = (state.focus.take()).filter(|path| checkmarks && files.contains(path));
        let sight = self.in_sight(state.offset, self.height);
        let range = sight.start.saturating_sub(SPARE)..(sight.end + SPARE).min(files.len());
        // A row that stays keeps its hover and a press in progress.
        let was = std::mem::replace(&mut state.first, range.start);
        let mut before: Vec<_> = tree.children.drain(..).map(Some).collect();
        self.built.clear();
        let mut nodes = Vec::with_capacity(range.len());
        for i in range {
            let mut row = self.folder.file(i, false, self.side);
            let kept = i.checked_sub(was).and_then(|at| before.get_mut(at)?.take());
            let mut kept = kept.unwrap_or_else(Tree::empty);
            kept.diff(&row);
            let node = row
                .as_widget_mut()
                .layout(&mut kept, renderer, &limits.loose());
            nodes.push(node.move_to(Point::new(0., i as f32 * ROW)));
            tree.children.push(kept);
            self.built.push(row);
        }
        layout::Node::with_children(
            Size::new(limits.max().width, files.len() as f32 * ROW),
            nodes,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let State { first, focus, .. } = tree.state.downcast_mut::<State>();
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            let mut built = (*first..)
                .zip(&mut self.built)
                .zip(&mut tree.children)
                .zip(layout.children())
                .peekable();
            for (i, path) in self.folder.files.iter().enumerate() {
                if let Some((((_, row), tree), layout)) =
                    built.next_if(|(((at, _), _), _)| *at == i)
                {
                    row.as_widget_mut()
                        .operate(tree, layout, renderer, operation);
                }
                if self.folder.prefs.checkmarks {
                    let bounds = Self::check(layout.bounds(), i);
                    operation.focusable(None, bounds, &mut Turn { path, focus });
                }
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Action>,
        viewport: &Rectangle,
    ) {
        for ((row, tree), layout) in self
            .built
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            row.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
        let state = tree.state.downcast_mut::<State>();
        state.offset = viewport.y - layout.bounds().y;
        let sight = self.in_sight(state.offset, viewport.height);
        // A key never checks a file the reader cannot see: it goes on to the
        // page instead.
        let unseen = matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter | Named::Space),
                ..
            })
        ) && (state.focus.as_ref())
            .is_some_and(|path| !self.folder.files[sight.clone()].contains(path));
        if unseen
            || matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            )
        {
            state.focus = None;
        } else if let Some(path) = &state.focus
            && key_button::pressed(event, shell)
        {
            shell.publish(Action::Tick(path.clone()));
        }
        if sight.start < state.first || sight.end > state.first + self.built.len() {
            shell.invalidate_layout();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let State { first, focus, .. } = tree.state.downcast_ref::<State>();
        for (((i, row), tree), row_layout) in (*first..)
            .zip(&self.built)
            .zip(&tree.children)
            .zip(layout.children())
            .filter(|(_, row)| row.bounds().intersects(viewport))
        {
            row.as_widget()
                .draw(tree, renderer, theme, style, row_layout, cursor, viewport);
            if focus.is_some() && focus.as_ref() == self.folder.files.get(i) {
                // Kept inside the list, whose last row the ring reaches past.
                let bounds = Self::check(layout.bounds(), i);
                renderer.with_layer(*viewport, |r| key_button::ring(r, theme, bounds));
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.built
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((row, tree), layout)| {
                row.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Action, Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.built,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a> From<Rows<'a>> for Item<'a> {
    fn from(rows: Rows<'a>) -> Self {
        Element::new(rows)
    }
}

#[cfg(test)]
mod tests;
