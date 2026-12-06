use super::*;
use crate::ui::reading as bar;
use iced::Padding;
use iced::widget::{button, text as label};

const HEADER: f32 = 66.;
const FOOTER: f32 = 52.;

impl PdfWindow {
    pub(super) fn show_tips(&mut self, open: bool) -> Task<Message> {
        if open && (self.image_mode || self.rename_in_progress() || self.customizing.is_some()) {
            return Task::none();
        }
        self.tips = open;
        if open {
            self.close_overflow();
            self.menu = None;
            self.cancel_name_popover_if_not_renaming();
            self.search_dropdown(false)
        } else {
            Task::none()
        }
    }

    pub(super) fn tips_key(&mut self, key: &Key) -> Option<Task<Message>> {
        let action = match key.as_ref() {
            Key::Named(Named::Enter) => self.show_tips(false),
            Key::Named(Named::Home) => {
                operation::snap_to("cove-tips-list", operation::RelativeOffset::START)
            }
            Key::Named(Named::End) => operation::snap_to_end("cove-tips-list"),
            Key::Named(Named::ArrowUp) => scroll_by(-LINE_SCROLL),
            Key::Named(Named::ArrowDown) => scroll_by(LINE_SCROLL),
            Key::Named(Named::PageUp) => scroll_by(-self.tips_body_height.get()),
            Key::Named(Named::PageDown) => scroll_by(self.tips_body_height.get()),
            Key::Named(Named::Escape) => return None,
            _ => Task::none(),
        };
        Some(action)
    }

    pub(super) fn tips_view<'a>(&'a self, base: Element<'a, Message>) -> Element<'a, Message> {
        let scrim = mouse_area(container(space()).width(Fill).height(Fill).style(
            |t: &iced::Theme| {
                container::Style::default().background(if t.extended_palette().is_dark {
                    Color::from_rgba8(0, 0, 0, 0.45)
                } else {
                    Color::from_rgba8(40, 28, 20, 0.28)
                })
            },
        ))
        .on_press(Message::Tips(false));
        let card = iced::widget::responsive(move |size| {
            let height = (size.height - 48.).max(220.) - HEADER - FOOTER - 2.;
            self.tips_body_height.set(height);
            let card = container(iced::widget::column![
                header(),
                rule(),
                container(tips_list()).max_height(height),
                rule(),
                footer(),
            ])
            .width((size.width - 48.).clamp(300., 540.))
            .style(|t| {
                let surface = bar::menu_surface(t);
                container::Style {
                    border: iced::border::rounded(14)
                        .width(1)
                        .color(surface.border.color),
                    shadow: iced::Shadow {
                        color: Color::from_rgba8(50, 34, 26, 0.22),
                        offset: iced::Vector::new(0., 12.),
                        blur_radius: 32.,
                    },
                    ..surface
                }
            });
            container(iced::widget::opaque(ui::enter::grow(card)))
                .center(Fill)
                .into()
        });
        iced::widget::stack![
            base,
            iced::widget::opaque(iced::widget::stack![scrim, card])
        ]
        .into()
    }
}

fn scroll_by(y: f32) -> Task<Message> {
    operation::scroll_by("cove-tips-list", operation::AbsoluteOffset { x: 0., y })
}

fn coral(t: &iced::Theme) -> Color {
    bar::tone(t, 0xb8573b, 0xf0947a)
}

pub(super) fn rule<'a>() -> container::Container<'a, Message> {
    container(space())
        .width(Fill)
        .height(1)
        .style(|t| container::Style::default().background(bar::tone(t, 0xefe6dc, 0x433a33)))
}

fn header() -> Element<'static, Message> {
    let badge = container(icon::icon(Icon::Lightbulb, 18).style(|t| text::Style {
        color: Some(coral(t)),
    }))
    .center_x(30)
    .center_y(30)
    .style(|t| {
        container::Style::default()
            .background(bar::tone(t, 0xf4ddd3, 0x3d2a22))
            .border(iced::border::rounded(15))
    });
    container(
        row![
            badge,
            iced::widget::column![
                label(crate::fl!("reading-tips"))
                    .size(17)
                    .font(super::reading_bar::semibold())
                    .style(|t| text::Style {
                        color: Some(bar::title(t))
                    }),
                label(crate::fl!("tips-subtitle"))
                    .size(12)
                    .style(|t| text::Style {
                        color: Some(bar::paper_hint(t))
                    }),
            ],
        ]
        .spacing(12)
        .align_y(Center),
    )
    .padding(Padding {
        top: 20.,
        right: 22.,
        bottom: 14.,
        left: 22.,
    })
    .height(HEADER)
    .align_y(Center)
    .into()
}

