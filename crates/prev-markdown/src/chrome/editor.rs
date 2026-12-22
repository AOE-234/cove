//! Editing controls, conflict banners and save sheets.
use super::*;
use iced::widget::column;

impl MarkdownWindow {
    pub(crate) fn edit_strip(&self, width: f32) -> Element<'_, Message> {
        use crate::edit::EditPane;
        let dirty = self.edit.is_dirty();
        let status_label = if self.edit.saving {
            crate::fl!("markdown-saving")
        } else if dirty {
            crate::fl!("markdown-edited")
        } else {
            crate::fl!("markdown-saved")
        };
        let left = row![
            text(crate::fl!("markdown-editing"))
                .size(12)
                .font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                })
                .style(|t| text::Style {
                    color: Some(bar::ink(t)),
                }),
            text(status_label).size(12).style(|t| text::Style {
                color: Some(bar::paper_hint(t)),
            }),
        ]
        .spacing(8)
        .align_y(Center);

        let allow_split = width >= 900.0
            || self.split_orientation == prev_store::settings::SplitOrientation::Horizontal;
        let effective_pane = if !allow_split && self.edit.pane == EditPane::Split {
            EditPane::Source
        } else {
            self.edit.pane
        };
        let mut segs = row![].spacing(2).align_y(Center);
        let seg = |label: String, pane: EditPane| {
            let active = effective_pane == pane;
            button(container(text(label).size(11.5)).center_x(64).center_y(24))
                .width(64)
                .height(24)
                .padding(0)
                .on_press(Message::SetEditPane(pane))
                .style(move |t, status| bar::segment_style(t, status, active))
        };
        segs = segs.push(seg(crate::fl!("markdown-source"), EditPane::Source));
        if allow_split {
            segs = segs.push(seg(crate::fl!("markdown-split"), EditPane::Split));
        }
        segs = segs.push(seg(crate::fl!("markdown-preview"), EditPane::Preview));
        let panes: &[EditPane] = if allow_split {
            &[EditPane::Source, EditPane::Split, EditPane::Preview]
        } else {
            &[EditPane::Source, EditPane::Preview]
        };
        let chosen = panes.iter().position(|&pane| pane == effective_pane);
        let switcher_box = container(bar::pill::track(segs, panes.len(), chosen))
            .padding(2)
            .style(|t| {
                let s = ui::Scheme::of(t);
                container::Style::default()
                    .background(s.tab_well)
                    .border(iced::border::rounded(8))
            });
        let switcher: Element<'_, Message> = if effective_pane == EditPane::Split {
            let next = self.split_orientation.toggled();
            let (sym, tip) = match self.split_orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    ("rectangle.split.1x2", "Switch to Top & Bottom Split")
                }
                prev_store::settings::SplitOrientation::Horizontal => {
                    ("rectangle.split.2x1", "Switch to Side by Side Split")
                }
            };
            let flip = bar::hover(
                button(
                    container(bar::sf_symbol(
                        sym,
                        Icon::TwoPager,
                        12.0,
                        14,
                        false,
                        bar::SymbolTint::Ink,
                    ))
                    .center(24),
                )
                .width(26)
                .height(26)
                .padding(0)
                .on_press(Message::SetSplitOrientation(next))
                .style(|t, status| bar::menu_row_style(t, status, false)),
                tip.to_owned(),
            );
            row![switcher_box, flip].spacing(6).align_y(Center).into()
        } else {
            switcher_box.into()
        };

        let done_btn = button(container(text(crate::fl!("reading-done")).size(12)).center_y(24))
            .height(24)
            .padding([0, 10])
            .on_press(Message::ToggleEdit)
            .style(|t, status| bar::menu_row_style(t, status, false));

        let can_save = dirty && !self.edit.saving;
        let save_btn = bar::hover(
            button(
                container(text(crate::fl!("menu-save")).size(12).font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }))
                .center_y(24),
            )
            .height(24)
            .padding([0, 12])
            .on_press_maybe(can_save.then_some(Message::SaveEdit))
            .style(move |t, status| {
                let s = ui::Scheme::of(t);
                let (bg, fg) = if !can_save {
                    (s.tool_sel, s.disabled)
                } else {
                    match status {
                        button::Status::Hovered => (s.filled_hover, s.on_filled),
                        button::Status::Pressed => (s.filled_pressed, s.on_filled),
                        _ => (s.filled, s.on_filled),
                    }
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    border: iced::border::rounded(7),
                    ..button::Style::default()
                }
            }),
            format!(
                "{}  {}",
                crate::fl!("menu-save"),
                crate::shortcuts::label(Action::Save).unwrap_or_else(|| "⌘S".to_owned())
            ),
        );

        let right = row![done_btn, save_btn].spacing(6).align_y(Center);
        let strip = container(
            row![
                left,
                space().width(Fill),
                switcher,
                space().width(Fill),
                right
            ]
            .align_y(Center),
        )
        .width(Fill)
        .height(36)
        .padding([0, 14])
        .align_y(Center)
        .style(|t| {
            let s = ui::Scheme::of(t);
            container::Style::default()
                .background(s.chrome)
                .border(iced::Border {
                    color: s.outline_variant,
                    width: 0.0,
                    radius: 0.0.into(),
                })
        });
        column![
            strip,
            container(space()).width(Fill).height(1).style(
                |t| container::Style::default().background(ui::Scheme::of(t).outline_variant)
            )
        ]
        .into()
    }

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
        use crate::edit::{EditPane, HighlightSettings, MarkdownHighlighter, format_token};
        let pane = if width < 900.0
            && self.edit.pane == EditPane::Split
            && self.split_orientation == prev_store::settings::SplitOrientation::Vertical
        {
            EditPane::Source
        } else {
            self.edit.pane
        };
        if pane == EditPane::Preview {
            return self.document(theme, width);
        }
        let editor_font_size = (f32::from(self.font_size) * 0.875).clamp(11.0, 28.0);
        let hl_settings = HighlightSettings::from_theme(theme);
        let content = self.edit.content.as_ref().expect("active Markdown editor");
        let editor = iced::widget::text_editor(content)
            .id(self.edit.editor_id.clone())
            .font(iced::Font::MONOSPACE)
            .size(editor_font_size)
            .line_height(iced::widget::text::LineHeight::Relative(1.55))
            .height(Fill)
            .padding(iced::Padding {
                top: 24.0,
                right: 32.0,
                bottom: self.folder.clearance().max(32.),
                left: 32.0,
            })
            .on_action(Message::EditAction)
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
            match self.split_orientation {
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
            }
        } else {
            source_col.into()
        }
    }

    pub(crate) fn with_edit_sheets<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(scope) = self.edit_sheet_id() else {
            return base;
        };
        let base = ui::bound::Bound::new((), base).block_keyboard(true);
        let sheet_card = |title: String, detail: String, actions: Element<'a, Message>| {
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
            .style(|t, status| {
                let s = ui::Scheme::of(t);
                let bg = match status {
                    button::Status::Hovered => s.filled_hover,
                    button::Status::Pressed => s.filled_pressed,
                    _ => s.filled,
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: s.on_filled,
                    border: iced::border::rounded(8),
                    ..button::Style::default()
                }
            });
            ui::key_button::button(face, msg)
        };

        let plain_btn = |label: String, msg: Message| {
            let face = button(container(text(label).size(13)).center_y(30))
                .height(30)
                .padding([0, 12])
                .on_press(msg.clone())
                .style(|t, status| {
                    let s = ui::Scheme::of(t);
                    let bg = match status {
                        button::Status::Hovered => s.hover,
                        button::Status::Pressed => s.pressed,
                        _ => iced::Color::TRANSPARENT,
                    };
                    button::Style {
                        background: Some(bg.into()),
                        text_color: s.on_surface,
                        border: iced::border::rounded(8).width(1).color(s.outline),
                        ..button::Style::default()
                    }
                });
            ui::key_button::button(face, msg)
        };

        if self.edit.confirm_show_theirs {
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
            return stack![base, sheet].into();
        }
        if self.edit.conflict_sheet {
            let sheet = sheet_card(
                crate::fl!("file-changed-elsewhere", file = self.filename()),
                "Cove kept that file untouched so nothing is lost. You can save your version as a copy or view their version."
                    .to_owned(),
                row![
                    plain_btn(crate::fl!("common-cancel"), Message::DismissConflict),
                    space().width(Fill),
                    plain_btn(
                        crate::fl!("file-show-theirs"),
                        Message::ShowTheirVersion(false),
                    ),
                    filled_btn(crate::fl!("file-save-copy"), Message::SaveAsCopy),
                ]
                .spacing(8)
                .align_y(Center)
                .into(),
            );
            return stack![base, sheet].into();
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
            return stack![base, sheet].into();
        }
        base.into()
    }

    pub(crate) fn with_tips<'a>(&self, base: Element<'a, Message>) -> Element<'a, Message> {
        if self.tips {
            let tips = bar::modal::Tips {
                sheet: tips_sheet(),
                more: self.tips_more,
                toggle_more: Message::MoreTips(!self.tips_more),
                body_height: None,
            };
            bar::modal::tips(base, tips, Message::Tips(false))
        } else {
            base
        }
    }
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
