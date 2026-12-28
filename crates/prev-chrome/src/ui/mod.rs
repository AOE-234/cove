//! prev's interface: scramble-ui's controls and Mac settings, and prev's own
//! bars, menus, sidebars and dialogs.

pub use scramble_ui::*;

#[allow(clippy::disallowed_methods, reason = "Cove's standard switch")]
pub fn toggle<'a, M: 'a>(on: bool) -> iced::widget::Toggler<'a, M> {
    iced::widget::toggler(on).style(style::switch)
}

/// A layout built late, once its room is known: names on hover that are off
/// where it is asked for, as under an open menu, are off in it too.
pub fn responsive<'a, M: 'a>(
    build: impl Fn(iced::Size) -> iced::Element<'a, M> + 'a,
) -> iced::widget::Responsive<'a, M, iced::Theme, iced::Renderer> {
    let suppressed = component::tooltips_suppressed();
    iced::widget::responsive(move |size| {
        component::with_tooltips_suppressed(suppressed, || build(size))
    })
}

/// Builds what an open menu holds: the names below it are off, its own stay.
pub fn in_front<R>(build: impl FnOnce() -> R) -> R {
    component::with_tooltips_suppressed(false, build)
}

pub(crate) fn mix(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

/// The place `t` of the way between two.
pub(crate) fn mix_bounds(from: iced::Rectangle, to: iced::Rectangle, t: f32) -> iced::Rectangle {
    iced::Rectangle {
        x: mix(from.x, to.x, t),
        y: mix(from.y, to.y, t),
        width: mix(from.width, to.width, t),
        height: mix(from.height, to.height, t),
    }
}

/// scramble-ui's popovers, each owning the pointer over its surface, as Cove's
/// reading-bar popovers do, so the page beneath (an eraser or the laser) can
/// never hide the pointer over an open menu.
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

/// scramble-ui's components, and Cove's own.
pub mod component {
    pub use scramble_ui::component::*;

    use iced::Element;
    use iced::widget::{container, text};
    use scramble_ui::{Icon, Type, button, font};

    /// The height a save-failure dialog needs to stack its three buttons
    /// cleanly below the 54 pt top bar with generous margins.
    const STACKED_ROOM: f32 = 460.0;

    /// How long a question stands before the answer that leaves something out
    /// counts, so a key or click meant for the page never gives it.
    pub const STANDS: std::time::Duration = std::time::Duration::from_millis(700);

    /// Over `base`, whether to `go_on` without what has not arrived. Filled
    /// is the answer that loses nothing, as when closing a marked photo.
    pub fn late_question<'a, Message: Clone + 'a>(
        base: impl Into<Element<'a, Message>>,
        go_on: String,
        answer: impl Fn(bool) -> Message,
    ) -> Element<'a, Message> {
        dialog(
            base,
            None,
            crate::fl!("arrival-late-title"),
            crate::fl!("arrival-late-detail"),
            vec![
                button::button(button::Kind::Text, go_on)
                    .on_press(answer(true))
                    .into(),
                button::button(button::Kind::Filled, crate::fl!("common-cancel"))
                    .on_press(answer(false))
                    .into(),
            ],
        )
    }

    /// Over `base`, the question for closing a window whose last save
    /// failed, `supporting` saying what failed: Export a Copy…,
    /// Close Without Saving and Cancel, each on one line. Side by side they
    /// did not fit the dialog's width, and Export a Copy… broke onto a
    /// second line. With room they stack like a Mac alert (centered icon,
    /// title, body and equal full-width pill buttons); in a shorter or
    /// narrower window, Export a Copy… spans the card over Cancel and Close
    /// Without Saving side by side, seated cleanly below Cove's 54 pt top
    /// bar with real breathing room on all four sides. Without `export`,
    /// where a copy would not hold the edits, the other two stay as they are.
    pub fn unsaved_dialog<'a, Message: Clone + 'a>(
        base: impl Into<Element<'a, Message>>,
        supporting: String,
        cancel: Message,
        discard: Message,
        export: impl Into<Option<Message>>,
    ) -> Element<'a, Message> {
        use button::{Kind, Size as ButtonSize};
        use iced::widget::{column, row};
        use iced::{Fill, Padding};
        let export = export.into();
        let overlay = iced::widget::responsive(move |size| {
            let tall = size.height >= STACKED_ROOM && size.width >= 480.0;
            let top_inset: f32 = if tall { 54.0 + 16.0 } else { 54.0 + 10.0 };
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
            let dialog_btn = |kind, label, msg| {
                button::button(kind, label)
                    .size(btn_size)
                    .on_press(msg)
                    .width(Fill)
            };
            let export_btn = export
                .clone()
                .map(|export| dialog_btn(Kind::Filled, crate::fl!("pdf-unsaved-export"), export));
            let discard_btn = dialog_btn(
                Kind::Tonal,
                crate::fl!("pdf-unsaved-discard"),
                discard.clone(),
            );
            let cancel_btn =
                dialog_btn(Kind::Outlined, crate::fl!("common-cancel"), cancel.clone());
            let actions: Element<'a, Message> = if tall {
                column(export_btn.map(Element::from))
                    .push(discard_btn)
                    .push(cancel_btn)
                    .spacing(8)
                    .width(Fill)
                    .into()
            } else {
                column(export_btn.map(Element::from))
                    .push(row![cancel_btn, discard_btn].spacing(8))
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
                .push(
                    container(font::styled(crate::fl!("pdf-unsaved-title"), title_type).center())
                        .center_x(Fill),
                )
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
                container(card)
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

    /// A tab in [`tabs`].
    pub struct Tab<'a, Message> {
        pub label: &'a str,
        /// Shows the icon instead of the label, which becomes a tooltip.
        pub icon: Option<Icon>,
        pub selected: bool,
        pub on_press: Message,
    }

    /// Primary tabs with an indicator under the selected one. Icon tabs
    /// name themselves in a tooltip.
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
                    10.. => 13,
                    9 => 10,
                    _ => 9,
                })
            } else {
                Fill
            };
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
}