fn footer() -> Element<'static, Message> {
    use button::Status::*;
    container(
        button(
            container(
                label(crate::fl!("tips-done"))
                    .size(13)
                    .font(super::reading_bar::semibold()),
            )
            .center_y(28.),
        )
        .height(28)
        .padding([0, 18])
        .style(|t, status| button::Style {
            background: Some(
                match status {
                    Hovered => bar::tone(t, 0xa64d33, 0xea8a6d),
                    Pressed => bar::tone(t, 0x933f28, 0xc96a4e),
                    _ => bar::tone(t, 0xb8573b, 0xe07a5c),
                }
                .into(),
            ),
            text_color: bar::tone(t, 0xfffdfa, 0x2a1f1a),
            border: iced::border::rounded(8),
            ..Default::default()
        })
        .on_press(Message::Tips(false)),
    )
    .padding([12, 16])
    .align_right(Fill)
    .height(FOOTER)
    .into()
}

fn tips_list() -> Element<'static, Message> {
    macro_rules! tip {
        ($title:literal, $body:literal, $icon:ident $(, $action:expr)*) => {
            {
                let keys: &[Option<String>] = &[$( $action ),*];
                tip(Icon::$icon, crate::fl!($title), crate::fl!($body),
                    keys.iter().flatten().cloned())
            }
        };
    }
    let key = crate::shortcuts::label;
    let items = iced::widget::column![
        section(
            crate::fl!("tips-section-reading"),
            [
                tip!("tips-look-up", "tips-look-up-body", AutoStories),
                tip!("tips-peek", "tips-peek-body", Link),
                tip!(
                    "tips-back",
                    "tips-back-body",
                    History,
                    key(Action::Back),
                    key(Action::Forward)
                ),
                tip!("tips-zoom", "tips-zoom-body", ZoomIn),
            ]
        ),
        section(
            crate::fl!("tips-section-moving"),
            [
                tip!(
                    "tips-go-to-page",
                    "tips-go-to-page-body",
                    Toc,
                    key(Action::GoToPage)
                ),
                tip!(
                    "tips-bookmark",
                    "tips-bookmark-body",
                    Bookmark,
                    key(Action::ToggleBookmark)
                ),
                tip!(
                    "tips-sidebar",
                    "tips-sidebar-body",
                    LeftPanelOpen,
                    key(Action::Thumbnails)
                ),
            ]
        ),
        section(
            crate::fl!("tips-section-pages"),
            [
                tip!(
                    "tips-delete-pages",
                    "tips-delete-pages-body",
                    Delete,
                    Some("⌘⌫".into())
                ),
                tip!("tips-drag-pages", "tips-drag-pages-body", FileExport),
                tip!("tips-rename", "tips-rename-body", EditDocument),
                tip!("tips-toolbar", "tips-toolbar-body", Tune),
                tip!("tips-replaced-file", "tips-replaced-file-body", Lock),
            ]
        ),
    ]
    .spacing(16)
    .width(Fill);
    let scroll = scrollable(container(items).padding([14, 22]))
        .id(Id::new("cove-tips-list"))
        .height(Length::Shrink)
        .style(|t, status| {
            let mut style = style::scrollbar(t, status);
            reading_scroll::transparent(&mut style);
            style
        });
    reading_scroll::decorate(scroll, reading_scroll::Kind::Page)
}

fn section(
    name: String,
    tips: impl IntoIterator<Item = Element<'static, Message>>,
) -> Element<'static, Message> {
    let mut group = iced::widget::Column::new();
    for (index, tip) in tips.into_iter().enumerate() {
        if index != 0 {
            group = group.push(container(rule()).padding(Padding::default().left(44)));
        }
        group = group.push(tip);
    }
    let well = container(group).padding([2, 0]).style(|t| {
        container::Style::default()
            .background(bar::tone(t, 0xf8f2eb, 0x37302b))
            .border(iced::border::rounded(12))
    });
    iced::widget::column![
        label(name)
            .size(11)
            .font(super::reading_bar::semibold())
            .style(|t| text::Style {
                color: Some(bar::paper_hint(t))
            }),
        well,
    ]
    .spacing(6)
    .into()
}

fn tip(
    glyph: Icon,
    title: String,
    body: String,
    keys: impl IntoIterator<Item = String>,
) -> Element<'static, Message> {
    let face = super::reading_bar::semibold();
    let mut heading = row![
        label(title).size(13).font(face).style(|t| text::Style {
            color: Some(bar::title(t))
        }),
        space::horizontal()
    ]
    .spacing(4)
    .align_y(Center);
    for key in keys {
        heading = heading.push(
            container(label(key).size(11).font(face).style(|t| text::Style {
                color: Some(bar::title(t)),
            }))
            .padding([1, 6])
            .style(|t| {
                container::Style::default()
                    .background(bar::tone(t, 0xefe7dd, 0x3f3833))
                    .border(iced::border::rounded(5))
            }),
        );
    }
    container(
        row![
            container(icon::icon(glyph, 16).style(|t| text::Style {
                color: Some(coral(t))
            }))
            .center_x(20),
            iced::widget::column![
                heading,
                label(body).size(12).style(|t| text::Style {
                    color: Some(bar::ink(t))
                })
            ]
            .spacing(2)
            .width(Fill),
        ]
        .spacing(10),
    )
    .padding([10, 14])
    .width(Fill)
    .into()
}
