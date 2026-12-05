//! A window's content that starts afresh whenever the title bar's strip
//! appears or goes, as it did when the strip was put in or taken out of
//! the widget tree, except that, where the window allows it, its
//! scrollers keep how far they are scrolled.
//!
//! When the strip was only in the tree while there was a title bar, going
//! into full screen or coming out of it built every widget under the
//! window anew: a press in progress, a focused field, a click waiting to
//! become a double-click were all forgotten, and so was the document's
//! scroll position, which sent the reader back to the start. [`Renew`]
//! keeps the first behaviour and mends the second. At the change it
//! throws away the whole state of its content and builds it new. Then,
//! only if the window says its scroll positions may be kept and it still
//! shows what it showed before the change, at the next layout, when every
//! widget's state is there, including that of widgets that make their
//! content only as they are laid out, it hands each new scroller the
//! scroll position its counterpart had before: the state of a scroller
//! found at the same place in the tree, among the same kinds of widgets.
//! It does so only for the one scroller marked with [`Carried`], found
//! once before the change and once after.
//! Nothing inside a scroller's content is carried, not even another
//! scroller, such as a code block in a Markdown page: that starts at its
//! edge, as it did. What else a scroller remembers (a scrollbar thumb
//! held, a scroll in progress, the modifier keys) is cleared as a new
//! scroller has it. Otherwise the change is a plain fresh start, the
//! scrollers at their beginning.
//!
//! One thing more is carried at every change, whether or not the scroll
//! positions may be: how far each part that slides in when it first
//! appears (the page sidebar, floating toolbars, side panels; see
//! `enter`) has come in, for each such part found at the same place in the
//! tree, among the same kinds of widgets, before and after. A sidebar
//! that was showing goes on showing, rather than vanishing for a frame and
//! sliding in again as if just opened. It is only an animation's progress:
//! nothing a press, a field or a scroll remembers.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, clipboard, overlay, renderer, text};
use iced::widget::scrollable::{self, Scrollable};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector, keyboard, mouse};

/// `content`, whose state is all made new when `shown` changes, except,
/// when `keep` allows it, its scrollers' offsets.
pub struct Renew<'a, Message, Theme, Renderer> {
    shown: bool,
    keep: Option<u64>,
    content: Element<'a, Message, Theme, Renderer>,
}

impl<'a, Message, Theme, Renderer> Renew<'a, Message, Theme, Renderer> {
    /// `keep` is `None` when the scroll positions may not be kept at a
    /// change of `shown`, and otherwise names what the content shows: they
    /// are kept only if it named the same before the change.
    pub fn new(
        shown: bool,
        keep: Option<u64>,
        content: impl Into<Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        Self {
            shown,
            keep,
            content: content.into(),
        }
    }
}

struct Memory {
    shown: bool,
    /// What the content showed as of the last frame.
    keep: Option<u64>,
    /// The content's state from before `shown` last changed, until what
    /// is carried is taken from it at the next layout.
    before: Option<Tree>,
    /// Whether the scroll positions may be taken from `before`.
    scrollers: bool,
}

/// What iced marks the state of a part that slides in with.
fn entrance_tag() -> tree::Tag {
    Widget::<(), iced::Theme, iced::Renderer>::tag(&crate::ui::enter::enter(
        iced::widget::space(),
        crate::ui::enter::From::Offset(0.0, 0.0),
    ))
}

/// A scroller with no content of its own, to settle a scroller's state,
/// with the window's own renderer, though it never draws.
fn bare<'a, Renderer: text::Renderer + 'a>() -> Scrollable<'a, (), iced::Theme, Renderer> {
    Scrollable::new(iced::widget::space().height(2.0))
        .width(Length::Fill)
        .height(Length::Fill)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().spacing(0.0),
        ))
}

/// What iced marks a scroller's state with, whatever draws it.
fn scroller_tag<Renderer: text::Renderer>() -> tree::Tag {
    Widget::<(), iced::Theme, Renderer>::tag(&bare::<Renderer>())
}

/// Leaves `state`, a scroller's, with its offsets and otherwise as a new
/// scroller's: no scrollbar thumb held, no autoscroll or touch scroll, no
/// scroll in progress keeping the wheel from its content, no modifier
/// keys, its scrollbar shown until it is laid out, and nothing yet told of
/// its viewport. It is done the only way iced allows from outside, by
/// handing the state, in a bare scroller of its kind, the events that
/// clear each of those; none of them moves the offsets.
fn at_rest<Renderer: text::Renderer>(
    state: &mut tree::State,
    renderer: &Renderer,
    width_fit: bool,
) {
    let id = iced::widget::Id::unique();
    let mut scroller = bare::<Renderer>().id(id.clone());
    let mut tree = Tree::new(&scroller as &dyn Widget<(), iced::Theme, Renderer>);
    tree.state = std::mem::replace(state, tree::State::None);
    // Laid out with more content than room, it shows its scrollbar, as a
    // new scroller starts out doing.
    let node = scroller.layout(
        &mut tree,
        renderer,
        &layout::Limits::new(Size::ZERO, Size::new(1.0, 1.0)),
    );
    if width_fit {
        // The old viewport showed the whole width. An absolute offset
        // hidden by iced's clamp must not appear when the window narrows.
        let mut left = iced::advanced::widget::operation::scrollable::scroll_to(
            id,
            scrollable::AbsoluteOffset {
                x: Some(0.0),
                y: None,
            },
        );
        scroller.operate(&mut tree, Layout::new(&node), renderer, &mut left);
    }
    let mut ignored = Vec::new();
    let mut shell = Shell::new(&mut ignored);
    let mut hand = |event: Event, node: &layout::Node| {
        scroller.update(
            &mut tree,
            &event,
            Layout::new(node),
            mouse::Cursor::Unavailable,
            renderer,
            &mut clipboard::Null,
            &mut shell,
            &node.bounds(),
        );
    };
    // Lets go of a thumb or a touch, ends an autoscroll and the scroll in
    // progress.
    hand(
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        &node,
    );
    // No modifier keys, as a new scroller assumes until it is told.
    hand(
        Event::Keyboard(keyboard::Event::ModifiersChanged(
            keyboard::Modifiers::default(),
        )),
        &node,
    );
    // The viewport it last told of becomes one at no place, which no real
    // one ever equals, so it tells its next one as a new scroller would.
    hand(
        Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now(),
        )),
        &node.clone().move_to(Point::new(f32::NAN, f32::NAN)),
    );
    *state = tree.state;
}

