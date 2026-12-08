//! The reading chrome shared by Markdown, photographs and SVG.

use iced::widget::{
    Row, button, column, container, mouse_area, row, scrollable, space, stack, text,
};
use iced::{Center, Color, Element, Fill, Length, Theme};

use super::{self as bar, BarScale, Glyph};
use crate::ui::{Icon, style};

pub const HEIGHT: f32 = 54.;
#[cfg(target_os = "macos")]
pub const TRAFFIC_LIGHT_ROOM: f32 = crate::title_bar_macos::BUTTONS_END;
#[cfg(not(target_os = "macos"))]
pub const TRAFFIC_LIGHT_ROOM: f32 = 4.;
pub const LEADING: f32 = 44.;
pub const PITCH: f32 = 42.;
pub const END: f32 = 10.;
pub const NAME_GAP: f32 = 16.;
pub const NAME_FIRST: f32 = 100.;
pub const SCALE: BarScale = BarScale::Windowed;

pub(crate) fn bar<'a, M: Clone + 'a>(
    controls: Row<'a, M>,
    drag: Option<M>,
    scrolled: bool,
) -> Element<'a, M> {
    let surface = mouse_area(space().width(Fill).height(Fill));
    let surface = match drag {
        Some(message) => surface.on_press(message),
        None => surface,
    };
    let surface = container(surface)
        .padding(iced::Padding::default().top(5).left(5).right(5))
        .width(Fill)
        .height(Fill);
    let controls = container(controls.push(space().width(END)).align_y(Center))
        .width(Fill)
        .height(Fill)
        .align_y(Center);
    let mut bar = stack![surface, controls].width(Fill).height(HEIGHT);
    if scrolled {
        let hairline = container(space().width(Fill).height(1.))
            .style(|theme| container::Style::default().background(bar::scrolled_edge(theme, 1.)));
        bar = bar.push(container(hairline).width(Fill).align_bottom(HEIGHT));
    }
    container(bar).style(bar::paper).into()
}

pub fn leading<'a, M: Clone + 'a>(control: Option<Element<'a, M>>) -> Row<'a, M> {
    let row = row![space().width(TRAFFIC_LIGHT_ROOM)];
    let row = if let Some(control) = control {
        row.push(control)
    } else {
        row
    };
    row.push(space().width(8))
}

pub fn tool<'a, M: Clone + 'a>(
    glyph: Glyph,
    label: impl Into<String>,
    message: Option<M>,
    active: bool,
    pitch: f32,
) -> Element<'a, M> {
    bar::glyph_button_with_tail(
        glyph,
        label.into(),
        message,
        active,
        pitch - glyph.width_at(SCALE),
        0.,
        SCALE,
        false,
    )
}

pub fn measure(content: &str, size: f32, font: iced::Font) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self as layout, Paragraph as _};
    Paragraph::with_text(layout::Text {
        content,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout::Shaping::Advanced,
        wrapping: layout::Wrapping::None,
    })
    .min_width()
}

pub fn heading<'a, M: Clone + 'a>(
    name: &str,
    subtitle: Element<'a, M>,
    width: f32,
    on_press: M,
    on_drag: Option<M>,
    active: bool,
) -> Element<'a, M> {
    let font = bar::name_font();
    let fitted = bar::fit_name(name, |s| measure(s, 15., font).ceil() + 1. <= width);
    let shortened = fitted != name;
    let label = text(fitted)
        .size(15)
        .font(font)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::title(t)),
        });
    let two_lines = button(column![label, subtitle])
        .padding(0)
        .style(|_, _| button::Style::default())
        .on_press(on_press);
    let tile = bar::title_drag(two_lines.into(), (!active).then_some(on_drag).flatten());
    #[cfg(target_os = "macos")]
    let tile = bar::title_tile(tile, active, SCALE);
    let boxed: Element<'a, M> = container(tile).width(width).clip(true).into();
    if shortened && !active {
        bar::hover(boxed, name.to_owned())
    } else {
        boxed
    }
}

pub fn subtitle<'a, M: 'a>(label: String) -> Element<'a, M> {
    text(label)
        .size(12.5)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::paper_hint(t)),
        })
        .into()
}

pub fn menu_hint(theme: &Theme) -> Color {
    bar::paper_hint(theme)
}

pub fn link(theme: &Theme) -> Color {
    bar::active_ink(theme)
}

pub fn selected(theme: &Theme) -> Color {
    bar::tool_sel_fill(theme)
}

pub fn on_accent(theme: &Theme) -> Color {
    bar::cta_ink(theme)
}

pub fn content_rule(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.20
    } else {
        0.18
    })
}

pub fn field(theme: &Theme) -> container::Style {
    container::Style::default()
        .background(bar::field(theme))
        .border(iced::border::rounded(9))
}

