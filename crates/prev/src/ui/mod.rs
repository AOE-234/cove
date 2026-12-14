//! prev's interface: scramble-ui, the Material Design 3 components and
//! desktop integration shared by Scramble Tools apps, and prev's own
//! export dialog.

pub use scramble_ui::*;

/// scramble-ui's styles, with Cove's own tooltip card. The names defined
/// here take the place of the library's, so every tooltip in Cove uses them.
pub mod style {
    pub use scramble_ui::style::*;

    use iced::widget::container;
    use iced::{Background, Theme, border};

    /// The hover-help card, in the theme's inverse colours. Light mode keeps
    /// the library's dark card. In dark mode the library's card is a cool
    /// slate, so Cove inverts its own warm roles instead: the dark theme's
    /// title ink becomes the card and its surface the text (cream on
    /// espresso in Cove's palette), well over 4.5:1.
    pub fn tooltip(theme: &Theme) -> container::Style {
        let scheme = scramble_ui::Scheme::of(theme);
        if !scheme.dark {
            return scramble_ui::style::tooltip(theme);
        }
        let (fill, ink) = tooltip_colors(&scheme);
        container::Style {
            background: Some(Background::Color(fill)),
            text_color: Some(ink),
            border: border::rounded(scramble_ui::shape::EXTRA_SMALL),
            ..container::Style::default()
        }
    }

    /// The tooltip card's fill and text colours for `scheme`.
    pub fn tooltip_colors(scheme: &scramble_ui::Scheme) -> (iced::Color, iced::Color) {
        if scheme.dark {
            (scheme.on_surface, scheme.surface)
        } else {
            (scheme.inverse_surface, scheme.inverse_on_surface)
        }
    }
}

/// scramble-ui's popovers, each owning the pointer over its surface, as Cove's
/// reading-bar popovers do, so the page beneath (an eraser or the laser) can
/// never hide the pointer over an open menu (wish #143).
pub mod popover {
    pub use scramble_ui::popover::*;

    use iced::Element;

    /// The library's popover, owning the pointer over its surface.
    pub fn popover<'a, Message: Clone + 'a>(
        anchor: impl Into<Element<'a, Message>>,
        content: Option<Element<'a, Message>>,
        on_dismiss: Message,
    ) -> Element<'a, Message> {
        hover_popover(anchor, content, on_dismiss, false)
    }

    pub fn hover_popover<'a, Message: Clone + 'a>(
        anchor: impl Into<Element<'a, Message>>,
        content: Option<Element<'a, Message>>,
        on_dismiss: Message,
        dismiss_on_leave: bool,
    ) -> Element<'a, Message> {
        super::reading::popover::solid(
            scramble_ui::popover::popover(anchor, content, on_dismiss)
                .dismiss_on_leave(dismiss_on_leave),
        )
    }
}

/// scramble-ui's components, with Cove's tooltip card in its plain tooltips.
pub mod component {
    pub use scramble_ui::component::*;

    use iced::Element;
    use iced::widget::{container, text, tooltip};
    use scramble_ui::{Icon, Type, button, font};

    const TOOLTIP_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

    /// The height a save-failure dialog needs to stack its three buttons
    /// cleanly below the 54 pt top bar with generous margins.
    const STACKED_ROOM: f32 = 460.0;

