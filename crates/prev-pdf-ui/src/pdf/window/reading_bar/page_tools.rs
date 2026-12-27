use super::*;

impl PdfWindow {
    pub(super) fn more_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        hidden: Option<std::rc::Rc<[Item]>>,
        gap: f32,
        tail: f32,
        expanded: bool,
    ) -> Element<'a, Message> {
        let key = Glyph::More;
        let open = hidden.is_some();
        let anchor = bar::glyph_button_with_tail(
            key,
            tip(key),
            self.bar_message(viewer, key),
            open,
            gap,
            tail,
            self.bar_scale(),
            false,
        );
        let height = self.reading_bar_height();
        // Anchor the menu to the whole bar and scroll it in the remaining height.
        let anchor = container(anchor).center_y(height);
        let menu = hidden.map(|hidden| {
            iced::widget::responsive(move |viewport| {
                let menu = match self.sharpen_view(viewer) {
                    Some(panel) => panel,
                    None => self.reading_menu(viewer, &hidden, expanded),
                };
                container(menu)
                    .max_height((viewport.height - height - POPOVER_GAP).max(0.))
                    .into()
            })
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
        });
        // Keep More open after toggling page layout, undo/redo, rotate or
        // bookmarking; sheet/dialog rows dismiss it explicitly, and clicking
        // outside or pressing Escape still closes it.
        bar::popover::anchored_popover(
            anchor,
            menu,
            bar::popover::Placement::More,
            true,
            Message::Overflow(None),
        )
    }

    fn reading_menu<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        hidden: &[Item],
        expanded: bool,
    ) -> Element<'a, Message> {
        let more = self.shell.more_menu(
            bar::more::Frame::Toolbar,
            self.menu == Some(Menu::Pages) || self.markup_option_in_more,
        );
        let commands = more.commands;
        let heading = |name| {
            label(name)
                .size(bar::MENU_HEADING_SIZE)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
        };
        let mut items = more.start(Message::StartScreen);
        let mut hidden_reading: Vec<_> = hidden
            .iter()
            .copied()
            .filter(|item| !matches!(item, Item::Markup(_)))
            .map(|item| self.ordinary_glyph(viewer, item))
            .collect();
        // Moving the button that opens Markup onto its own row must
        // never strand the user with that row closed.
        let target = if expanded {
            customize::TargetBar::FullScreen
        } else {
            customize::TargetBar::Window
        };
        if !self.main_has(target, Item::MarkUp)
            && self.markup_layout.items.contains(&Item::MarkUp.on_strip())
        {
            hidden_reading.push(Glyph::Pen);
        }
        if !hidden_reading.is_empty() {
            let mut rows = iced::widget::Column::new().spacing(2);
            let tile_width = (bar::more::ROW_WIDTH - 4. - 6. * 2.) / 7.;
            for tools in hidden_reading.chunks(7) {
                let mut strip = iced::widget::Row::new().spacing(2);
                for &glyph in tools {
                    let active = self.glyph_active(viewer, glyph);
                    let message = if glyph == Glyph::Laser {
                        Some(Message::Laser(super::super::laser::Event::Toggle))
                    } else if glyph == Glyph::AddNote
                        && viewer.edit.tool == crate::pdf::markup::Tool::Note
                    {
                        Some(Message::StopReadingNote)
                    } else {
                        self.bar_message(viewer, glyph)
                    };
                    strip = strip.push(bar::boxed_glyph(
                        glyph,
                        self.reading_tip(viewer, glyph),
                        message,
                        active,
                        tile_width,
                        BarScale::Standard,
                    ));
                }
                for _ in tools.len()..7 {
                    strip = strip.push(space().width(tile_width));
                }
                rows = rows.push(strip);
            }
            let tools = container(rows).padding(2).style(doc::field);
            items = items
                .push(heading(crate::fl!("reading-tools")))
                .push(space().height(2))
                .push(tools)
                .push(more.divider());
        }
        for &item in hidden {
            if let Item::Markup(mark) = item {
                items = items.push(self.main_markup_button(viewer, mark, 228., true));
            }
        }
        if hidden.iter().any(|i| matches!(i, Item::Markup(_))) {
            items = items.push(more.divider());
        }
        let bookmarked = self.bookmarks().iter().any(|b| b.page == viewer.current);
        // Everyday commands stay at the top level. Groups open to the side.
        items = items
            .push(more.undo_redo(
                self.undo_state(),
                (
                    crate::fl!("pdf-undo"),
                    Message::ReadingShortcut(Action::Undo),
                ),
                (
                    crate::fl!("pdf-redo"),
                    Message::ReadingShortcut(Action::Redo),
                ),
            ))
            .push(commands.help(
                command_row(
                    if bookmarked {
                        super::super::bookmarks_ui::filled_bookmark()
                    } else {
                        icon::icon(Icon::Bookmark, 15)
                    },
                    if bookmarked {
                        crate::fl!("reading-bookmarked")
                    } else {
                        crate::fl!("reading-bookmark")
                    },
                    Action::ToggleBookmark,
                    Some(Message::ReadingShortcut(Action::ToggleBookmark)),
                    bookmarked,
                ),
                if bookmarked {
                    "Remove the shortcut to this page from Bookmarks."
                } else {
                    "Keep a shortcut to this page in Bookmarks."
                },
            ))
            .push(more.divider());
        if !self.image_mode {
            let pages = if viewer.mode == ViewMode::TwoPages {
                crate::fl!("pdf-view-two-pages")
            } else {
                crate::fl!("reading-one-page")
            };
            items = more.groups(
                items,
                [
                    (Panel::Layout, &pages),
                    (Panel::Paper, &controls::paper_name(viewer.paper_mode())),
                ],
                self.active_split().is_some(),
                Message::Reading,
                |p| self.reading_panel(viewer, p),
            );
        }
        items = items
            .push(self.reading.locks_row(Message::Reading, true))
            .push(self.page_tools(viewer))
            .push(more.divider());
        if !self.image_mode {
            items = items.push(
                more.laser_menu_row(Some(Message::Laser(super::super::laser::Event::Toggle))),
            );
            let note_active = viewer.edit.tool == crate::pdf::markup::Tool::Note;
            let (icon, name, press, help) = if note_active {
                (
                    icon::icon(Icon::StickyNote, 15).style(|t| text::Style {
                        color: Some(bar::accent(t)),
                    }),
                    crate::fl!("reading-note-stop"),
                    Message::StopReadingNote,
                    "Stop adding notes and return to reading.",
                )
            } else {
                (
                    icon::icon(Icon::StickyNote, 15),
                    crate::fl!("reading-add-note"),
                    Message::ReadingAddNoteButton,
                    "Click the page where you want to leave a note.",
                )
            };
            let key = crate::shortcuts::label(Action::Tool(crate::shortcuts::ToolKey::Note))
                .unwrap_or_default();
            let hint = label(key)
                .size(bar::MENU_SHORTCUT_SIZE)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                });
            items = items
                .push(commands.help(
                    menu_row(icon, name, hint, note_active).on_press(press),
                    help,
                ))
                .push(more.divider());
        }
        items = items
            .push(more.open_file(Message::OpenMenu))
            .push(more.export_print(
                (
                    crate::fl!("menu-export"),
                    Some(Message::PageAction(PageAction::Export)),
                ),
                (
                    crate::fl!("menu-print"),
                    self.print_available().then_some(Message::Print),
                ),
            ));
        if !self.image_mode {
            items = items.push(
                commands.help(
                    command_row(
                        icon::icon(Icon::History, 15),
                        crate::fl!("menu-revert-to"),
                        Action::RevertTo,
                        self.can_revert()
                            .then_some(Message::Revert(RevertMessage::Open)),
                        false,
                    ),
                    "Go back to a version Cove kept of this PDF.",
                ),
            );
        }
        items = items.push(more.divider());
        items = items.push(
            commands.help(
                menu_row(
                    icon::icon(Icon::Tune, 15),
                    crate::fl!("toolbar-customize"),
                    space(),
                    false,
                )
                .on_press(Message::Customize(Customize::Open)),
                "Choose which tools appear on the toolbar.",
            ),
        );
        more.finish(
            Message::Reading,
            items,
            (!self.image_mode).then_some(Message::Tips(true)),
            Message::OpenSettings,
        )
    }
}

