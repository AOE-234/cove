//! The editor, conflict banners and save sheets.
use super::*;
use iced::widget::column;
use iced::widget::text_editor::{Binding, KeyPress};

impl MarkdownWindow {
    pub(crate) fn external_change_banner(&self) -> Element<'_, Message> {
        let banner_text = crate::fl!("file-changed-banner", file = self.filename());
        let show_theirs =
            button(container(text(crate::fl!("file-show-theirs")).size(12)).center_y(24))
                .height(24)
                .padding([0, 10])
                .on_press(Message::ShowTheirVersion(false))
                .style(|t, status| bar::choice_style(t, status, false));
        let keep = button(container(text(crate::fl!("file-keep-editing")).size(12)).center_y(24))
            .height(24)
            .padding([0, 10])
            .on_press(Message::KeepEditing)
            .style(|t, status| bar::choice_style(t, status, false));
        container(
            row![
                text(banner_text).size(12.5).style(|t| text::Style {
                    color: Some(ui::Scheme::of(t).on_surface),
                }),
                space().width(Fill),
                show_theirs,
                keep,
            ]
            .spacing(8)
            .align_y(Center),
        )
        .width(Fill)
        .height(38)
        .padding([0, 14])
        .align_y(Center)
        .style(|t| {
            let s = ui::Scheme::of(t);
            container::Style::default()
                .background(s.secondary_container)
                .border(iced::Border {
                    color: s.outline_variant,
                    width: 1.0,
                    radius: 0.0.into(),
                })
        })
        .into()
    }

    pub(crate) fn edit_body<'a>(&'a self, theme: &Theme, width: f32) -> Element<'a, Message> {
        use crate::edit::{EditPane, MarkdownHighlighter, format_token};
        self.edit.pane_width.set(width);
        let (pane, _) = self.edit_pane(width);
        if pane == EditPane::Preview {
            return self.document(theme, width);
        }
        let editor_font_size = crate::landing::editor_size(self.font_size);
        let hl_settings = ui::Scheme::of(theme);
        let buffer = self.edit.content.as_ref().expect("active Markdown editor");
        let editor = iced::widget::text_editor(&buffer.editor)
            .id(self.edit.editor_id.clone())
            .font(iced::Font::MONOSPACE)
            .size(editor_font_size)
            .line_height(iced::widget::text::LineHeight::Relative(
                crate::landing::EDITOR_LINE,
            ))
            .height(Fill)
            .padding(iced::Padding {
                top: crate::landing::LEAD,
                right: 32.0,
                bottom: self.folder.clearance().max(32.),
                left: 32.0,
            })
            .on_action(Message::EditAction)
            .key_binding(typed)
            .highlight_with::<MarkdownHighlighter>(hl_settings, format_token)
            .style(|t, _| {
                let s = ui::Scheme::of(t);
                iced::widget::text_editor::Style {
                    background: s.surface_container_low.into(),
                    border: iced::Border::default(),
                    placeholder: s.hint,
                    value: s.on_surface,
                    selection: s.selection,
                }
            });
        let source_col = if self.full_width || pane == EditPane::Split {
            container(editor).width(Fill).height(Fill).style(|t| {
                container::Style::default().background(ui::Scheme::of(t).surface_container_low)
            })
        } else {
            let max_w = (crate::MAX_WIDTH * self.zoom() + 64.0).min(width);
            container(container(editor).max_width(max_w).width(Fill).height(Fill))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .style(|t| {
                    container::Style::default().background(ui::Scheme::of(t).surface_container_low)
                })
        };
        if pane == EditPane::Split {
            let split: Element<'_, Message> = match self.split_orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    let half = ((width - 1.0) * 0.5).max(240.0);
                    let divider = container(space()).width(1).height(Fill).style(|t| {
                        container::Style::default().background(ui::Scheme::of(t).outline_variant)
                    });
                    row![
                        container(source_col)
                            .width(iced::Length::FillPortion(1))
                            .height(Fill),
                        divider,
                        container(self.document(theme, half))
                            .width(iced::Length::FillPortion(1))
                            .height(Fill),
                    ]
                    .height(Fill)
                    .into()
                }
                prev_store::settings::SplitOrientation::Horizontal => {
                    let divider = container(space()).width(Fill).height(1).style(|t| {
                        container::Style::default().background(ui::Scheme::of(t).outline_variant)
                    });
                    column![
                        container(source_col)
                            .width(Fill)
                            .height(iced::Length::FillPortion(1)),
                        divider,
                        container(self.document(theme, width))
                            .width(Fill)
                            .height(iced::Length::FillPortion(1)),
                    ]
                    .width(Fill)
                    .height(Fill)
                    .into()
                }
            };
            ui::bound::Bound::new((), split)
                .observe(move |event, _, _| {
                    (matches!(
                        event,
                        iced::Event::Window(iced::window::Event::RedrawRequested(_))
                    ) && !self.edit.preview_pending
                        && !Arc::ptr_eq(&self.source, self.edit.text()))
                    .then_some((Message::PreviewDue, false))
                })
                .into()
        } else {
            source_col.into()
        }
    }

    /// The question about edits in front of the page, if there is one.
    pub(crate) fn edit_sheet(&self) -> Option<Element<'_, Message>> {
        let scope = self.edit_sheet_id()?;
        let sheet_card = |title: String, detail: String, actions: Element<'static, Message>| {
            let card = container(
                column![
                    text(title)
                        .size(16)
                        .font(iced::Font {
                            weight: iced::font::Weight::Semibold,
                            ..ui::font::TEXT
                        })
                        .style(|t| text::Style {
                            color: Some(ui::Scheme::of(t).on_surface),
                        }),
                    text(detail).size(13).style(|t| text::Style {
                        color: Some(ui::Scheme::of(t).on_surface_variant),
                    }),
                    space().height(8),
                    actions,
                ]
                .spacing(8),
            )
            .width(420)
            .padding(20)
            .style(|t| {
                let s = ui::Scheme::of(t);
                container::Style::default()
                    .background(s.menu)
                    .border(iced::border::rounded(14).width(1).color(s.outline_variant))
                    .shadow(iced::Shadow {
                        color: iced::Color::from_rgba8(0, 0, 0, if s.dark { 0.45 } else { 0.22 }),
                        offset: iced::Vector::new(0.0, 12.0),
                        blur_radius: 32.0,
                    })
            });
            let backdrop = container(iced::widget::opaque(card))
                .id(scope.clone())
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill)
                .style(|t| {
                    let dark = ui::Scheme::of(t).dark;
                    container::Style::default().background(iced::Color::from_rgba8(
                        0,
                        0,
                        0,
                        if dark { 0.45 } else { 0.25 },
                    ))
                });
            iced::widget::opaque(backdrop)
        };

        let filled_btn = |label: String, msg: Message| {
            let face = button(
                container(text(label).size(13).font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }))
                .center_y(30),
            )
            .height(30)
            .padding([0, 14])
            .on_press(msg.clone())
            .style(ui::reading::cta_style);
            ui::key_button::button(face, msg)
        };

        let plain_btn = |label: String, msg: Message| {
            let face = button(container(text(label).size(13)).center_y(30))
                .height(30)
                .padding([0, 12])
                .on_press(msg.clone())
                .style(ui::reading::outlined_style);
            ui::key_button::button(face, msg)
        };

        if self.edit.show_theirs != crate::edit::ShowTheirs::No {
            let sheet = sheet_card(
                format!("Discard your changes to “{}”?", self.filename()),
                "Loading the version from disk will discard the edits you haven’t saved yet."
                    .to_owned(),
                row![
                    space().width(Fill),
                    plain_btn(crate::fl!("common-cancel"), Message::DismissConflict),
                    filled_btn(
                        crate::fl!("file-show-theirs"),
                        Message::ShowTheirVersion(true),
                    ),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return Some(sheet);
        }
        if self.edit.conflict_sheet {
            let (title, detail) = if self.edit.external_change {
                (crate::fl!("file-changed-elsewhere", file = self.filename()),
                 "Cove kept that file untouched so nothing is lost. You can save your version as a copy or view their version.".to_owned())
            } else {
                (
                    format!("Cove couldn’t save “{}”.", self.filename()),
                    "Your edits are still here. Save a copy in another folder to keep them."
                        .to_owned(),
                )
            };
            let actions = row![
                plain_btn(crate::fl!("common-cancel"), Message::DismissConflict),
                space().width(Fill)
            ]
            .extend(self.edit.external_change.then(|| {
                plain_btn(
                    crate::fl!("file-show-theirs"),
                    Message::ShowTheirVersion(false),
                )
            }))
            .push(filled_btn(
                crate::fl!("file-save-copy"),
                Message::SaveAsCopy,
            ))
            .spacing(8)
            .align_y(Center);
            return Some(sheet_card(title, detail, actions.into()));
        }
        if self.edit.pending_leave.is_some() {
            let sheet = sheet_card(
                format!(
                    "Do you want to save the changes you made to “{}”?",
                    self.filename()
                ),
                "Your changes will be lost if you don’t save them.".to_owned(),
                row![
                    plain_btn(
                        "Don’t Save".to_owned(),
                        Message::LeaveDecision(crate::LeaveChoice::DontSave),
                    ),
                    space().width(Fill),
                    plain_btn(
                        crate::fl!("common-cancel"),
                        Message::LeaveDecision(crate::LeaveChoice::Cancel),
                    ),
                    filled_btn(
                        crate::fl!("menu-save"),
                        Message::LeaveDecision(crate::LeaveChoice::Save),
                    ),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return Some(sheet);
        }
        self.edit.revert.as_ref().map(|r| self.revert_sheet(r))
    }

    pub(crate) fn with_tips<'a>(&self, base: Element<'a, Message>) -> Element<'a, Message> {
        let tips = bar::modal::Tips {
            sheet: tips_sheet(),
            more: self.tips_more,
            toggle_more: Message::MoreTips(!self.tips_more),
            body_height: None,
        };
        bar::modal::tips(base, tips, Message::Tips(false))
    }
}

