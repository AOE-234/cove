use crate::core::alignment;
use crate::core::layout;
use crate::core::mouse;
use crate::core::renderer;
use crate::core::text::{Paragraph, Span};
use crate::core::widget::text::{
    self, Alignment, Catalog, LineHeight, Shaping, Style, StyleFn, Wrapping,
};
use crate::core::widget::tree::{self, Tree};
use crate::core::{
    self, Clipboard, Color, Element, Event, Layout, Length, Pixels, Point,
    Rectangle, Shell, Size, Vector, Widget,
};

use std::cell::RefCell;
use std::collections::HashMap;

type OnSelection<'a, Message> =
    Box<dyn Fn(std::ops::Range<usize>) -> Message + 'a>;

type OnLinkHover<'a, Link, Message> = Box<dyn Fn(Option<Link>) -> Message + 'a>;
type OnTextHit<'a, Message> = (
    Box<dyn Fn(&Event) -> bool + 'a>,
    Box<dyn Fn(usize) -> Message + 'a>,
);

type Highlights<'a, P> =
    Box<dyn Fn(&P) -> Vec<(Rectangle, core::text::Highlight)> + 'a>;

/// A bunch of [`Rich`] text.
pub struct Rich<
    'a,
    Link,
    Message,
    Theme = crate::Theme,
    Renderer = crate::Renderer,