pub mod aside;
pub mod bound;
pub mod color_picker;
pub mod drag_region;
pub mod edge_spots;
pub mod export;
pub mod follow;
pub mod key_button;
pub mod reach;
pub mod renew;
pub mod selection_pill;
pub mod shortcuts;
pub mod spinner;
pub mod tab_keep;
pub mod tabs;
pub mod text_field;

use iced::Element;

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
#[cfg(any(test, feature = "test-support"))]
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

    struct FindScrollable(Id, Option<(Rectangle, Rectangle, Vector)>);

    impl Operation for FindScrollable {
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

    fn test_renderer() -> iced::Renderer {
        iced::futures::executor::block_on(iced::Renderer::new(
            super::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap()
    }

    fn widget_operation(task: iced::Task<()>) -> Box<dyn Operation> {
        use iced::futures::StreamExt;
        let Some(iced_runtime::Action::Widget(operation)) = iced_runtime::task::into_stream(task)
            .and_then(|mut stream| iced::futures::executor::block_on(stream.next()))
        else {
            panic!("a widget operation")
        };
        operation
    }

    /// Any window's scrolled content, an image or a Markdown file as well
    /// as a PDF, keeps its offset when the title bar strip goes in full
    /// screen and comes back.
    #[test]
    fn the_title_strip_keeps_what_is_under_it_scrolled() {
        let mut renderer = test_renderer();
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
        let mut scroll = widget_operation(operation::scroll_to::<()>(
            id.clone(),
            scrollable::AbsoluteOffset {
                x: Some(300.0),
                y: Some(1700.0),
            },
        ));
        ui.operate(&renderer, scroll.as_mut());
        let mut cache = ui.into_cache();
        for (height, size) in [
            (0.0, Size::new(1512.0, 982.0)),
            (28.0, size),
            (0.0, size),
            (28.0, size),
        ] {
            let mut ui = UserInterface::build(view(height), size, cache, &mut renderer);
            let mut found = FindScrollable(id.clone(), None);
            ui.operate(&renderer, &mut found);
            assert_eq!(
                found.1.map(|(_, _, offset)| offset),
                Some(Vector::new(300.0, 1700.0)),
                "strip {height} at {size:?}"
            );
            cache = ui.into_cache();
        }
    }
}

pub mod reading;