/// What a key does in the source. One that runs a command types nothing, and
/// goes on to run it.
pub(crate) fn typed(press: KeyPress) -> Option<Binding<Message>> {
    use crate::shortcuts::lookup_editing;
    let command = press.modifiers.alt() && lookup_editing(&press.key, press.modifiers).is_some();
    Binding::from_key_press(press)
        .filter(|binding| !command || !matches!(binding, Binding::Insert(_) | Binding::Sequence(_)))
}

/// Everyday tips, then More Tips.
pub fn tips_sheet() -> bar::modal::TipSheet {
    use crate::shortcuts::Action;
    use bar::Glyph;
    use bar::modal::{Tip, TipIcon, TipSheet};
    macro_rules! tip {
        ($icon:expr, $title:literal, $line:literal) => {
            Tip::new($icon, crate::fl!($title), crate::fl!($line))
        };
    }
    let (glyph, icon) = (TipIcon::Glyph, TipIcon::Icon);
    TipSheet {
        everyday: vec![
            tip!(
                icon(Icon::TextFields),
                "tips-text-size",
                "tips-text-size-line"
            )
            .keys(&[Action::ZoomIn, Action::ZoomOut]),
            tip!(glyph(Glyph::Search), "tips-find", "tips-find-line").keys(&[Action::Find]),
            tip!(glyph(Glyph::Sidebar), "tips-outline", "tips-outline-line"),
            tip!(
                glyph(Glyph::Edit),
                "tips-edit-markdown",
                "tips-edit-markdown-line"
            )
            .keys(&[Action::EditMarkdown]),
        ],
        groups: vec![
            (
                crate::fl!("tips-group-reading"),
                vec![
                    tip!(icon(Icon::AutoStories), "tips-width", "tips-width-line"),
                    tip!(icon(Icon::Draft), "tips-paper", "tips-paper-line"),
                    tip!(icon(Icon::LockOpen), "tips-locks", "tips-locks-line"),
                    tip!(icon(Icon::AutoStories), "tips-look-up", "tips-look-up-line"),
                    tip!(glyph(Glyph::Assistant), "tips-ask", "tips-ask-line"),
                    tip!(glyph(Glyph::Laser), "tips-laser", "tips-laser-line")
                        .keys(&[Action::LaserPointer]),
                ],
            ),
            (
                crate::fl!("tips-group-moving"),
                vec![
                    tip!(glyph(Glyph::Back), "tips-back", "tips-back-line")
                        .keys(&[Action::Back, Action::Forward]),
                    Tip::step_files(),
                    tip!(glyph(Glyph::Split), "tips-split", "tips-split-line")
                        .keys(&[Action::ToggleSplitView]),
                ],
            ),
            (
                crate::fl!("tips-group-files"),
                vec![
                    tip!(
                        icon(Icon::ContentCopy),
                        "tips-copy-markdown",
                        "tips-copy-markdown-line"
                    ),
                    tip!(
                        icon(Icon::FileExport),
                        "tips-export-image",
                        "tips-export-image-line"
                    ),
                ],
            ),
        ],
    }
}