pub fn menu<'a, M: Clone + 'a>(content: iced::widget::Column<'a, M>) -> Element<'a, M> {
    let scroll = scrollable(container(content.width(236)).padding([9, 9]))
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(3),
        ))
        .height(Length::Shrink)
        .width(Fill)
        .style(|theme, status| {
            let mut st = style::scrollbar(theme, status);
            #[cfg(target_os = "macos")]
            crate::pdf::window::reading_scroll::transparent(&mut st);
            st
        });
    #[cfg(target_os = "macos")]
    let body: Element<'a, M> = crate::pdf::window::reading_scroll::decorate(
        scroll,
        crate::pdf::window::reading_scroll::Kind::Menu,
    );
    #[cfg(not(target_os = "macos"))]
    let body: Element<'a, M> = scroll.into();
    container(body)
        .width(super::popover::MORE_WIDTH)
        .style(bar::menu_surface)
        .into()
}

pub fn menu_label<'a, M: 'a>(label: String) -> Element<'a, M> {
    container(text(label).size(10).style(|t| text::Style {
        color: Some(menu_hint(t)),
    }))
    .padding(iced::Padding::default().left(2).bottom(2))
    .into()
}

pub fn menu_row<'a, M: Clone + 'a>(
    icon: Icon,
    label: impl Into<String>,
    hint: &str,
    message: Option<M>,
) -> Element<'a, M> {
    let icon = container(crate::ui::icon(icon, 15.)).width(15).center_x(15);
    button(
        row![
            icon,
            text(label.into()).size(12).wrapping(text::Wrapping::None),
            space().width(Fill),
            text(hint.to_owned()).size(10.5).style(|t| text::Style {
                color: Some(menu_hint(t))
            }),
        ]
        .spacing(7)
        .height(Fill)
        .align_y(Center),
    )
    .height(26)
    .width(Fill)
    .padding([0, 7])
    .on_press_maybe(message)
    .style(|t, status| bar::menu_row_style(t, status, false))
    .into()
}

/// Clean Enter-to-save Cove filename popover shared by Markdown, Photo and SVG
/// (matching PDF's popover: Cove-styled field that submits on Return, plus
/// folder name and subtle Show in Finder pill underneath — no redundant Rename row).
pub fn name_popover_card<'a, M: Clone + 'a>(
    path: &std::path::Path,
    input_id: iced::widget::Id,
    draft: &str,
    saving: bool,
    on_input: impl Fn(String) -> M + 'a,
    on_submit: M,
    on_reveal: M,
) -> Element<'a, M> {
    use iced::widget::text_input;
    let (short_folder, full_folder) = crate::rename::folder_labels(path);
    let mut input = text_input(&crate::fl!("reading-rename-file"), draft)
        .id(input_id)
        .size(13)
        .padding([5, 7])
        .width(Fill)
        .style(move |t: &Theme, status| {
            let mut s = bar::search_input_style(t, status);
            let dark = t.extended_palette().is_dark;
            s.background = bar::field(t).into();
            s.selection = Color {
                a: if dark { 0.34 } else { 0.24 },
                ..bar::accent(t)
            };
            s.border = iced::border::rounded(6).width(1).color(if saving {
                bar::search_outline(t)
            } else {
                Color {
                    a: 0.55,
                    ..bar::accent(t)
                }
            });
            if saving {
                s.value = Color {
                    a: 0.65,
                    ..bar::title(t)
                };
            }
            s
        });
    if !saving {
        input = input.on_input(on_input).on_submit(on_submit);
    }
    let folder_label = text(short_folder)
        .size(11)
        .wrapping(text::Wrapping::None)
        .style(|t| text::Style {
            color: Some(bar::paper_hint(t)),
        });
    let folder: Element<'a, M> = if full_folder.is_empty() {
        folder_label.into()
    } else {
        bar::hover(folder_label, full_folder)
    };
    let footer: Element<'a, M> = if saving {
        text(crate::fl!("rename-renaming"))
            .size(11)
            .style(|t| text::Style {
                color: Some(bar::paper_hint(t)),
            })
            .into()
    } else {
        let reveal = button(
            container(text(crate::fl!("reading-reveal-file")).size(11))
                .height(Fill)
                .align_y(Center),
        )
        .height(24)
        .padding([0, 7])
        .on_press(on_reveal)
        .style(|t, status| bar::menu_row_style(t, status, false));
        row![folder, space().width(Fill), reveal]
            .align_y(Center)
            .spacing(8)
            .into()
    };
    container(column![input, footer].spacing(8).width(Fill))
        .padding(12)
        .width(Fill)
        .style(bar::menu_surface)
        .into()
}

pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    container(
        container(space().width(Fill).height(1))
            .style(|t| container::Style::default().background(content_rule(t))),
    )
    .padding([3, 0])
    .into()
}

pub fn segment<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    chosen: bool,
    message: M,
) -> Element<'a, M> {
    button(container(content).center_x(Fill))
        .padding([5, 1])
        .on_press(message)
        .style(move |t, status| bar::segment_style(t, status, chosen))
        .into()
}