> where
    Link: Clone + 'static,
    Theme: Catalog,
    Renderer: core::text::Renderer,
{
    spans: Box<dyn AsRef<[Span<'a, Link, Renderer::Font>]> + 'a>,
    size: Option<Pixels>,
    line_height: LineHeight,
    width: Length,
    height: Length,
    font: Option<Renderer::Font>,
    align_x: Alignment,
    align_y: alignment::Vertical,
    wrapping: Wrapping,
    class: Theme::Class<'a>,
    highlights: Option<Highlights<'a, Renderer::Paragraph>>,
    hovered_link: Option<usize>,
    on_link_click: Option<Box<dyn Fn(Link) -> Message + 'a>>,
    on_link_context: Option<Box<dyn Fn(Link) -> Message + 'a>>,
    on_selection: Option<OnSelection<'a, Message>>,
    on_link_hover: Option<OnLinkHover<'a, Link, Message>>,
    reported_hover: bool,
    on_text_hit: Option<OnTextHit<'a, Message>>,
    on_right_text_hit: Option<Box<dyn Fn(usize) -> Message + 'a>>,
}

impl<'a, Link, Message, Theme, Renderer>
    Rich<'a, Link, Message, Theme, Renderer>
where
    Link: Clone + 'static,
    Theme: Catalog,
    Renderer: core::text::Renderer,
    Renderer::Font: 'a,
{
    /// Creates a new empty [`Rich`] text.
    pub fn new() -> Self {
        Self {
            spans: Box::new([]),
            size: None,
            line_height: LineHeight::default(),
            width: Length::Shrink,
            height: Length::Shrink,
            font: None,
            align_x: Alignment::Default,
            align_y: alignment::Vertical::Top,
            wrapping: Wrapping::default(),
            class: Theme::default(),
            highlights: None,
            hovered_link: None,
            on_link_click: None,
            on_link_context: None,
            on_selection: None,
            on_link_hover: None,
            reported_hover: false,
            on_text_hit: None,
            on_right_text_hit: None,
        }
    }

    /// Creates a new [`Rich`] text with the given text spans.
    pub fn with_spans(
        spans: impl AsRef<[Span<'a, Link, Renderer::Font>]> + 'a,
    ) -> Self {
        Self {
            spans: Box::new(spans),
            ..Self::new()
        }
    }

    /// Paint transient marks on the shaped paragraph, only when visible.
    pub fn highlights(
        mut self,
        marks: impl Fn(
            &Renderer::Paragraph,
        ) -> Vec<(Rectangle, core::text::Highlight)>
        + 'a,
    ) -> Self {
        self.highlights = Some(Box::new(marks));
        self
    }

    /// Sets the default size of the [`Rich`] text.
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = Some(size.into());
        self
    }

    /// Sets the default [`LineHeight`] of the [`Rich`] text.
    pub fn line_height(mut self, line_height: impl Into<LineHeight>) -> Self {
        self.line_height = line_height.into();
        self
    }

    /// Sets the default font of the [`Rich`] text.
    pub fn font(mut self, font: impl Into<Renderer::Font>) -> Self {
        self.font = Some(font.into());
        self
    }

    /// Sets the width of the [`Rich`] text boundaries.
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Sets the height of the [`Rich`] text boundaries.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    /// Sets the [`Wrapping`] strategy of the [`Rich`] text.
    pub fn wrapping(mut self, wrapping: Wrapping) -> Self {
        self.wrapping = wrapping;
        self
    }

    /// Sets the message that will be produced when a link of the [`Rich`] text
    /// is clicked.
    ///
    /// If the spans of the [`Rich`] text contain no links, you may need to call
    /// this method with `on_link_click(never)` in order for the compiler to infer
    /// the proper `Link` generic type.
    pub fn on_link_click(
        mut self,
        on_link_click: impl Fn(Link) -> Message + 'a,
    ) -> Self {
        self.on_link_click = Some(Box::new(on_link_click));
        self
    }

    /// Sets the message produced by a secondary click on a link.
    pub fn on_link_context(
        mut self,
        on_link_context: impl Fn(Link) -> Message + 'a,
    ) -> Self {
        self.on_link_context = Some(Box::new(on_link_context));
        self
    }

    /// Reports pointer selections as byte ranges in a single logical line.
    /// Wrapping that line does not change the byte range.
    pub fn on_selection(
        mut self,
        on_selection: impl Fn(std::ops::Range<usize>) -> Message + 'a,
    ) -> Self {
        self.on_selection = Some(Box::new(on_selection));
        self
    }

    /// Reports the link under the pointer whenever the hovered link changes.
    pub fn on_link_hover(
        mut self,
        reported_hover: bool,
        on_link_hover: impl Fn(Option<Link>) -> Message + 'a,
    ) -> Self {
        self.reported_hover = reported_hover;
        self.on_link_hover = Some(Box::new(on_link_hover));
        self
    }

    /// Reports the text offset at the pointer for a caller-selected event.
    pub fn on_text_hit(
        mut self,
        event: impl Fn(&Event) -> bool + 'a,
        on_text_hit: impl Fn(usize) -> Message + 'a,
    ) -> Self {
        self.on_text_hit = Some((Box::new(event), Box::new(on_text_hit)));
        self
    }

    /// Reports the text offset on a right-click without capturing the event,
    /// so the enclosing context menu still opens after the word is selected.
    pub fn on_right_text_hit(
        mut self,
        on_right_text_hit: impl Fn(usize) -> Message + 'a,
    ) -> Self {
        self.on_right_text_hit = Some(Box::new(on_right_text_hit));
        self
    }

    /// Sets the default style of the [`Rich`] text.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> Style + 'a) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.class = (Box::new(style) as StyleFn<'a, Theme>).into();
        self
    }

    /// Sets the default [`Color`] of the [`Rich`] text.
    pub fn color(self, color: impl Into<Color>) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        self.color_maybe(Some(color))
    }

    /// Sets the default [`Color`] of the [`Rich`] text, if `Some`.
    pub fn color_maybe(self, color: Option<impl Into<Color>>) -> Self
    where
        Theme::Class<'a>: From<StyleFn<'a, Theme>>,
    {
        let color = color.map(Into::into);

        self.style(move |_theme| Style { color })
    }
}

impl<'a, Link, Message, Theme, Renderer> Default
    for Rich<'a, Link, Message, Theme, Renderer>
where
    Link: Clone + 'a,
    Theme: Catalog,
    Renderer: core::text::Renderer,
    Renderer::Font: 'a,
{
    fn default() -> Self {
        Self::new()
    }
}

struct State<Link, P: Paragraph> {
    spans: Vec<Span<'static, Link, P::Font>>,
    span_pressed: Option<usize>,
    select_from: Option<usize>,
    last_hovered: Option<usize>,
    paragraph: P,
    /// Where the pieces drawn with a background or a line stand, until the
    /// text is laid out anew. Finding one walks the whole paragraph.
    regions: RefCell<HashMap<usize, Vec<Rectangle>>>,
}