/// How many scrollers marked with [`Carried`] `tree` holds.
fn marks(tree: &Tree) -> usize {
    usize::from(tree.tag == tree::Tag::of::<Mark>())
        + tree.children.iter().map(marks).sum::<usize>()
}

/// Gives each part that slides in, in `after`, the progress of the one at
/// the same place in `before`, where every widget on the way there is of
/// the same kind in both; and, with `scrollers`, the scroller marked with
/// [`Carried`] the offsets of its counterpart. Nothing else is carried,
/// and nothing inside a marked scroller.
fn carry<Renderer: text::Renderer>(
    before: Tree,
    after: &mut Tree,
    tags: &Tags,
    scrollers: bool,
    renderer: &Renderer,
) {
    if before.tag != after.tag {
        return;
    }
    if after.tag == tree::Tag::of::<Mark>() {
        if !scrollers {
            return;
        }
        let width_fit = before.state.downcast_ref::<Mark>().width_fit;
        let (Some(before), Some(after)) = (
            before.children.into_iter().next(),
            after.children.first_mut(),
        ) else {
            return;
        };
        if before.tag == tags.scroller && after.tag == tags.scroller {
            after.state = before.state;
            at_rest(&mut after.state, renderer, width_fit);
        }
        // What it scrolls starts afresh, scrollers in it too.
        return;
    }
    let Tree {
        state, children, ..
    } = before;
    if after.tag == tags.entrance {
        after.state = state;
    }
    for (before, after) in children.into_iter().zip(&mut after.children) {
        carry(before, after, tags, scrollers, renderer);
    }
}

/// The kinds of widget [`carry`] carries something of.
struct Tags {
    scroller: tree::Tag,
    entrance: tree::Tag,
}

/// What marks the scroller whose place may be kept.
#[derive(Default)]
struct Mark {
    width_fit: bool,
}

/// `content`, a scroller, as the one whose place [`Renew`] may keep; it
/// is otherwise laid out, drawn and reached exactly as on its own.
pub struct Carried<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
}

impl<'a, Message, Theme, Renderer> Carried<'a, Message, Theme, Renderer> {
    pub fn new(content: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            content: content.into(),
        }
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Carried<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Mark>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Mark::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        // Scrollable lays its sole child out at the content's dimensions.
        tree.state.downcast_mut::<Mark>().width_fit = node
            .children()
            .first()
            .is_some_and(|content| content.size().width <= node.size().width);
        node
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: renderer::Renderer + 'a>
    From<Carried<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
{
    fn from(carried: Carried<'a, Message, Theme, Renderer>) -> Self {
        Element::new(carried)
    }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Renew<'_, Message, Theme, Renderer>
where
    Renderer: text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Memory>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Memory {
            shown: self.shown,
            keep: self.keep,
            before: None,
            scrollers: false,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let memory = tree.state.downcast_mut::<Memory>();
        // Positions are kept only from the same thing, and only where the
        // window allows it now.
        let same = self.keep.is_some() && self.keep == memory.keep;
        memory.keep = self.keep;
        if !same {
            memory.scrollers = false;
        }
        if memory.shown == self.shown {
            tree.children[0].diff(&self.content);
        } else {
            memory.shown = self.shown;
            let before = std::mem::replace(&mut tree.children[0], Tree::new(&self.content));
            // Should it change back before a layout, what is carried is
            // still what there was before the first change.
            if memory.before.is_none() {
                memory.before = Some(before);
                memory.scrollers = same;
            }
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        let memory = tree.state.downcast_mut::<Memory>();
        let Some(before) = memory.before.take() else {
            return node;
        };
        // Every new widget now has its state, so the scroller gets its
        // offset, and the content is laid out again from there; only a
        // lone scroller, before and after, so it is certainly the same one.
        let scrollers = memory.scrollers && marks(&before) == 1 && marks(&tree.children[0]) == 1;
        let tags = Tags {
            scroller: scroller_tag::<Renderer>(),
            entrance: entrance_tag(),
        };
        carry(before, &mut tree.children[0], &tags, scrollers, renderer);
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer: text::Renderer + 'a>
    From<Renew<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
{
    fn from(renew: Renew<'a, Message, Theme, Renderer>) -> Self {
        Element::new(renew)
    }
}