    /// Over `base`, the question for closing a window whose last save
    /// failed (wish 207), `supporting` saying what failed: Export a Copy…,
    /// Close Without Saving and Cancel, each on one line. Side by side they
    /// did not fit the dialog's width, and Export a Copy… broke onto a
    /// second line. With room they stack like a Mac alert (centered icon,
    /// title, body and equal full-width pill buttons); in a shorter or
    /// narrower window, Export a Copy… spans the card over Cancel and Close
    /// Without Saving side by side, seated cleanly below macOS's 54 pt top
    /// bar with real breathing room on all four sides.
    pub fn unsaved_dialog<'a, Message: Clone + 'a>(
        base: impl Into<Element<'a, Message>>,
        supporting: String,
        cancel: Message,
        discard: Message,
        export: Message,
    ) -> Element<'a, Message> {
        use button::{Kind, Size as ButtonSize};
        use iced::{Fill, Padding};
        use iced::widget::{column, row};
        let overlay = iced::widget::responsive(move |size| {
            let tall = size.height >= STACKED_ROOM && size.width >= 480.0;
            let top_inset: f32 = if cfg!(target_os = "macos") {
                if tall { 54.0 + 16.0 } else { 54.0 + 10.0 }
            } else if tall {
                16.0
            } else {
                10.0
            };
            let bottom_inset: f32 = if tall { 16.0 } else { 10.0 };
            let side_inset: f32 = if tall { 24.0 } else { 14.0 };
            let card_width = if tall {
                380.0_f32.min((size.width - 2.0 * side_inset).max(280.0))
            } else {
                (size.width - 2.0 * side_inset).clamp(280.0, 392.0)
            };
            let btn_size = if tall {
                ButtonSize::Small
            } else {
                ButtonSize::ExtraSmall
            };
            let export_btn = button::button(Kind::Filled, crate::fl!("pdf-unsaved-export"))
                .size(btn_size)
                .on_press(export.clone())
                .width(Fill);
            let discard_btn = button::button(Kind::Tonal, crate::fl!("pdf-unsaved-discard"))
                .size(btn_size)
                .on_press(discard.clone())
                .width(Fill);
            let cancel_btn = button::button(Kind::Outlined, crate::fl!("common-cancel"))
                .size(btn_size)
                .on_press(cancel.clone())
                .width(Fill);
            let actions: Element<'a, Message> = if tall {
                column![export_btn, discard_btn, cancel_btn]
                    .spacing(8)
                    .width(Fill)
                    .into()
            } else {
                column![export_btn, row![cancel_btn, discard_btn].spacing(8)]
                    .spacing(8)
                    .width(Fill)
                    .into()
            };
            let mut body = column![].spacing(if tall { 12 } else { 8 }).width(Fill);
            if tall {
                body = body.push(
                    container(scramble_ui::icon::icon(Icon::Warning, 24).style(
                        |theme: &iced::Theme| text::Style {
                            color: Some(scramble_ui::Scheme::of(theme).secondary),
                        },
                    ))
                    .center_x(Fill),
                );
            }
            let title_type = if tall {
                Type::TitleLarge
            } else {
                Type::TitleMedium
            };
            let support_type = if tall {
                Type::BodyMedium
            } else {
                Type::BodySmall
            };
            body = body
                .push(container(font::styled(crate::fl!("pdf-unsaved-title"), title_type).center()).center_x(Fill))
                .push(
                    container(
                        font::styled(supporting.clone(), support_type)
                            .center()
                            .style(super::style::on_surface_variant),
                    )
                    .center_x(Fill),
                )
                .push(container(actions).width(Fill).padding(Padding {
                    top: if tall { 8.0 } else { 4.0 },
                    ..Padding::ZERO
                }));
            let pad = if tall {
                Padding::from([24.0, 24.0])
            } else {
                Padding::from([14.0, 18.0])
            };
            let card = container(body)
                .padding(pad)
                .width(card_width)
                .style(super::style::dialog);
            iced::widget::opaque(
                container(scramble_ui::enter::grow(card))
                    .center(Fill)
                    .padding(Padding {
                        top: top_inset,
                        right: side_inset,
                        bottom: bottom_inset,
                        left: side_inset,
                    })
                    .style(super::style::scrim),
            )
        });
        iced::widget::stack![base.into(), overlay].into()
    }

    fn card<'a, Message: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
        container(font::styled(label, Type::BodySmall))
            .padding([4, 8])
            .style(super::style::tooltip)
            .into()
    }

    /// A plain tooltip below `content`.
    pub fn tip<'a, Message: 'a>(
        content: impl Into<Element<'a, Message>>,
        label: impl text::IntoFragment<'a>,
    ) -> Element<'a, Message> {
        if tooltips_suppressed() {
            return content.into();
        }
        tooltip(content, card(label), tooltip::Position::Bottom)
            .gap(4)
            .delay(TOOLTIP_DELAY)
            .into()
    }

    /// A plain tooltip above `content`, for controls over something the
    /// tooltip would cover below, such as a bar over a text field.
    pub fn tip_above<'a, Message: 'a>(
        content: impl Into<Element<'a, Message>>,
        label: impl text::IntoFragment<'a>,
    ) -> Element<'a, Message> {
        if tooltips_suppressed() {
            return content.into();
        }
        tooltip(content, card(label), tooltip::Position::Top)
            .gap(4)
            .delay(TOOLTIP_DELAY)
            .into()
    }

    /// An icon button with a tooltip naming it.
    pub fn tool<'a, Message: Clone + 'a>(
        glyph: Icon,
        label: impl text::IntoFragment<'a>,
        message: Option<Message>,
    ) -> Element<'a, Message> {
        tip(button::icon_button(glyph).on_press_maybe(message), label)
    }

    /// A toggle icon button with a tooltip.
    pub fn toggle_tool<'a, Message: Clone + 'a>(
        glyph: Icon,
        label: impl text::IntoFragment<'a>,
        selected: bool,
        message: Message,
    ) -> Element<'a, Message> {
        tip(
            button::icon_button(glyph)
                .selected(selected)
                .on_press(message),
            label,
        )
    }

    /// The "More" button and its menu of the tools that did not fit.
    pub fn overflow<'a, Message: Clone + 'a>(
        hidden: Vec<Element<'a, Message>>,
        open: bool,
        on_toggle: Message,
        on_close: Message,
    ) -> Element<'a, Message> {
        let anchor = tip(
            button::icon_button(Icon::MoreVert)
                .selected(open)
                .on_press(on_toggle),
            scramble_ui::labels::get().more,
        );
        let content = open.then(|| {
            scramble_ui::popover::surface(
                iced::widget::column(
                    hidden
                        .into_iter()
                        .map(|group| container(group).padding([4, 12]).into()),
                )
                .spacing(4),
            )
        });
        super::reading::popover::solid(
            scramble_ui::popover::popover(anchor, content, on_close).close_on_choice(),
        )
    }

    /// A connected button group where each button has its own tooltip.
    pub fn connected_with_tips<'a, Message: Clone + 'a>(
        buttons: Vec<(button::Button<'a, Message>, Option<text::Fragment<'a>>)>,
    ) -> Element<'a, Message> {
        connected_group(buttons, |button, label| match label {
            Some(label) => tip(button, label),
            None => button.into(),
        })
    }

    /// Longer reading explanations share the same delay as More.
    pub fn connected_with_help<'a, Message: Clone + 'a>(
        buttons: Vec<(button::Button<'a, Message>, &'static str)>,
    ) -> Element<'a, Message> {
        connected_group(buttons, |button, help| {
            super::reading::controls::settings_help(button, help)
        })
    }

    fn connected_group<'a, Message: Clone + 'a, T>(
        buttons: Vec<(button::Button<'a, Message>, T)>,
        decorate: impl Fn(button::Button<'a, Message>, T) -> Element<'a, Message>,
    ) -> Element<'a, Message> {
        use button::Position;
        let count = buttons.len();
        crate::ui::dir::row(
            buttons
                .into_iter()
                .enumerate()
                .map(|(index, (button, label))| {
                    let position = match (index, count) {
                        (_, 1) => Position::Alone,
                        (0, _) => Position::First,
                        (index, count) if index + 1 == count => Position::Last,
                        _ => Position::Middle,
                    };
                    decorate(button.position(position), label)
                }),
        )
        .spacing(2)
        .align_y(iced::Center)
        .into()
    }

    /// A tab in [`tabs`]: the library's, so callers build it the same way.
    pub struct Tab<'a, Message> {
        pub label: &'a str,
        /// Shows the icon instead of the label, which becomes a tooltip.
        pub icon: Option<Icon>,
        pub selected: bool,
        pub on_press: Message,
    }

    /// Primary tabs with an indicator under the selected one: the
    /// library's tab row, laid out and drawn the same, whose icon tabs
    /// name themselves in Cove's tooltip card rather than the library's.
    pub fn tabs<'a, Message: Clone + 'a>(tabs: Vec<Tab<'a, Message>>) -> Element<'a, Message> {
        tabs_with_type(tabs, Type::TitleSmall)
    }

    pub fn tabs_with_type<'a, Message: Clone + 'a>(
        tabs: Vec<Tab<'a, Message>>,
        label_type: Type,
    ) -> Element<'a, Message> {
        use iced::widget::{rule, space};
        use iced::{Fill, Theme};
        use scramble_ui::button::{Kind, Shape};
        use scramble_ui::{Scheme, icon};
        // Six Settings tabs have one much longer label. Give Appearance
        // the extra width it needs at the 420 pt window minimum.
        let settings = tabs.len() == 6 && tabs.iter().all(|tab| tab.icon.is_none());
        let tabs = crate::ui::dir::row(tabs.into_iter().map(|tab| {
            let width = if settings {
                iced::Length::FillPortion(match tab.label.chars().count() {
                    10.. => 13, 9 => 10, _ => 9,
                })
            } else { Fill };
            let selected = tab.selected;
            let label: Element<'a, Message> = match tab.icon {
                Some(glyph) if selected => icon::filled(glyph, 22).into(),
                Some(glyph) => icon::icon(glyph, 22).into(),
                None => font::styled(tab.label, label_type).into(),
            };
            let indicator = container(space().height(3))
                .width(Fill)
                .padding([0, 12])
                .style(move |theme: &Theme| {
                    let scheme = Scheme::of(theme);
                    if selected {
                        container::Style {
                            background: Some(scheme.primary.into()),
                            border: iced::border::rounded(iced::border::top(3)),
                            ..Default::default()
                        }
                    } else {
                        Default::default()
                    }
                });
            let body = button::custom(Kind::Tab, label)
                .shape(Shape::Flat)
                .selected(selected)
                .height(45.0)
                .width(Fill)
                .on_press(tab.on_press);
            let body: Element<'a, Message> = match tab.icon {
                Some(_) => tip(body, tab.label),
                None => body.into(),
            };
            crate::ui::dir::column([body, indicator.into()])
                .width(width)
                .into()
        }));
        crate::ui::dir::column([
            tabs.into(),
            rule::horizontal(1).style(super::style::divider).into(),
        ])
        .into()
    }

    /// A connected button group, where one choice is selected.
    pub fn connected<'a, Message: Clone + 'a>(
        buttons: Vec<button::Button<'a, Message>>,
    ) -> Element<'a, Message> {
        connected_with_tips(buttons.into_iter().map(|button| (button, None)).collect())
    }
}