impl PdfWindow {
    /// The arrow and the submenu use the same side.
    fn page_tools<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let open = self.menu == Some(Menu::Pages);
        let chevron = Icon::ChevronLeft;
        let pinned = self.page_tools_pinned;
        let row = menu_row(
            icon::icon(Icon::Stacks, 15),
            crate::fl!("reading-page-tools"),
            icon::icon(chevron, 13).style(move |theme| text::Style {
                color: Some(if pinned {
                    bar::accent(theme)
                } else {
                    bar::paper_hint(theme)
                }),
            }),
            open,
        )
        .on_press(Message::PinPageTools);
        // Keep the same mouse_area node across open/closed states so clicking
        // Page tools to unpin does not reset hover state and reopen on MouseUp.
        let anchor: Element<'_, Message> = if open {
            iced::widget::mouse_area(row).into()
        } else {
            // As the other flyouts do: a row the pointer rests on after
            // aiming past it opens, not only one it enters.
            iced::widget::mouse_area(row)
                .on_enter(Message::Menu(Some(Menu::Pages)))
                .on_move(|_| Message::Menu(Some(Menu::Pages)))
                .into()
        };
        let content = open.then(|| {
            let can_delete = viewer.target_pages().len() < viewer.page_count();
            let rows = self.page_entries(viewer).into_iter().filter_map(|entry| {
                let ui::dropdown::Entry::Item {
                    icon,
                    label: name,
                    message,
                    ..
                } = entry
                else {
                    return None;
                };
                let leading: Element<'_, Message> = icon
                    .map(|glyph| icon::icon(glyph, 15).into())
                    .unwrap_or_else(|| space().into());
                let enabled = !self.page_commands_wait()
                    && match &message {
                        Message::PageAction(PageAction::Delete) => can_delete,
                        Message::PageAction(PageAction::Paste) => self.can_paste_pages(),
                        Message::PageAction(PageAction::Crop) => self.can_crop(),
                        Message::PageAction(PageAction::Redact) => self.redaction_count() > 0,
                        _ => true,
                    };
                let separate = matches!(
                    message,
                    Message::PageAction(
                        PageAction::InsertBlank | PageAction::Copy | PageAction::Crop
                    )
                );
                let help = match &message {
                    Message::PageAction(action) => match action {
                        PageAction::RotateLeft => {
                            "Turn the current or selected pages a quarter turn to the left."
                        }
                        PageAction::RotateRight => {
                            "Turn the current or selected pages a quarter turn to the right."
                        }
                        PageAction::InsertBlank => {
                            "Add a blank page after the current page or selection."
                        }
                        PageAction::InsertFile => {
                            "Insert pages from a file after the current page or selection."
                        }
                        PageAction::Copy => {
                            "Copy the current or selected pages for pasting into a PDF."
                        }
                        PageAction::Paste => {
                            "Insert copied pages after the current page or selection."
                        }
                        PageAction::Crop => "Trim the page to the area you selected.",
                        PageAction::SelectAll => "Select every page of this PDF in the sidebar.",
                        PageAction::Delete => "Remove the current or selected pages from this PDF.",
                        PageAction::Redact => {
                            "Review the marked areas before removing their contents."
                        }
                        PageAction::Export => "Save a separate copy with your changes.",
                        PageAction::ExportFlattened => {
                            "Make markup and filled fields part of the pages in a separate PDF."
                        }
                        PageAction::ExportClean => {
                            "Save a separate PDF without your highlights, notes or markup."
                        }
                    },
                    Message::ReadingShortcut(Action::Sharpen) => bar::sharpen::HELP,
                    Message::ReadingShortcut(Action::RecognizeText) => {
                        "Find words in a scanned page so you can select and search them."
                    }
                    _ => "",
                };
                // The same key hints as the menu bar's Page Tools and the
                // photo's Image Tools.
                let shortcut = match &message {
                    Message::PageAction(action) => match action {
                        PageAction::RotateLeft => Some(Action::RotateLeft),
                        PageAction::RotateRight => Some(Action::RotateRight),
                        PageAction::InsertBlank => Some(Action::InsertBlankPage),
                        PageAction::InsertFile => Some(Action::InsertPagesFromFile),
                        PageAction::Crop => Some(Action::Crop),
                        PageAction::Export => Some(Action::Export),
                        _ => None,
                    },
                    Message::ReadingShortcut(action) => Some(*action),
                    _ => None,
                };
                let key = shortcut
                    .and_then(crate::shortcuts::label)
                    .unwrap_or_default();
                let hint = label(key)
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .style(move |t| text::Style {
                        color: Some(bar::document::row_hint(t, enabled)),
                    });
                let row =
                    menu_row(leading, name, hint, false).on_press_maybe(enabled.then_some(message));
                let command = if help.is_empty() {
                    row.into()
                } else {
                    controls::explain(row, help)
                };
                Some(if separate {
                    iced::widget::column![doc::divider(), command].into()
                } else {
                    command
                })
            });
            // The menus' own slim coral bar.
            use crate::ui::reading::reading_scroll;
            container(reading_scroll::decorate(
                reading_scroll::scroll(
                    iced::widget::Column::with_children(rows).width(Fill),
                    reading_scroll::Kind::Menu,
                )
                .height(Length::Shrink),
                reading_scroll::Kind::Menu,
            ))
            .width(Fill)
            .padding(6)
            .style(bar::menu_surface)
            .into()
        });
        bar::popover::anchored_popover(
            anchor,
            content,
            bar::popover::Placement::Submenu {
                pinned,
                width: bar::popover::PAGE_TOOLS_WIDTH,
                inset: 9.,
            },
            true,
            Message::LeavePageTools,
        )
    }
}
impl PdfWindow {
    /// Choices stay visible beside the menu so their checks can move.
    pub(super) fn reading_panel<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        panel: Panel,
    ) -> Element<'a, Message> {
        use crate::ui::reading::controls::choice_row;
        use prev_store::settings::WidthMargins;
        let send = Message::Reading;
        let key = |action| crate::shortcuts::label(action).unwrap_or_default();
        let rows = match panel {
            Panel::Layout => {
                let two = viewer.mode == ViewMode::TwoPages;
                // A locked zoom keeps its scale, so the fits wait for Unlock.
                let target = self.bar_zoom(viewer);
                let fit = |icon, name: String, action: Action, help: &'static str| {
                    controls::explain(
                        choice_row(
                            icon,
                            name,
                            &key(action),
                            target.selected == Some(action),
                            (!target.locked).then_some(Message::ReadingShortcut(action)),
                        ),
                        help,
                    )
                };
                let margin = |name: String, value: WidthMargins| {
                    controls::explain(
                        choice_row(
                            Icon::WidthNormal,
                            name,
                            "",
                            self.width_margins == value,
                            Some(Message::WidthMarginsChosen(value)),
                        ),
                        controls::margin_help(value),
                    )
                };
                iced::widget::column![
                    controls::explain(
                        choice_row(
                            Icon::Draft,
                            crate::fl!("reading-one-page"),
                            &key(Action::Layout(controls::Layout::OnePage)),
                            !two,
                            Some(Message::ModeSelected(ModeChoice(ViewMode::Continuous))),
                        ),
                        "Show a single column of pages as you scroll."
                    ),
                    controls::explain(
                        choice_row(
                            Icon::TwoPager,
                            crate::fl!("pdf-view-two-pages"),
                            &key(Action::Layout(controls::Layout::TwoPages)),
                            two,
                            Some(Message::ModeSelected(ModeChoice(ViewMode::TwoPages))),
                        ),
                        "Read consecutive pages side by side in this PDF."
                    ),
                    doc::divider(),
                    doc::menu_label(controls::ZOOM_HEADING.into()),
                    fit(
                        Icon::FitWidth,
                        crate::fl!("menu-fit-width"),
                        Action::FitWidth,
                        "Fill the available width, leaving your chosen margins.",
                    ),
                    fit(
                        Icon::FitPage,
                        crate::fl!("reading-fit-page"),
                        Action::ZoomToFit,
                        "Show the entire page in the available space.",
                    ),
                    fit(
                        Icon::OneToOne,
                        crate::fl!("menu-actual-size"),
                        Action::ActualSize,
                        "Return this PDF to 100% zoom.",
                    ),
                    doc::divider(),
                    controls::pointer_section(
                        viewer.hand_active(),
                        |hand| Message::ReadingShortcut(Action::Pointer(hand)),
                        [
                            "Select text and use the page as usual.",
                            "Drag the page to move through the document.",
                        ],
                    ),
                    doc::divider(),
                    doc::menu_label(crate::fl!("settings-width-margins")),
                    margin(crate::fl!("settings-width-edge"), WidthMargins::Edge),
                    margin(crate::fl!("settings-width-small"), WidthMargins::Small),
                    margin(crate::fl!("settings-width-medium"), WidthMargins::Medium),
                    margin(crate::fl!("settings-width-wide"), WidthMargins::Wide),
                    margin(
                        crate::fl!("settings-width-extra-wide"),
                        WidthMargins::ExtraWide
                    ),
                    doc::divider(),
                    self.reading.speed_section(send),
                ]
            }
            Panel::Paper => controls::paper_rows(viewer.paper_mode(), |mode| {
                Message::ReadingShortcut(Action::Paper(mode))
            }),
            Panel::Split => self.shell.split_menu_rows(
                self.split_view_active(),
                Message::ToggleSplitOrientation,
                Some(Message::WindowAction(Action::SwapSides)),
                Some(if self.reading.comparison.is_some() {
                    Message::WindowAction(Action::LinkScrolling)
                } else {
                    Message::LinkScrolling
                }),
                send,
            ),
            Panel::Locks => unreachable!("shared reading controls own these rows"),
            // Photo groups; a PDF never opens them.
            Panel::Display | Panel::Tools | Panel::Backdrop => iced::widget::Column::new(),
        };
        controls::panel(panel, rows)
    }
}

/// An everyday `…` command with its shortcut, disabled (shortcut dimmed)
/// when it cannot run. A filled bookmark tints its row.
fn command_row<'a>(
    icon: impl Into<Element<'a, Message>>,
    name: String,
    action: Action,
    message: Option<Message>,
    filled: bool,
) -> Element<'a, Message> {
    let key = crate::shortcuts::label(action).unwrap_or_default();
    let enabled = message.is_some();
    ui::bound::Bound::new(
        action,
        menu_row(
            icon,
            name,
            label(key)
                .size(bar::MENU_SHORTCUT_SIZE)
                .style(move |t| text::Style {
                    color: Some(bar::document::row_hint(t, enabled)),
                }),
            false,
        )
        .style(move |theme, status| {
            let mut style = bar::menu_row_style(theme, status, false);
            if filled {
                style.text_color = bar::accent(theme);
            }
            style
        })
        .on_press_maybe(message),
    )
    .into()
}