/// The words of a [`Rich`] text, told to an operation's `custom`. One that
/// sets `point` is told again, with the letter that is nearest to it.
#[derive(Debug, Default)]
pub struct Words {
    /// What is written.
    pub text: String,
    /// A place on the screen the operation asks about.
    pub point: Option<Point>,
    /// The offset in `text` of the letter at `point`.
    pub offset: Option<usize>,
}

impl<Link, Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for Rich<'_, Link, Message, Theme, Renderer>
where
    Link: Clone + 'static,
    Theme: Catalog,
    Renderer: core::text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<Link, Renderer::Paragraph>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<Link, _> {
            spans: Vec::new(),
            span_pressed: None,
            select_from: None,
            last_hovered: None,
            paragraph: Renderer::Paragraph::default(),
            regions: RefCell::default(),
        })
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        _renderer: &Renderer,
        operation: &mut dyn crate::core::widget::Operation,
    ) {
        let spans = self.spans.as_ref().as_ref();
        let mut words = Words {
            text: spans.iter().map(|span| &*span.text).collect(),
            ..Words::default()
        };
        let bounds = layout.bounds();
        operation.custom(None, bounds, &mut words);
        if let Some(point) = words.point {
            let state = tree
                .state
                .downcast_ref::<State<Link, Renderer::Paragraph>>();
            let hit = state
                .paragraph
                .hit_test(point - (bounds.position() - Point::ORIGIN));
            words.offset = hit.map(|hit| hit.cursor());
            operation.custom(None, bounds, &mut words);
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout(
            tree.state
                .downcast_mut::<State<Link, Renderer::Paragraph>>(),
            renderer,
            limits,
            self.width,
            self.height,
            self.spans.as_ref().as_ref(),
            self.line_height,
            self.size,
            self.font,
            self.align_x,
            self.align_y,
            self.wrapping,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if !layout.bounds().intersects(viewport) {
            return;
        }

        let state = tree
            .state
            .downcast_ref::<State<Link, Renderer::Paragraph>>();

        let style = theme.style(&self.class);

        for (index, span) in self.spans.as_ref().as_ref().iter().enumerate() {
            let is_hovered_link = self.on_link_click.is_some()
                && Some(index) == self.hovered_link;

            if span.highlight.is_some()
                || span.underline
                || span.strikethrough
                || is_hovered_link
            {
                let translation = layout.position() - Point::ORIGIN;
                let mut known = state.regions.borrow_mut();
                let regions = &*known
                    .entry(index)
                    .or_insert_with(|| state.paragraph.span_bounds(index));

                if let Some(highlight) = span.highlight {
                    for bounds in regions {
                        let bounds = Rectangle::new(
                            bounds.position()
                                - Vector::new(
                                    span.padding.left,
                                    span.padding.top,
                                ),
                            bounds.size()
                                + Size::new(span.padding.x(), span.padding.y()),
                        );

                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: bounds + translation,
                                border: highlight.border,
                                ..Default::default()
                            },
                            highlight.background,
                        );
                    }
                }

                if span.underline || span.strikethrough || is_hovered_link {
                    let size = span
                        .size
                        .or(self.size)
                        .unwrap_or(renderer.default_size());

                    let line_height = span
                        .line_height
                        .unwrap_or(self.line_height)
                        .to_absolute(size);

                    let color = span
                        .color
                        .or(style.color)
                        .unwrap_or(defaults.text_color);

                    let baseline = translation
                        + Vector::new(
                            0.0,
                            size.0 + (line_height.0 - size.0) / 2.0,
                        );

                    if span.underline || is_hovered_link {
                        for bounds in regions {
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: Rectangle::new(
                                        bounds.position() + baseline
                                            - Vector::new(0.0, size.0 * 0.08),
                                        Size::new(bounds.width, 1.0),
                                    ),
                                    ..Default::default()
                                },
                                color,
                            );
                        }
                    }

                    if span.strikethrough {
                        for bounds in regions {
                            renderer.fill_quad(
                                renderer::Quad {
                                    bounds: Rectangle::new(
                                        bounds.position() + baseline
                                            - Vector::new(0.0, size.0 / 2.0),
                                        Size::new(bounds.width, 1.0),
                                    ),
                                    ..Default::default()
                                },
                                color,
                            );
                        }
                    }
                }
            }
        }

        if let Some(marks) = &self.highlights {
            for (bounds, highlight) in marks(&state.paragraph) {
                let bounds = bounds + (layout.position() - Point::ORIGIN);
                if bounds.intersects(viewport) {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds,
                            border: highlight.border,
                            ..Default::default()
                        },
                        highlight.background,
                    );
                }
            }
        }

        text::draw(
            renderer,
            defaults,
            layout.bounds(),
            &state.paragraph,
            style,
            viewport,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        if matches!(event, Event::Window(core::window::Event::Unfocused)) {
            let state = tree.state.downcast_mut::<State<Link, Renderer::Paragraph>>();
            state.span_pressed = None;
            state.select_from = None;
            return;
        }
        if self.on_link_click.is_none()
            && self.on_link_context.is_none()
            && self.on_link_hover.is_none()
            && self.on_selection.is_none()
            && self.on_text_hit.is_none()
            && self.on_right_text_hit.is_none()
        {
            return;
        }

        let was_hovered = self.hovered_link.is_some();

        if let Some(position) = cursor.position_in(layout.bounds()) {
            let state = tree
                .state
                .downcast_ref::<State<Link, Renderer::Paragraph>>();

            self.hovered_link =
                state.paragraph.hit_span(position).and_then(|span| {
                    if self.spans.as_ref().as_ref().get(span)?.link.is_some() {
                        Some(span)
                    } else {
                        None
                    }
                });
        } else {
            self.hovered_link = None;
        }

        if was_hovered != self.hovered_link.is_some() {
            shell.request_redraw();
        }

        if let Some(on_hover) = &self.on_link_hover
            && matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft))
        {
            let state = tree.state.downcast_mut::<State<Link, Renderer::Paragraph>>();
            if state.last_hovered != self.hovered_link
                || (self.reported_hover && self.hovered_link.is_none())
            {
                state.last_hovered = self.hovered_link;
                let link = self.hovered_link.and_then(|span| {
                    self.spans.as_ref().as_ref().get(span)?.link.clone()
                });
                shell.publish(on_hover(link));
            }
        }

        if let Some((event_matches, on_hit)) = &self.on_text_hit
            && let Some(at) = cursor.position_in(layout.bounds())
            && event_matches(event)
        {
            let state = tree.state.downcast_ref::<State<Link, Renderer::Paragraph>>();
            if let Some(core::text::Hit::CharOffset(offset)) = state.paragraph.hit_test(at) {
                shell.publish(on_hit(offset));
                shell.capture_event();
                return;
            }
        }

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(handler) = &self.on_link_context
                    && let Some(span) = self.hovered_link
                    && let Some(link) = self.spans.as_ref().as_ref().get(span)
                        .and_then(|span| span.link.as_ref())
                {
                    shell.publish(handler(link.clone()));
                    shell.capture_event();
                } else if let Some(on_right) = &self.on_right_text_hit
                    && let Some(at) = cursor.position_in(layout.bounds())
                {
                    let state = tree
                        .state
                        .downcast_ref::<State<Link, Renderer::Paragraph>>();
                    if let Some(core::text::Hit::CharOffset(offset)) =
                        state.paragraph.hit_test(at)
                    {
                        shell.publish(on_right(offset));
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let state = tree
                    .state
                    .downcast_mut::<State<Link, Renderer::Paragraph>>();

                if self.on_link_click.is_some() && self.hovered_link.is_some() {
                    state.span_pressed = self.hovered_link;
                    shell.capture_event();
                } else if self.on_selection.is_some() {
                    state.select_from = cursor.position_in(layout.bounds())
                        .and_then(|at| state.paragraph.hit_test(at))
                        .map(|core::text::Hit::CharOffset(offset)| offset);
                    if state.select_from.is_some() {
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let state = tree.state.downcast_ref::<State<Link, Renderer::Paragraph>>();
                // Past an edge, the nearest letter is the one meant.
                let bounds = layout.bounds();
                let nearest = cursor.position().map(|at| {
                    Point::new(
                        (at.x - bounds.x).clamp(0., bounds.width),
                        (at.y - bounds.y).clamp(0., (bounds.height - 1.).max(0.)),
                    )
                });
                if let (Some(from), Some(at), Some(on_selection)) =
                    (state.select_from, nearest, &self.on_selection)
                    && let Some(core::text::Hit::CharOffset(to)) = state.paragraph.hit_test(at)
                {
                    shell.publish(on_selection(from.min(to)..from.max(to)));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let state = tree
                    .state
                    .downcast_mut::<State<Link, Renderer::Paragraph>>();

                match state.span_pressed {
                    Some(span) if Some(span) == self.hovered_link => {
                        if let Some(on_link_clicked) = &self.on_link_click
                            && let Some(link) = self.spans.as_ref().as_ref()
                                .get(span)
                                .and_then(|span| span.link.clone())
                        {
                            shell.publish(on_link_clicked(link));
                        }
                    }
                    _ => {}
                }

                state.span_pressed = None;
                if state.select_from.take().is_some() {
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.hovered_link.is_some() {
            mouse::Interaction::Pointer
        } else if self.on_selection.is_some() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

fn layout<Link, Renderer>(
    state: &mut State<Link, Renderer::Paragraph>,
    renderer: &Renderer,
    limits: &layout::Limits,
    width: Length,
    height: Length,
    spans: &[Span<'_, Link, Renderer::Font>],
    line_height: LineHeight,
    size: Option<Pixels>,
    font: Option<Renderer::Font>,
    align_x: Alignment,
    align_y: alignment::Vertical,
    wrapping: Wrapping,
) -> layout::Node
where
    Link: Clone,
    Renderer: core::text::Renderer,
{
    layout::sized(limits, width, height, |limits| {
        let bounds = limits.max();

        let size = size.unwrap_or_else(|| renderer.default_size());
        let font = font.unwrap_or_else(|| renderer.default_font());

        let text_with_spans = || core::Text {
            content: spans,
            bounds,
            size,
            line_height,
            font,
            align_x,
            align_y,
            shaping: Shaping::Advanced,
            wrapping,
        };

        if state.spans != spans {
            state.paragraph =
                Renderer::Paragraph::with_spans(text_with_spans());
            state.spans = spans.iter().cloned().map(Span::to_static).collect();
        } else {
            match state.paragraph.compare(core::Text {
                content: (),
                bounds,
                size,
                line_height,
                font,
                align_x,
                align_y,
                shaping: Shaping::Advanced,
                wrapping,
            }) {
                core::text::Difference::None => {
                    return state.paragraph.min_bounds();
                }
                core::text::Difference::Bounds => {
                    state.paragraph.resize(bounds);
                }
                core::text::Difference::Shape => {
                    state.paragraph =
                        Renderer::Paragraph::with_spans(text_with_spans());
                }
            }
        }

        state.regions.get_mut().clear();
        state.paragraph.min_bounds()
    })
}

impl<'a, Link, Message, Theme, Renderer>
    FromIterator<Span<'a, Link, Renderer::Font>>
    for Rich<'a, Link, Message, Theme, Renderer>
where
    Link: Clone + 'a,
    Theme: Catalog,
    Renderer: core::text::Renderer,
    Renderer::Font: 'a,
{
    fn from_iter<T: IntoIterator<Item = Span<'a, Link, Renderer::Font>>>(
        spans: T,
    ) -> Self {
        Self::with_spans(spans.into_iter().collect::<Vec<_>>())
    }
}

impl<'a, Link, Message, Theme, Renderer>
    From<Rich<'a, Link, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Link: Clone + 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer + 'a,
{
    fn from(
        text: Rich<'a, Link, Message, Theme, Renderer>,
    ) -> Element<'a, Message, Theme, Renderer> {
        Element::new(text)
    }
}