pub mod bound;
pub(crate) mod key_button;
pub mod color_picker;
pub mod drag_region;
pub mod export;
pub mod renew;
pub mod selection_pill;
pub mod spinner;
pub mod text_field;

use iced::Element;

/// The open button a window's toolbar starts with.
pub fn open_file<'a, Message: Clone + 'a>(message: Message) -> Element<'a, Message> {
    component::tool(Icon::FolderOpen, crate::fl!("action-open"), Some(message))
}

/// The close button for a window without a toolbar, where the window
/// manager draws no title bar to close it from, such as on Hyprland or
/// niri.
pub fn close_window<'a, Message: Clone + 'a>(message: Message) -> Option<Element<'a, Message>> {
    (!desktop::draws_title_bars())
        .then(|| component::tool(Icon::Close, crate::fl!("menu-close"), Some(message)))
}

/// The full screen and close buttons a window's toolbar ends with where
/// the window manager draws no title bar to have them in.
pub fn window_buttons<'a, Message: Clone + 'a>(
    fullscreen: bool,
    toggle_fullscreen: Message,
    close: Message,
) -> Option<Element<'a, Message>> {
    let (glyph, label) = if fullscreen {
        (Icon::FullscreenExit, crate::fl!("menu-exit-full-screen"))
    } else {
        (Icon::Fullscreen, crate::fl!("menu-full-screen"))
    };
    Some(component::group([
        component::tool(glyph, label, Some(toggle_fullscreen)),
        close_window(close)?,
    ]))
}

