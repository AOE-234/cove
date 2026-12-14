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
            Task::batch([
                self.search_dropdown(false),
                operation::snap_to("cove-tips-list", operation::RelativeOffset::START),
            ])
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
                    Color::BLACK.scale_alpha(0.48)
                } else {
                    Color::BLACK.scale_alpha(0.28)
                })
            },
        ))
        .on_press(Message::Tips(false));
        let card = iced::widget::responsive(move |size| {
            let card_width = (size.width - 48.).clamp(300., 560.);
            // Keep the Tips sheet cleanly below the 54 pt top bar on normal windows
            // so the document title and page subtitle stay unobstructed.
            let top_pad = if size.height >= 480. {
                crate::title_bar_macos::PDF_BAR_HEIGHT + 8.
            } else {
                24.
            };
            let bottom_pad = 24.;
            let card_max_h = (size.height - top_pad - bottom_pad).clamp(260., 590.);
            let height = (card_max_h - HEADER - FOOTER - 2.).max(140.);
            self.tips_body_height.set(height);
            let card = container(iced::widget::column![
                header(),
                rule(),
                container(tips_list()).max_height(height),
                rule(),
                footer(),
            ])
            .width(card_width)
            .style(|t| {
                let surface = bar::menu_surface(t);
                container::Style {
                    border: iced::border::rounded(14)
                        .width(1)
                        .color(surface.border.color),
                    shadow: iced::Shadow {
                        color: Color::BLACK.scale_alpha(if t.extended_palette().is_dark {
                            0.48
                        } else {
                            0.20
                        }),
                        offset: iced::Vector::new(0., 12.),
                        blur_radius: 32.,
                    },
                    ..surface
                }
            });
            container(iced::widget::opaque(ui::enter::grow(card)))
                .padding(iced::Padding {
                    top: top_pad,
                    right: 24.,
                    bottom: bottom_pad,
                    left: 24.,
                })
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
    bar::accent(t)
}

pub(super) fn rule<'a>() -> container::Container<'a, Message> {
    container(space())
        .width(Fill)
        .height(1)
        .style(|t| container::Style::default().background(bar::hairline(t)))
}

fn header() -> Element<'static, Message> {
    let badge = container(icon::icon(Icon::Lightbulb, 18).style(|t| text::Style {
        color: Some(coral(t)),
    }))
    .center_x(30)
    .center_y(30)
    .style(|t| {
        container::Style::default()
            .background(bar::document::selected(t))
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
            background: Some(bar::cta_fill(t, status).into()),
            text_color: bar::cta_ink(t),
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
    let reading = section(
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
            tip!("tips-reading-locks", "tips-reading-locks-body", Lock),
            tip!("tips-figure", "tips-figure-edit-body", FitPage),
            tip!("tips-ask", "tips-ask-selection-body", SmartToy),
            tip(Icon::Edit, crate::fl!("tips-tool-letters"),
                crate::shortcuts::CATALOG.iter()
                    .filter(|(_, group, _)| *group == crate::shortcuts::TOOLS)
                    .filter_map(|(a, _, name)| key(*a).map(|k| format!("{k} {name}")))
                    .collect::<Vec<_>>().join(" · "), std::iter::empty()),
        ],
    );
    let moving = section(
        crate::fl!("tips-section-moving"),
        [
            tip!("tips-context", "tips-context-sections-body", Search, key(Action::ShowAllResults)),
            tip!("tips-split", "tips-split-controls-body", TwoPager, key(Action::ToggleSplitView)),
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
        ],
    );
    let pages = section(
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
            tip!("tips-shortcuts", "tips-shortcuts-body", Edit),
            tip!("tips-replaced-file", "tips-replaced-file-body", Lock),
        ],
    );
    let items: Element<'static, Message> = iced::widget::column![reading, moving, pages]
        .spacing(16)
        .width(Fill)
        .into();
    let scroll = scrollable(container(items).padding([16, 24]))
        .id(Id::new("cove-tips-list"))
        .direction(iced::widget::scrollable::Direction::Vertical(
            reading_scroll::Kind::Page.native(),
        ))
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
            group = group.push(container(rule()).padding(Padding::default().left(46)));
        }
        group = group.push(tip);
    }
    let well = container(group).padding([2, 0]).style(|t| {
        container::Style::default()
            .background(crate::ui::Scheme::of(t).chrome)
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
                    .background(bar::field(t))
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
        .spacing(12),
    )
    .padding([10, 14])
    .width(Fill)
    .into()
}
