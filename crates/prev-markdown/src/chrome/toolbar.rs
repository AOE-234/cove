//! Title, history, search controls, zoom and overflow menu.
use super::*;
use iced::widget::column;

impl MarkdownWindow {
    pub(crate) fn toolbar(&self, width: f32, tabs: bool) -> Element<'_, Message> {
        let has_headings = self.headings().next().is_some();
        let subtitle_text = if self.edit.is_dirty() {
            crate::fl!("markdown-edited")
        } else {
            word_count(self.counts.0)
        };
        let natural = doc::heading_fit(
            self.filename(),
            f32::INFINITY,
            doc::second_line(&[&subtitle_text]),
        )
        .width;
        let split = self.active_split().is_some();
        let available = if split { width - doc::PITCH } else { width };
        let layout = layout(
            available,
            Bar {
                outline: has_headings,
                active_search: !self.query.is_empty(),
                editing: self.edit.active,
                laser_active: self.laser.active,
                fullscreen: self.fullscreen,
            },
            natural,
            tabs || self.edit.active,
        );
        let narrow = width < OUTLINE_MIN;
        self.chrome.narrow.set(narrow);
        let leading = has_headings.then(|| {
            doc::tool(
                Glyph::Sidebar,
                crate::fl!("reading-outline"),
                Some(Message::Outline),
                if narrow {
                    self.chrome.outline_overlay
                } else {
                    self.chrome.outline
                },
                doc::LEADING,
            )
        });
        let fit = doc::heading_fit(
            self.filename(),
            layout.name_width,
            doc::second_line(&[&subtitle_text]),
        );
        let name = doc::heading(
            self.filename(),
            doc::subtitle(subtitle_text),
            &fit,
            Message::Name(self.chrome.name.is_none()),
            Some(Message::DragTitle),
            self.chrome.name.is_some(),
        );
        let spaces = self.name_spaces(available, &layout, &fit);
        let name: Element<'_, Message> = if self.edit.is_dirty() {
            let dot = container(space()).width(6).height(6).style(|theme| {
                container::Style::default()
                    .background(ui::Scheme::of(theme).primary)
                    .border(iced::border::rounded(3))
            });
            row![dot, name].spacing(6).align_y(Center).into()
        } else {
            name
        };
        let name = bar::rename::anchor_popover(
            name,
            self.chrome.name.as_ref().map(|name| {
                self.folder.menu(
                    name.panel(
                        &self.path,
                        self.chrome.name_id.clone(),
                        Message::RenameInput,
                        Message::Rename,
                        Message::RevealFile,
                    ),
                    Message::Side,
                )
            }),
            doc::HEIGHT,
            true,
            Message::Name(false),
            Some(Message::EscapeDismiss(Box::new(Message::Name(false)))),
        );
        let can_back = self.can_go_back();
        let can_forward = !self.forward.is_empty();
        let back_tip = crate::shortcuts::hint(crate::fl!("reading-back"), Action::Back);
        let forward_tip = crate::shortcuts::hint(crate::fl!("reading-forward"), Action::Forward);
        let history_btn = |sf: &'static str,
                           fallback: Icon,
                           enabled: bool,
                           tip: String,
                           on_click: Message,
                           is_back: bool| {
            let tint = if enabled {
                bar::SymbolTint::Ink
            } else {
                bar::SymbolTint::Disabled
            };
            let glyph = bar::sf_symbol(sf, fallback, 13.5, 16, true, tint);
            let btn = button(container(glyph).center_x(BACK_BTN).center_y(30))
                .width(BACK_BTN)
                .height(30)
                .padding(0)
                .on_press_maybe(enabled.then_some(on_click))
                .style(move |theme, status| {
                    if enabled {
                        bar::choice_style(theme, status, false)
                    } else {
                        button::Style::default()
                    }
                });
            let btn: Element<'_, Message> = if !enabled {
                btn.into()
            } else if is_back && self.back.is_empty() {
                // The beginning is a fallback, not a list of visited files.
                bar::hover(btn, tip)
            } else {
                mouse_area(bar::hover(btn, tip))
                    .on_right_press(Message::HistoryMenu(Some(is_back)))
                    .into()
            };
            let btn = ui::drag_region::no_drag(iced::widget::opaque(btn));
            popover::anchored_popover_escape(
                btn,
                (self.chrome.history_menu == Some(is_back)).then(|| self.history_popover(is_back)),
                popover::Placement::Name {
                    bar_bottom: doc::HEIGHT,
                },
                true,
                Message::HistoryMenu(None),
                Message::EscapeDismiss(Box::new(Message::HistoryMenu(None))),
            )
        };
        let history = layout.forward_inline.then(|| {
            [
                history_btn(
                    "chevron.left",
                    Icon::ChevronLeft,
                    can_back,
                    back_tip,
                    Message::Back,
                    true,
                ),
                history_btn(
                    "chevron.right",
                    Icon::ChevronRight,
                    can_forward,
                    forward_tip,
                    Message::Forward,
                    false,
                ),
            ]
        });
        let compact = layout.search_width == doc::PITCH;
        self.search_drop_down.set(compact);
        let search = if compact {
            let tool = doc::tool(
                Glyph::SearchTool,
                crate::fl!("markdown-search"),
                Some(if self.chrome.search {
                    Message::DismissSearch
                } else {
                    Message::FocusSearch
                }),
                self.chrome.search,
                doc::PITCH,
            );
            popover::anchored_popover_escape(
                tool,
                self.chrome.search.then(|| {
                    container(self.search_pill(if self.query.is_empty() {
                        SEARCH_OPEN
                    } else {
                        SEARCH_TYPED
                    }))
                    .padding(5)
                    .style(|t| bar::search_drop_surface(t, doc::SCALE))
                    .into()
                }),
                // Under the tab row when one shows, so the
                // shown tab's name and close button stay in sight.
                popover::Placement::Search {
                    top: 58. + if tabs { bar::TAB_ROW_HEIGHT } else { 0. },
                },
                true,
                Message::DismissSearch,
                Message::EscapeDismiss(Box::new(Message::DismissSearch)),
            )
        } else {
            self.search_pill(layout.search_width)
        };
        let more = self.shell.more_button(
            Message::More(!self.overflow),
            Message::More(false),
            Some(|m| Message::EscapeDismiss(Box::new(m))),
            || self.more(&layout),
        );
        let split_button = split.then(|| {
            self.shell
                .split_button(Message::Reading, || self.more_panel(Group::Split))
        });
        let mut controls = doc::leading(leading, split_button, self.fullscreen);
        for button in history.into_iter().flatten() {
            controls = controls.push(button);
        }
        if layout.pan_inline {
            let seg_btn = |glyph: Glyph, tip: String, chosen: bool, target: bool| {
                let face = container(glyph.image_at(doc::SCALE))
                    .center_x(34)
                    .center_y(26);
                bar::hover(
                    button(face)
                        .width(34)
                        .height(26)
                        .padding(0)
                        .on_press(Message::SetPanMode(target))
                        .style(move |t, status| {
                            let mut s = bar::segment_style(t, status, chosen);
                            s.border.radius = 7.0.into();
                            s
                        }),
                    tip,
                )
            };
            let pointer_pill = container(bar::pill::track(
                row![
                    seg_btn(
                        Glyph::Select,
                        crate::shortcuts::hint(
                            crate::fl!("markup-tool-select"),
                            Action::Pointer(false)
                        ),
                        !self.chrome.pan_mode,
                        false
                    ),
                    seg_btn(
                        Glyph::Hand,
                        crate::shortcuts::hint(
                            crate::fl!("reading-move-page"),
                            Action::Pointer(true)
                        ),
                        self.chrome.pan_mode,
                        true
                    ),
                ]
                .align_y(Center),
                2,
                Some(usize::from(self.chrome.pan_mode)),
            ))
            .padding(1)
            .height(28)
            .align_y(Center)
            .style(|t| {
                doc::field(t).border(
                    iced::border::rounded(8.)
                        .width(1.)
                        .color(bar::search_outline(t)),
                )
            });
            controls = controls
                .push(space().width(3))
                .push(ui::drag_region::no_drag(iced::widget::opaque(pointer_pill)))
                .push(space().width(3));
        }
        if layout.stepper {
            // Markdown's zoom is its text size, so the text size
            // stepper is the zoom control just before the name.
            controls = controls
                .push(space().width(spaces[0]))
                .push(ui::drag_region::no_drag(iced::widget::opaque(
                    self.stepper(false),
                )));
        }
        controls = controls
            .push(space().width(spaces[1]))
            .push(name)
            .push(space().width(spaces[2]))
            .push(search)
            .push(space().width(Fill));
        let (assistant, share, drag) = (
            Message::OpenReadingAssistant,
            Some(Message::Share),
            (!self.fullscreen).then_some(Message::BarPressed),
        );
        if layout.laser_inline {
            controls = controls.push(self.shell.laser_toolbar_button(
                false,
                Message::Laser,
                Some(|m| Message::EscapeDismiss(Box::new(m))),
            ));
        }
        if layout.assistant_inline {
            controls = controls.push(doc::tool(
                Glyph::Assistant,
                crate::fl!("assistant-title"),
                Some(assistant),
                self.assistant_shown,
                doc::PITCH,
            ));
        }
        controls = controls.push(doc::tool(
            Glyph::Pen,
            crate::shortcuts::hint(crate::fl!("markdown-edit"), Action::EditMarkdown),
            Some(Message::ToggleEdit),
            self.edit.active,
            doc::PITCH,
        ));
        if layout.share_inline {
            controls = controls.push(doc::tool(
                Glyph::Share,
                crate::fl!("menu-share"),
                share,
                false,
                doc::PITCH,
            ));
        }
        doc::bar(controls, more, drag, self.geometry.y > 0. && !tabs)
    }

    /// The clear space from Back or Forward to the name, from the
    /// name to Search, and from Search to the next control is equal, ink to
    /// ink. The last space fills what is left. With the text size
    /// stepper before the name, the space from Back or Forward to the
    /// stepper's outline is a fourth equal space (the first returned; 0
    /// without the stepper).
    fn name_spaces(&self, width: f32, layout: &Layout, fit: &doc::HeadingFit) -> [f32; 4] {
        // The edited dot and its six points of spacing come before the name.
        let dot = if self.edit.is_dirty() { 12. } else { 0. };
        let ink_left = if dot > 0. { 0. } else { fit.ink.left };
        let group = dot + fit.width;
        // The Cursor/Hand pill has three points of padding at either end.
        let before = if layout.pan_inline {
            3.
        } else if !layout.forward_inline && !layout.outline && self.active_split().is_some() {
            doc::tool_margin(Glyph::Split) + 8.
        } else if layout.forward_inline {
            let (_, chevron_right) = bar::sf_symbol_ink("chevron.right", 13.5, 16, true);
            BACK_BTN - (BACK_BTN - 16.) / 2. - chevron_right
        } else if layout.outline {
            (doc::LEADING - Glyph::Sidebar.width_at(doc::SCALE)) / 2. + 8.
        } else {
            doc::leading_clear(self.fullscreen) + 8.
        } + ink_left;
        let search = if layout.search_width == doc::PITCH {
            doc::tool_margin(Glyph::SearchTool)
        } else {
            0.
        };
        let next = if layout.laser_inline {
            doc::tool_margin(Glyph::Laser)
        } else if layout.assistant_inline {
            doc::tool_margin(Glyph::Assistant)
        } else {
            doc::tool_margin(Glyph::Pen)
        };
        let free = width - layout.fixed + 6. - layout.search_width - group;
        let to_search = group - (dot + fit.ink.right) + search;
        if layout.stepper {
            // The stepper's outline is ink at its edges; its six points of
            // padding on each side join the spaces.
            doc::even_spaces(
                free + 12.,
                [before - ink_left, ink_left, to_search, search + next],
            )
        } else {
            let [a, b, c] = doc::even_spaces(free, [before, to_search, search + next]);
            // A filled field may use nearly all the room beside a long name.
            // Keep a draggable gap before the first tool's full hit area.
            let shift = if self.query.is_empty() {
                0.
            } else {
                (3. - c).clamp(0., b)
            };
            [0., a, b - shift, c + shift]
        }
    }

    fn history_popover(&self, is_back: bool) -> Element<'_, Message> {
        let stack = if is_back { &self.back } else { &self.forward };
        let mut items = column![];
        for (idx, entry) in stack.iter().rev().take(10).enumerate() {
            let actual_index = stack.len() - 1 - idx;
            let file = entry
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Markdown");
            // The 236 pt menu row includes two insets, an icon and three gaps.
            let (label, shortened) = bar::file_label(file, entry.heading.as_deref(), 12., 186.);
            let row = doc::menu_row(
                if is_back {
                    Icon::ChevronLeft
                } else {
                    Icon::ChevronRight
                },
                label,
                "",
                Some(Message::JumpHistory(is_back, actual_index)),
            );
            items = items.push(if shortened {
                bar::file_reveal(
                    row,
                    file.to_owned(),
                    entry.heading.clone(),
                    bar::FilePlacement::Menu,
                )
            } else {
                row
            });
        }
        doc::menu(items)
    }

    pub(crate) fn search_accepts_return(&self) -> bool {
        self.chrome.search
            && self.chrome.font_draft.is_none()
            && self.chrome.name.is_none()
            && !self.overflow
            && !self.chrome.outline_overlay
            && self.chrome.context.is_none()
            && !self.tips
            && !self.export_open()
    }

    fn search_pill(&self, width: f32) -> Element<'_, Message> {
        let empty = self.query.trim().is_empty();
        let open = self.chrome.search;
        let focused = open && self.chrome.search_focused;
        let count = self.found.get();
        let input: Element<'_, Message> = if open {
            let input = text_input(&crate::fl!("markdown-search"), &self.query)
                .size(bar::SEARCH_TEXT)
                .padding(0)
                .width(Fill)
                .id(self.search_id.clone())
                .style(bar::search_input_style);
            ui::text_field::search(
                input,
                !self.query.is_empty(),
                Message::SearchChanged,
                Some((self.chrome.search_focused, Message::SearchFocusChanged)),
                ui::text_field::SearchKeys {
                    next: Message::SearchReturn { previous: false },
                    previous: Message::SearchReturn { previous: true },
                    dismiss: None,
                    enabled: self.search_accepts_return(),
                },
            )
        } else {
            // A search still on (after its tab was left and
            // shown again) keeps its word in the field, not "Search".
            let typed = !self.query.is_empty();
            let label = if typed {
                self.query.clone()
            } else {
                crate::fl!("markdown-search")
            };
            button(
                text(label)
                    .size(bar::SEARCH_TEXT)
                    .wrapping(text::Wrapping::None),
            )
            .width(Fill)
            .padding(0)
            .on_press(Message::FocusSearch)
            .style(move |t, _| button::Style {
                text_color: if typed {
                    bar::search_input_style(t, iced::widget::text_input::Status::Active).value
                } else {
                    bar::field_hint(t)
                },
                ..Default::default()
            })
            .into()
        };
        let count_label = (!empty).then(|| {
            if count == 0 {
                crate::fl!("reading-no-matches")
            } else {
                crate::fl!(
                    "markdown-match",
                    current = (self.current.unwrap_or_default().min(count - 1) + 1usize),
                    total = count
                )
            }
        });
        let pill = SearchPillSpec {
            scale: doc::SCALE,
            input,
            query: &self.query,
            width,
            focused,
            inert: false,
            attach: StatusAttach::Below,
            status: count_label,
            results: None,
            arrows: (count > 0).then_some([Message::PreviousMatch, Message::NextMatch]),
            clear: (!self.query.is_empty()).then_some(Message::DismissSearch),
        };
        iced::widget::opaque(pill.view())
    }

    fn stepper(&self, menu: bool) -> Element<'_, Message> {
        let editing = self.chrome.font_draft.is_some();
        let digit_font = iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        };
        let size = if menu { 13. } else { 12.5 };
        let edit: Element<'_, Message> = if let Some(draft) = &self.chrome.font_draft {
            text_input("", draft)
                .id(self.chrome.font_id.clone())
                .width(22)
                .align_x(Center)
                .size(size)
                .font(digit_font)
                .padding(0)
                .on_input(Message::TextSizeInput)
                .on_submit(Message::TextSizeCommit)
                .style(|t, status| text_input::Style {
                    selection: bar::selection_fill(t),
                    ..bar::search_input_style(t, status)
                })
                .into()
        } else {
            button(text(self.font_size.to_string()).size(size).font(digit_font))
                .on_press(Message::TextSizeBegin)
                .padding(0)
                .style(|t, _| button::Style {
                    text_color: bar::title(t),
                    ..Default::default()
                })
                .into()
        };
        let value = bar::hover(
            container(
                row![
                    edit,
                    container(
                        text(crate::fl!("reading-point-unit"))
                            .size(if menu { 11. } else { 10.5 })
                            .style(|t| text::Style {
                                color: Some(bar::field_hint(t))
                            })
                    )
                    .padding(iced::Padding::default().top(1.))
                ]
                .spacing(3)
                .align_y(Center),
            )
            .center_x(42),
            crate::fl!("reading-text-size-tip"),
        );
        let step = |higher| {
            let message = if higher {
                Message::ZoomIn
            } else {
                Message::ZoomOut
            };
            let tip = if higher {
                doc::zoom_hint(
                    crate::fl!("reading-larger-text"),
                    crate::shortcuts::Action::ZoomIn,
                )
            } else {
                doc::zoom_hint(
                    crate::fl!("reading-smaller-text"),
                    crate::shortcuts::Action::ZoomOut,
                )
            };
            let face = container(text(if higher { "+" } else { "−" }).size(13))
                .center_x(Fill)
                .center_y(Fill);
            bar::hover(
                button(face)
                    .width(if menu { 28 } else { 24 })
                    .height(if menu { 26 } else { 24 })
                    .on_press_maybe(
                        (step_size(self.font_size, higher) != self.font_size).then_some(message),
                    )
                    .padding(0)
                    .style(|t, status| bar::menu_row_style(t, status, false)),
                tip,
            )
        };
        let mut row = row![step(false)].align_y(Center);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(value);
        if menu {
            row = row.push(space().width(Fill));
        }
        row = row.push(step(true));
        let stepper = container(row)
            .height(30)
            .align_y(Center)
            .padding([0, 3])
            .style(move |t| {
                doc::field(t).border(
                    iced::border::rounded(if menu { 9. } else { 8. })
                        .width(if editing {
                            1.5
                        } else if menu {
                            0.
                        } else {
                            1.
                        })
                        .color(if editing {
                            bar::search_focus_ring(t)
                        } else {
                            bar::search_outline(t)
                        }),
                )
            });
        let stepper = if menu {
            stepper.width(Fill)
        } else {
            stepper.width(STEPPER)
        };
        if editing {
            doc::commit_on_outside(
                stepper.into(),
                Message::TextSizeCommit,
                Message::TextSizeCancel,
            )
        } else {
            stepper.into()
        }
    }

    fn more(&self, layout: &Layout) -> Element<'_, Message> {
        let more = self.shell.more_menu(bar::more::Frame::Document, false);
        let commands = more.commands;
        let mut items = more.start(Message::StartScreen);
        if !layout.forward_inline {
            // Back and Forward wait here together on a narrow bar.
            items = items
                .push(commands.row(
                    Icon::ChevronLeft,
                    crate::fl!("reading-back"),
                    "",
                    self.can_go_back().then_some(Message::Back),
                    "Return to the previous reading position.",
                ))
                .push(commands.row(
                    Icon::ChevronRight,
                    crate::fl!("reading-forward"),
                    "",
                    (!self.forward.is_empty()).then_some(Message::Forward),
                    "Go forward to the place you just left.",
                ))
                .push(more.divider());
        }
        if !layout.assistant_inline || !layout.share_inline {
            if !layout.assistant_inline {
                let assistant_msg = Message::OpenReadingAssistant;
                // `SmartToy` draws the bar's Assistant symbol in a menu row.
                items = items.push(commands.row(
                    Icon::SmartToy,
                    crate::fl!("assistant-title"),
                    "",
                    Some(assistant_msg),
                    "Open or choose your reading assistant.",
                ));
            }
            if !layout.share_inline {
                let share_msg = Some(Message::Share);
                items = items.push(commands.row(
                    Icon::Upload,
                    crate::fl!("reading-share"),
                    "",
                    share_msg,
                    "Choose how to share this document.",
                ));
            }
            items = items.push(more.divider());
        }
        // The same first row as the PDF and photo menus; it lights up while
        // editing has something to undo or redo.
        items = items
            .push(more.undo_redo(
                self.undo_state(),
                (crate::fl!("menu-undo"), Message::Replay { redo: false }),
                (crate::fl!("menu-redo"), Message::Replay { redo: true }),
            ))
            .push(more.divider());
        let has_text = self.has_content();
        let inspector_key = crate::shortcuts::label(Action::Inspector).unwrap_or_default();
        let width = if self.full_width {
            crate::fl!("reading-width-full")
        } else {
            crate::fl!("reading-width-focused")
        };
        let items = more.groups(
            items,
            [
                (Group::Layout, &width),
                (Group::Paper, &controls::paper_name(self.paper)),
            ],
            self.active_split().is_some(),
            true,
            Message::Reading,
            |p| self.more_panel(p),
        );
        more.finish(
            Message::Reading,
            items
                .push(self.reading.locks_row(Message::Reading, false))
                .push(more.divider())
                .push(more.laser_menu_row(
                    (!self.edit.active).then_some(Message::Laser(laser::Event::Toggle)),
                ))
                .push(more.open_file(Message::OpenMenu))
                .push(more.divider())
                .push(commands.row(
                    Icon::Info,
                    crate::fl!("markdown-inspector"),
                    &inspector_key,
                    Some(Message::ToggleInspector),
                    "Show or hide information about this document.",
                ))
                .push(commands.row(
                    Icon::ContentCopy,
                    crate::fl!("reading-copy-all-markdown"),
                    "",
                    Some(Message::CopySource),
                    "Copy the full text with its Markdown formatting.",
                ))
                .push(more.divider())
                .push(more.export_print(
                    (
                        crate::fl!("reading-export-image"),
                        has_text.then_some(Message::Export),
                    ),
                    (
                        crate::fl!("reading-print"),
                        has_text.then_some(Message::Print),
                    ),
                )),
            Some(Message::Tips(true)),
            Message::OpenSettings,
        )
    }

    /// Whether the second pane shows: the editor's split while editing.
    pub fn split_on(&self) -> bool {
        if self.edit.active {
            self.edit.pane == crate::edit::EditPane::Split
        } else {
            self.split_active
        }
    }

    /// A group beside the Markdown menu.
    fn more_panel(&self, panel: Group) -> Element<'_, Message> {
        // Pressing the choice already in effect keeps the group open.
        let stay = Message::Reading(Control::Show(panel));
        let rows = match panel {
            Group::Layout => {
                let width_option = |full, name: String, help| {
                    let selected = self.full_width == full;
                    let action = if selected {
                        stay.clone()
                    } else {
                        Message::ToggleFullWidth
                    };
                    controls::explain(
                        doc::segment(text(name).size(bar::MENU_OPTION_SIZE), selected, action),
                        help,
                    )
                };
                let width = row![
                    width_option(
                        false,
                        crate::fl!("reading-width-focused"),
                        "Keep lines short and centered for easier reading."
                    ),
                    width_option(
                        true,
                        crate::fl!("reading-width-full"),
                        "Use the full window width for the text."
                    ),
                ];
                let pointer_option = |pan, symbol, icon, name: String, help| {
                    let selected = self.chrome.pan_mode == pan;
                    let tint = if selected {
                        bar::SymbolTint::Active
                    } else {
                        bar::SymbolTint::Ink
                    };
                    let label = row![
                        bar::sf_symbol(symbol, icon, 12., 14, false, tint),
                        text(name).size(bar::MENU_OPTION_SIZE)
                    ]
                    .spacing(5)
                    .align_y(Center);
                    controls::explain(
                        doc::segment(label, selected, Message::SetPanMode(pan)),
                        help,
                    )
                };
                let pointer = row![
                    pointer_option(
                        false,
                        "cursorarrow",
                        Icon::ArrowSelector,
                        crate::fl!("reading-pointer-cursor"),
                        "Drag over words to select text."
                    ),
                    pointer_option(
                        true,
                        "hand.raised",
                        Icon::Resize,
                        crate::fl!("reading-pointer-hand"),
                        "Drag the page to move through the document."
                    ),
                ];
                let pill = |options, second| {
                    container(bar::pill::track(options, 2, Some(usize::from(second))))
                        .padding(2)
                        .style(doc::field)
                };
                column![
                    doc::menu_label(crate::fl!("reading-text-size")),
                    controls::explain(
                        self.stepper(true),
                        "Type a text size or use the buttons to adjust it."
                    ),
                    space().height(6),
                    doc::menu_label(crate::fl!("reading-width-label")),
                    pill(width, self.full_width),
                    space().height(6),
                    doc::menu_label(crate::fl!("reading-pointer")),
                    pill(pointer, self.chrome.pan_mode),
                    space().height(6),
                    self.reading.speed_section(Message::Reading),
                ]
            }
            Group::Paper => controls::paper_rows(self.paper, Message::Paper),
            Group::Split => self.shell.split_menu_rows(
                self.split_on(),
                Message::ToggleSplitOrientation,
                (!self.edit.active)
                    .then_some(Message::Side(crate::ui::Outside::new(Action::SwapSides))),
                (!self.edit.active).then_some(Message::LinkScrolling),
                Message::Reading,
            ),
            Group::Locks => unreachable!("shared reading controls own these rows"),
            Group::Backdrop | Group::Display | Group::Tools => column![],
        };
        controls::panel(panel, rows)
    }
}