/// The width of [`window_buttons`] in a toolbar.
pub const WINDOW_BUTTONS_WIDTH: f32 = component::TOOL_WIDTH * 2.0 + 4.0;

/// Room for a transparent system title bar `height` tall above `body`, in
/// the chrome color, so the bar shows prev's toolbar color behind its
/// buttons and title; a double-click on it gives `double_click`.
///
/// When the strip appears or goes, as on going into full screen and out,
/// the strip and the body start afresh, as when the strip used to be put
/// in and taken out. Only when `keep` allows it, and names what the
/// window showed before the change too, do the body's scrollers keep
/// their scroll positions, but not scrollers inside them (see [`renew`]).
/// Between such changes the strip stays in the widget
/// tree at zero height, as in full screen, so that each scroller has the
/// same place in the tree before and after. A column leaves out a child
/// of zero fixed height, so the strip sits in a container that shrinks to
/// it. At zero height it takes no room, draws nothing and no pointer is
/// ever over it, so the body is laid out, drawn and reached as on its own.
pub fn title_strip<'a, Message: Clone + 'a>(
    height: f32,
    double_click: Message,
    keep: Option<u64>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    window_title_strip(height, false, double_click, keep, body)
}

/// Keep the same full-screen transition semantics when a PDF draws its
/// own title row. The native strip then occupies zero additional points.
pub fn window_title_strip<'a, Message: Clone + 'a>(
    height: f32,
    integrated: bool,
    double_click: Message,
    keep: Option<u64>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    let shown = height > 0.0;
    let height = if integrated { 0.0 } else { height.max(0.0) };
    let strip = iced::widget::mouse_area(
        iced::widget::container(iced::widget::space())
            .width(iced::Fill)
            .height(height)
            .style(move |theme| {
                if height > 0.0 {
                    style::chrome(theme)
                } else {
                    iced::widget::container::Style::default()
                }
            }),
    )
    .on_double_click(double_click);
    let column = iced::widget::column![
        iced::widget::container(strip)
            .width(iced::Fill)
            .height(iced::Shrink),
        body
    ];
    renew::Renew::new(shown, keep, column).into()
}