pub fn commit_on_outside<'a, M: Clone + 'a>(
    input: Element<'a, M>,
    commit: M,
    cancel: M,
) -> Element<'a, M> {
    use iced::keyboard::{self, Key, key::Named};
    use iced::{Event, mouse};
    Element::new(
        crate::ui::bound::Bound::new((), input).observe(move |event, cursor, bounds| match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Escape),
                ..
            }) => Some((cancel.clone(), true)),
            Event::Mouse(mouse::Event::ButtonPressed(_)) if !cursor.is_over(bounds) => {
                Some((commit.clone(), false))
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                ..
            })
            | Event::Window(iced::window::Event::Unfocused) => Some((commit.clone(), false)),
            _ => None,
        }),
    )
}

struct ContextAnchor<'a, M> {
    content: Element<'a, M>,
    open: Box<dyn Fn(iced::Point) -> M + 'a>,
    capture_right: bool,
}

impl<M> iced::advanced::Widget<M, Theme, iced::Renderer> for ContextAnchor<'_, M> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<iced::keyboard::Modifiers>()
    }
    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(iced::keyboard::Modifiers::empty())
    }
    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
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
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        viewport: &iced::Rectangle,
    ) {
        use iced::{Event, keyboard, mouse};
        let modifiers = tree.state.downcast_mut::<keyboard::Modifiers>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(next)) => *modifiers = *next,
            Event::Window(iced::window::Event::Unfocused) => {
                *modifiers = keyboard::Modifiers::empty();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    shell.publish((self.open)(at));
                    if self.capture_right {
                        shell.capture_event();
                        return;
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cfg!(target_os = "macos") && modifiers.control() =>
            {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    shell.publish((self.open)(at));
                    shell.capture_event();
                    return;
                }
            }
            _ => {}
        }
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
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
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
        tree: &'b mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &iced::Rectangle,
        translation: iced::Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Captures right-click and macOS Control-click directly on a specific target
/// item so its stable identity and click position are published together.
pub fn on_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    open: impl Fn(iced::Point) -> M + 'a,
) -> Element<'a, M> {
    Element::new(ContextAnchor {
        content,
        open: Box::new(open),
        capture_right: true,
    })
}

/// Anchors a context menu popover over `content` without intercepting clicks
/// itself (used when individual children open the menu with `on_context`).
pub fn context_overlay<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    dismiss: M,
) -> Element<'a, M> {
    super::popover::anchored_popover(
        content,
        point.map(|_| menu()),
        super::popover::Placement::Context(point.unwrap_or(iced::Point::ORIGIN)),
        true,
        dismiss,
    )
}

/// Open a menu at the click's window coordinates, independently of the
/// image or text's scroll offset. Children may refine its contents.
pub fn with_context<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    point: Option<iced::Point>,
    menu: impl FnOnce() -> Element<'a, M>,
    context: impl Fn(Option<iced::Point>) -> M + 'a,
) -> Element<'a, M> {
    let dismiss = context(None);
    let anchor = Element::new(ContextAnchor {
        content,
        open: Box::new(move |at| context(Some(at))),
        capture_right: false,
    });
    context_overlay(anchor, point, menu, dismiss)
}

pub fn sheet<'a, M: Clone + 'a>(
    title: String,
    content: Element<'a, M>,
    width: f32,
    close: M,
    resize: impl Fn(crate::ui::resize::Drag) -> M + 'a,
) -> Element<'a, M> {
    let close = bar::hover(
        button(crate::ui::icon(Icon::Close, 16))
            .padding(5)
            .on_press(close)
            .style(|t, status| bar::menu_row_style(t, status, false)),
        crate::fl!("common-close"),
    );
    let header = row![
        text(title).size(15).font(bar::name_font()),
        space().width(Fill),
        close,
    ]
    .align_y(Center)
    .padding([8, 12]);
    let scroll = scrollable(container(content).padding([4, 12]))
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .margin(3),
        ))
        .height(Fill)
        .style(|theme, status| {
            let mut st = style::scrollbar(theme, status);
            #[cfg(target_os = "macos")]
            crate::pdf::window::reading_scroll::transparent(&mut st);
            st
        });
    #[cfg(target_os = "macos")]
    let content: Element<'a, M> = crate::pdf::window::reading_scroll::decorate(
        scroll,
        crate::pdf::window::reading_scroll::Kind::Menu,
    );
    #[cfg(not(target_os = "macos"))]
    let content: Element<'a, M> = scroll.into();
    crate::ui::resize::on_left_edge(
        container(column![header, content])
            .width(width)
            .height(Fill)
            .style(|t| {
                container::Style::default()
                    .background(bar::menu_fill(t))
                    .color(bar::ink(t))
            }),
        resize,
    )
}

pub fn fact<'a, M: 'a>(label: String, value: String) -> Element<'a, M> {
    row![
        text(label).size(11).width(104).style(|t| text::Style {
            color: Some(menu_hint(t))
        }),
        text(value).size(12).wrapping(text::Wrapping::WordOrGlyph),
    ]
    .spacing(8)
    .into()
}

pub fn grouped_number(value: impl ToString) -> String {
    let digits = value.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}
