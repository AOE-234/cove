use super::*;
use crate::ui::reading as bar;
pub(super) use bar::rule;
use iced::Padding;
use iced::widget::text as label;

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
        bar::modal::tips(base, bar::modal::Tips::Sections {
            bar_height: crate::title_bar_macos::PDF_BAR_HEIGHT,
            body_height: &self.tips_body_height,
            list: tips_list,
        }, Message::Tips(false))
    }
}

fn scroll_by(y: f32) -> Task<Message> {
    operation::scroll_by("cove-tips-list", operation::AbsoluteOffset { x: 0., y })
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
            tip!("tips-back", "tips-back-body", History, key(Action::Back), key(Action::Forward)),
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
            tip!("tips-go-to-page", "tips-go-to-page-body", Toc, key(Action::GoToPage)),
            tip!("tips-bookmark", "tips-bookmark-body", Bookmark, key(Action::ToggleBookmark)),
            tip!("tips-sidebar", "tips-sidebar-body", LeftPanelOpen, key(Action::Thumbnails)),
        ],
    );
    let pages = section(
        crate::fl!("tips-section-pages"),
        [
            tip!("tips-delete-pages", "tips-delete-pages-body", Delete, Some("⌘⌫".into())),
            tip!("tips-drag-pages", "tips-drag-pages-body", FileExport),
            tip!("tips-rename", "tips-rename-body", EditDocument),
            tip!("tips-toolbar", "tips-toolbar-body", Tune),
            tip!("tips-shortcuts", "tips-shortcuts-body", Edit),
            tip!("tips-replaced-file", "tips-replaced-file-body", Lock),
        ],
    );
    iced::widget::column![reading, moving, pages]
        .spacing(16)
        .width(Fill)
        .into()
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
                color: Some(bar::accent(t))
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