#[cfg(test)]
mod tests {
    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::operation::{Operation, Scrollable};
    use iced::widget::{Id, column, operation, scrollable, space};
    use iced::{Rectangle, Size, Vector};
    use iced_runtime::user_interface::{Cache, UserInterface};

    struct Offset(Id, Option<Vector>);

    impl Operation for Offset {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            _bounds: Rectangle,
            _content_bounds: Rectangle,
            translation: Vector,
            _state: &mut dyn Scrollable,
        ) {
            if id == Some(&self.0) {
                self.1 = Some(translation);
            }
        }
    }

    /// Any window's scrolled content, an image or a Markdown file as well
    /// as a PDF, keeps its offset when the title bar strip goes in full
    /// screen and comes back.
    #[test]
    fn the_title_strip_keeps_what_is_under_it_scrolled() {
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            super::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let id = Id::unique();
        let view = |height: f32| {
            let content = scrollable(column![space().width(2000).height(5000)])
                .id(id.clone())
                .direction(scrollable::Direction::Both {
                    vertical: scrollable::Scrollbar::default(),
                    horizontal: scrollable::Scrollbar::default(),
                });
            super::title_strip(
                height,
                (),
                Some(0),
                super::renew::Carried::new(content).into(),
            )
        };
        let size = Size::new(800.0, 600.0);
        let mut ui = UserInterface::build(view(28.0), size, Cache::default(), &mut renderer);
        let Some(iced_runtime::Action::Widget(mut scroll)) =
            iced_runtime::task::into_stream(operation::scroll_to::<()>(
                id.clone(),
                scrollable::AbsoluteOffset {
                    x: Some(300.0),
                    y: Some(1700.0),
                },
            ))
            .and_then(|mut stream| {
                use iced::futures::StreamExt;
                iced::futures::executor::block_on(stream.next())
            })
        else {
            panic!("a widget operation")
        };
        ui.operate(&renderer, scroll.as_mut());
        let mut cache = ui.into_cache();
        for (height, size) in [
            (0.0, Size::new(1512.0, 982.0)),
            (28.0, size),
            (0.0, size),
            (28.0, size),
        ] {
            let mut ui = UserInterface::build(view(height), size, cache, &mut renderer);
            let mut offset = Offset(id.clone(), None);
            ui.operate(&renderer, &mut offset);
            assert_eq!(
                offset.1,
                Some(Vector::new(300.0, 1700.0)),
                "strip {height} at {size:?}"
            );
            cache = ui.into_cache();
        }
    }

    /// What a window showed before `title_strip`: the strip only while the
    /// title bar is there, and the body alone in full screen.
    fn conditional<'a>(height: f32, body: iced::Element<'a, u8>) -> iced::Element<'a, u8> {
        if height > 0.0 {
            column![
                iced::widget::mouse_area(
                    iced::widget::container(space())
                        .width(iced::Fill)
                        .height(height)
                        .style(super::style::chrome)
                )
                .on_double_click(1),
                body
            ]
            .into()
        } else {
            body
        }
    }

    /// A body that fills the window, takes a press anywhere and holds a
    /// scroller, with a coloured band at its top edge.
    fn body<'a>(id: &Id) -> iced::Element<'a, u8> {
        iced::widget::mouse_area(column![
            iced::widget::container(space())
                .width(iced::Fill)
                .height(3)
                .style(|_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Color::from_rgb(0.9, 0.1, 0.2).into()),
                    ..Default::default()
                }),
            scrollable(column![space().width(2000).height(5000)])
                .id(id.clone())
                .width(iced::Fill)
                .height(iced::Fill),
        ])
        .on_press(2)
        .into()
    }

    struct Bounds(Id, Option<Rectangle>);

    impl Operation for Bounds {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            bounds: Rectangle,
            _content_bounds: Rectangle,
            _translation: Vector,
            _state: &mut dyn Scrollable,
        ) {
            if id == Some(&self.0) {
                self.1 = Some(bounds);
            }
        }
    }

    /// With a title bar and without, the strip lays the body out, draws the
    /// window and hands on presses and double-clicks exactly as the
    /// conditional column did: at zero height it takes no room, draws no
    /// pixel and catches no click, even on the window's top row.
    #[test]
    fn the_title_strip_looks_and_acts_as_the_window_did() {
        use iced::advanced::clipboard;
        use iced::{Event, Point, mouse};
        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            super::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let size = Size::new(400.0, 300.0);
        let theme = iced::Theme::Light;
        let id = Id::unique();
        for height in [0.0, 0.25, 14.5, 27.75, 28.0] {
            // Laid out, drawn, and what presses and double-clicks give.
            let mut seen = Vec::new();
            for strip in [false, true] {
                let view = || {
                    if strip {
                        super::title_strip(height, 1, Some(0), body(&id))
                    } else {
                        conditional(height, body(&id))
                    }
                };
                let mut ui = UserInterface::build(view(), size, Cache::default(), &mut renderer);
                let mut bounds = Bounds(id.clone(), None);
                ui.operate(&renderer, &mut bounds);
                ui.draw(
                    &mut renderer,
                    &theme,
                    &iced::advanced::renderer::Style::default(),
                    mouse::Cursor::Unavailable,
                );
                let pixels: Vec<_> = [1.0, 1.5, 2.0]
                    .map(|scale: f32| {
                        let size = Size::new((400.0 * scale) as u32, (300.0 * scale) as u32);
                        renderer.screenshot(size, scale, iced::Color::WHITE)
                    })
                    .into();
                let mut cache = ui.into_cache();
                let mut messages = Vec::new();
                for y in [
                    0.0, 0.125, 0.25, 0.5, 14.0, 14.5, 14.75, 27.5, 27.75, 28.0, 28.25, 150.0,
                ] {
                    for _ in 0..2 {
                        let mut ui = UserInterface::build(view(), size, cache, &mut renderer);
                        let mut got = Vec::new();
                        let (_, status) = ui.update(
                            &[Event::Mouse(mouse::Event::ButtonPressed(
                                mouse::Button::Left,
                            ))],
                            mouse::Cursor::Available(Point::new(200.0, y)),
                            &mut renderer,
                            &mut clipboard::Null,
                            &mut got,
                        );
                        messages.push((y, got, status));
                        cache = ui.into_cache();
                    }
                }
                seen.push((bounds.1, pixels, messages));
            }
            let (before, after) = (&seen[0], &seen[1]);
            assert_eq!(after.0, before.0, "laid out, title bar {height}");
            assert!(after.0.is_some());
            assert!(after.1 == before.1, "drawn, title bar {height}");
            assert_eq!(after.2, before.2, "pressed, title bar {height}");
        }
    }

    /// A window with a field, a button and a scroller under its title bar
    /// strip, shown as `title_strip` shows it or, to compare, as the
    /// conditional column did, frame after frame with its state kept as
    /// iced keeps it.
    struct Lab {
        strip: bool,
        height: f32,
        renderer: iced::Renderer,
        cache: Option<Cache>,
        scroller: Id,
        field: Id,
        pointer: iced::mouse::Cursor,
    }

    const LAB: Size = Size::new(400.0, 300.0);

    impl Lab {
        fn new(strip: bool) -> Self {
            let renderer = iced::futures::executor::block_on(iced::Renderer::new(
                super::font::TEXT,
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
            let mut lab = Self {
                strip,
                height: 28.0,
                renderer,
                cache: None,
                scroller: Id::unique(),
                field: Id::unique(),
                pointer: iced::mouse::Cursor::Unavailable,
            };
            lab.events(&[]);
            lab
        }

        fn view(&self) -> iced::Element<'static, u8> {
            let body = column![
                iced::widget::row![
                    iced::widget::text_input("", "")
                        .id(self.field.clone())
                        .on_input(|_| 5)
                        .width(200),
                    iced::widget::button(space().width(100).height(60)).on_press(4),
                ],
                super::renew::Carried::new(
                    scrollable(column![space().width(iced::Fill).height(5000)])
                        .id(self.scroller.clone())
                        .width(iced::Fill)
                        .height(iced::Fill),
                ),
            ]
            .into();
            if self.strip {
                super::title_strip(self.height, 1, Some(0), body)
            } else {
                conditional(self.height, body)
            }
        }

        fn ui(&mut self) -> UserInterface<'static, u8, iced::Theme, iced::Renderer> {
            UserInterface::build(
                self.view(),
                LAB,
                self.cache.take().unwrap_or_default(),
                &mut self.renderer,
            )
        }

        /// A frame: `events`, then a redraw. What the window says.
        fn events(&mut self, events: &[iced::Event]) -> Vec<u8> {
            let mut events = events.to_vec();
            events.push(iced::Event::Window(iced::window::Event::RedrawRequested(
                iced::time::Instant::now(),
            )));
            let mut ui = self.ui();
            let mut messages = Vec::new();
            let _ = ui.update(
                &events,
                self.pointer,
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.cache = Some(ui.into_cache());
            messages
        }

        fn operate(&mut self, operation: &mut dyn Operation) {
            let mut ui = self.ui();
            ui.operate(&self.renderer, operation);
            self.cache = Some(ui.into_cache());
        }

        fn task(&mut self, task: iced::Task<()>) {
            use iced::futures::StreamExt;
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            let Some(iced_runtime::Action::Widget(mut operation)) =
                iced::futures::executor::block_on(stream.next())
            else {
                panic!("a widget operation")
            };
            self.operate(operation.as_mut());
        }

        /// The title bar's strip appears or goes, at the same size.
        fn title_bar(&mut self, height: f32) -> Vec<u8> {
            self.height = height;
            self.events(&[])
        }

        fn mouse(&mut self, event: iced::mouse::Event) -> Vec<u8> {
            self.events(&[iced::Event::Mouse(event)])
        }

        fn point(&mut self, x: f32, y: f32) -> Vec<u8> {
            let at = iced::Point::new(x, y);
            self.pointer = iced::mouse::Cursor::Available(at);
            self.mouse(iced::mouse::Event::CursorMoved { position: at })
        }

        /// The scroller's bounds, its content's, and how far it is
        /// scrolled.
        fn scroller(&mut self) -> (Rectangle, Rectangle, Vector) {
            struct Find(Id, Option<(Rectangle, Rectangle, Vector)>);
            impl Operation for Find {
                fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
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
                    if id == Some(&self.0) {
                        self.1 = Some((bounds, content_bounds, translation));
                    }
                }
            }
            let mut find = Find(self.scroller.clone(), None);
            self.operate(&mut find);
            find.1.expect("the scroller")
        }
    }

    const PRESS: iced::mouse::Event = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    const RELEASE: iced::mouse::Event =
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left);

    /// Does `sequence` in a window shown by `title_strip` and in one shown
    /// by the conditional column, each with the title bar's strip going
    /// in the middle of it (or, for the title bar's own sequence, going
    /// and coming back) and without; what the windows say must be the same
    /// in both.
    fn as_the_column_did(sequence: impl Fn(&mut Lab, bool) -> Vec<u8>) {
        let mut seen = Vec::new();
        for strip in [false, true] {
            for change in [false, true] {
                seen.push(sequence(&mut Lab::new(strip), change));
            }
        }
        assert_eq!(seen[2..], seen[..2]);
    }

    /// The strip going in the middle of a sequence, or not.
    fn gone(change: bool) -> f32 {
        if change { 0.0 } else { 28.0 }
    }

    /// When the title bar's strip goes, as on going into full screen, the
    /// window starts afresh, as it did when the strip was taken out of the
    /// tree, except that the scroller keeps its place: a scrollbar thumb
    /// held across the change no longer drags it, and the offset is the
    /// one from before. The conditional column started again at the top.
    #[test]
    fn a_scrollbar_held_across_a_change_of_title_bar_lets_go() {
        as_the_column_did(|lab, change| {
            let id = lab.scroller.clone();
            lab.task(operation::scroll_to(
                id,
                scrollable::AbsoluteOffset {
                    x: None,
                    y: Some(1700.0),
                },
            ));
            lab.events(&[]);
            let (bounds, content, offset) = lab.scroller();
            assert_eq!(offset.y, 1700.0);
            // The thumb, held at its middle and dragged down.
            let thumb = bounds.height * bounds.height / content.height;
            let top = offset.y / (content.height - bounds.height) * (bounds.height - thumb);
            let x = bounds.x + bounds.width - 5.0;
            lab.point(x, bounds.y + top + thumb / 2.0);
            let mut said = lab.mouse(PRESS);
            said.extend(lab.title_bar(gone(change)));
            let before = lab.scroller().2;
            said.extend(lab.point(x, bounds.y + top + 40.0));
            let after = lab.scroller().2;
            said.extend(lab.mouse(RELEASE));
            let strip = lab.strip;
            if change {
                assert_eq!(after, before, "strip {strip}: the drag went on");
                assert_eq!(after.y, if strip { 1700.0 } else { 0.0 }, "strip {strip}");
            } else {
                assert!(after.y > before.y + 100.0, "strip {strip}: no drag");
            }
            said
        });
    }

    /// A button held while the title bar's strip goes is not clicked when
    /// let go, as when the strip was taken out of the tree.
    #[test]
    fn a_button_held_across_a_change_of_title_bar_is_not_clicked() {
        as_the_column_did(|lab, change| {
            lab.point(250.0, 50.0);
            let mut said = lab.mouse(PRESS);
            said.extend(lab.title_bar(gone(change)));
            said.extend(lab.mouse(RELEASE));
            assert_eq!(said.contains(&4), !change, "strip {}: {said:?}", lab.strip);
            said
        });
    }

    /// A click on the title bar, the strip gone for a frame and back, then
    /// another click make no double-click, as when the strip was taken
    /// out of the tree and put back.
    ///
    /// iced tells a double-click by the clock, two presses at most 300 ms
    /// apart, so a busy machine could part them further and decide the
    /// answer either way. The clicks are counted only when both presses
    /// fell within that time; otherwise the window starts again.
    #[test]
    fn clicks_on_either_side_of_a_change_of_title_bar_are_no_double_click() {
        use std::time::{Duration, Instant};
        as_the_column_did(|lab, change| {
            for attempt in 1..=100 {
                *lab = Lab::new(lab.strip);
                lab.point(200.0, 10.0);
                // Before the first press is timed and after the second is.
                let started = Instant::now();
                let mut said = lab.mouse(PRESS);
                said.extend(lab.mouse(RELEASE));
                said.extend(lab.title_bar(gone(change)));
                said.extend(lab.title_bar(28.0));
                said.extend(lab.mouse(PRESS));
                if started.elapsed() >= Duration::from_millis(300) {
                    eprintln!("attempt {attempt} too slow: {:?}", started.elapsed());
                    continue;
                }
                assert_eq!(said.contains(&1), !change, "strip {}: {said:?}", lab.strip);
                return said;
            }
            panic!("never two presses within the double-click time");
        });
    }

    /// A field with the keyboard before the title bar's strip goes no
    /// longer has it after, as when the strip was taken out of the tree.
    #[test]
    fn a_field_loses_the_keyboard_at_a_change_of_title_bar() {
        as_the_column_did(|lab, change| {
            let field = lab.field.clone();
            lab.task(operation::focus(field));
            let mut said = lab.title_bar(gone(change));
            let key = iced::keyboard::Key::Character("3".into());
            said.extend(
                lab.events(&[iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key: key.clone(),
                    modified_key: key,
                    physical_key: iced::keyboard::key::Physical::Code(
                        iced::keyboard::key::Code::Digit3,
                    ),
                    modifiers: iced::keyboard::Modifiers::empty(),
                    location: iced::keyboard::Location::Standard,
                    text: Some("3".into()),
                    repeat: false,
                })]),
            );
            assert_eq!(said.contains(&5), !change, "strip {}: {said:?}", lab.strip);
            said
        });
    }
}

pub mod reading;
