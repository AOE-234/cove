use super::{column, *};
use crate::ui::reading::search_pill::{SearchPillSpec, StatusAttach};

impl ImageWindow {
    pub(super) fn filename(&self) -> &str {
        bar::rename::filename(self.current_path())
    }

    fn tool(&self, tool: Tool, overflow_width: Option<f32>) -> Element<'_, Message> {
        let target = self.bar_zoom();
        let fit_width = target.selected == Some(Action::FitWidth);
        let pitch_tool = |icon, tip, active, msg| {
            container(bar::document_tool(icon, tip, active, msg))
                .width(overflow_width.unwrap_or(doc::PITCH))
                .align_x(Center)
                .into()
        };
        let (glyph, caption, message, active) = match tool {
            Tool::FitWidth => (
                Glyph::Width,
                shortcuts::hint(crate::fl!("menu-fit-width"), Action::FitWidth),
                Some(Message::FitWidth),
                fit_width,
            ),
            Tool::Fit => {
                let fit = target.selected == Some(Action::ZoomToFit);
                let (label, key, action) = if fit {
                    (
                        crate::fl!("reading-actual-size"),
                        Action::ActualSize,
                        Message::ActualSize,
                    )
                } else {
                    (
                        crate::fl!("reading-fit"),
                        Action::ZoomToFit,
                        Message::FitToWindow,
                    )
                };
                let key = shortcuts::label(key);
                let zoom = target.percent;
                let now = crate::fl!("reading-now-zoom", percent = zoom);
                let tip = key.map_or_else(
                    || format!("{label}\n{now}"),
                    |key| format!("{label} ({key})\n{now}"),
                );
                if !fit && !fit_width {
                    return pitch_tool(Icon::OneToOne, tip, false, Some(action));
                }
                (Glyph::Page, tip, Some(action), fit)
            }
            Tool::RotateLeft => (
                Glyph::RotateLeft,
                shortcuts::hint(crate::fl!("reading-rotate-left"), Action::RotateLeft),
                self.can_rotate().then_some(Message::Edit(Edit::RotateLeft)),
                false,
            ),
            Tool::Rotate => (
                Glyph::Rotate,
                shortcuts::hint(crate::fl!("reading-rotate-right"), Action::RotateRight),
                self.can_rotate()
                    .then_some(Message::Edit(Edit::RotateRight)),
                false,
            ),
            Tool::Laser => {
                return self.shell.laser_toolbar_button(
                    overflow_width.is_some(),
                    Message::Laser,
                    None,
                );
            }
            Tool::Markup => (
                Glyph::Pen,
                shortcuts::hint(crate::fl!("reading-markup"), Action::ShowMarkup),
                self.can_mark_up().then_some(Message::ToggleMarkup),
                // Not active while the photo is still being prepared.
                self.markup_ready_shown(),
            ),
            Tool::Assistant => (
                Glyph::Assistant,
                crate::fl!("assistant-title"),
                Some(Message::OpenReadingAssistant),
                self.assistant_shown,
            ),
            Tool::Share => (
                Glyph::Share,
                crate::fl!("menu-share"),
                Some(Message::Share),
                false,
            ),
            Tool::Play => {
                let (icon, label) = if self.chrome.playing.unwrap_or(true) {
                    (Icon::Pause, crate::fl!("reading-pause"))
                } else {
                    (Icon::PlayArrow, crate::fl!("reading-play"))
                };
                return pitch_tool(icon, label, false, Some(Message::TogglePlayback));
            }
            Tool::Backdrop => {
                return container(self.backdrop_control(false))
                    .padding([0, 6])
                    .into();
            }
            Tool::Grid => {
                // Named apart from the Checkerboard background: this grid
                // marks pixel edges, and only from 600% zoom.
                return pitch_tool(
                    Icon::GridOn,
                    shortcuts::hint(crate::fl!("reading-pixel-grid"), Action::PixelGrid),
                    self.chrome.pixel_grid,
                    Some(Message::TogglePixelGrid),
                );
            }
        };
        if let Some(width) = overflow_width {
            bar::boxed_glyph(
                glyph,
                caption,
                message,
                active,
                width,
                bar::BarScale::Standard,
            )
        } else {
            doc::tool(glyph, caption, message, active, doc::PITCH)
        }
    }

    fn search_pill(&self, width: f32, attach: StatusAttach) -> Element<'_, Message> {
        let search = &self.chrome.search;
        let label = crate::fl!("markdown-search");
        let previous = Message::StepMatch { previous: true };
        let next = Message::StepMatch { previous: false };
        let input = if let Some(id) = search.field.as_ref() {
            let field = iced::widget::text_input(&label, &search.query)
                .id(id.clone())
                .width(Fill)
                .size(bar::SEARCH_TEXT)
                .padding(0)
                .style(bar::search_input_style);
            let input = ui::text_field::search(
                field,
                Message::SearchChanged,
                Some((search.focused, Message::SearchFocus)),
                ui::text_field::SearchKeys {
                    next: next.clone(),
                    previous: previous.clone(),
                    dismiss: Message::DismissSearch,
                    enabled: !self.modal_blocks_key(),
                },
            );
            ui::bound::Bound::new(id.clone(), input).into()
        } else {
            let typed = !search.query.is_empty();
            button(
                text(if typed { search.query.clone() } else { label })
                    .size(bar::SEARCH_TEXT)
                    .wrapping(text::Wrapping::None),
            )
            .width(Fill)
            .padding(0)
            .on_press(Message::FocusSearch)
            .style(move |theme, _| button::Style {
                text_color: if typed {
                    bar::ink(theme)
                } else {
                    bar::field_hint(theme)
                },
                ..Default::default()
            })
            .into()
        };
        let pill = SearchPillSpec {
            scale: doc::SCALE,
            input,
            query: &search.query,
            width,
            focused: search.focused,
            inert: false,
            attach,
            status: self.search_status(),
            results: None,
            arrows: Some([previous, next]),
            clear: (!search.query.is_empty()).then_some(Message::DismissSearch),
        };
        iced::widget::opaque(pill.view())
    }

    fn search_control(&self, width: f32, tabs: bool) -> Element<'_, Message> {
        if width > doc::PITCH {
            return self.search_pill(width, StatusAttach::inline(tabs));
        }
        let open = self.chrome.search.field.is_some();
        let icon = doc::tool(
            Glyph::SearchTool,
            shortcuts::hint(crate::fl!("markdown-search"), Action::Find),
            Some(if open {
                Message::DismissSearch
            } else {
                Message::FocusSearch
            }),
            open,
            doc::PITCH,
        );
        bar::popover::anchored_popover_escape(
            icon,
            open.then(|| {
                container(self.search_pill(320., StatusAttach::InPanel))
                    .padding(5)
                    .style(|t| bar::search_drop_surface(t, doc::SCALE))
                    .into()
            }),
            bar::popover::Placement::Search {
                top: 58. + if tabs { bar::TAB_ROW_HEIGHT } else { 0. },
            },
            true,
            Message::FoldSearch,
            Message::DismissSearch,
        )
    }

    pub(in super::super) fn toolbar(
        &self,
        edge: Option<(f32, f32)>,
        tabs: bool,
    ) -> Element<'_, Message> {
        let bar = container(ui::responsive(move |size| {
            self.toolbar_at(size.width, edge, tabs)
        }))
        .width(Fill)
        .height(doc::HEIGHT);
        ui::bound::Bound::new((self.current, self.items[self.current].load), bar).into()
    }

    pub(in super::super) fn toolbar_at(
        &self,
        width: f32,
        edge: Option<(f32, f32)>,
        tabs: bool,
    ) -> Element<'_, Message> {
        let svg = self.is_svg();
        let multiple = self.order.len() > 1;
        let frames = self.shown().map_or(0, |shown| shown.image.frames.len());
        let split = self.active_split().is_some();
        let available = if split { width - doc::PITCH } else { width };
        let wide = crate::pdf::window::wide_bar_fits(available, self.fullscreen, self.filename());
        let (tools, hidden, room, free) = layout(
            available,
            multiple,
            svg,
            frames > 1,
            self.laser.active,
            self.fullscreen,
            wide,
        );
        // Layout already reserves the magnifier. Expand it before spending
        // spare room on zoom, keeping a readable filename beside it.
        let space_for_search = free + doc::PITCH - doc::NAME_FIRST - doc::NAME_GAP;
        let minimum = if self.chrome.search.field.is_some() {
            bar::search_pill::widths(doc::SCALE, "8888 / 8888").1
        } else {
            bar::search_pill::SEARCH_BASIS
        };
        let search_width = if available < 700. || space_for_search < minimum {
            doc::PITCH
        } else {
            space_for_search.min(
                if self.chrome.search.field.is_some() || !self.chrome.search.query.is_empty() {
                    320.
                } else {
                    // Leave drag space for Fit Width and the SVG turn buttons.
                    // Focus still expands Search.
                    let width = if svg {
                        let arrows = tools
                            .iter()
                            .filter(|t| matches!(t, Tool::RotateLeft | Tool::Rotate))
                            .count();
                        available * 0.20 - arrows as f32 * doc::PITCH
                    } else {
                        available * 0.22
                    };
                    (width - doc::PITCH).clamp(bar::search_pill::SEARCH_BASIS, 320.)
                },
            )
        };
        let extra = search_width - doc::PITCH;
        let (room, free) = (room - extra, free - extra);
        let glass = if search_width == doc::PITCH {
            doc::tool_margin(Glyph::SearchTool)
        } else {
            0.
        };
        let leading = multiple.then(|| {
            doc::tool(
                Glyph::Sidebar,
                crate::fl!("reading-filmstrip"),
                Some(Message::ToggleSidebar),
                if self.chrome.narrow.get() {
                    self.chrome.filmstrip_overlay
                } else {
                    self.sidebar
                },
                doc::LEADING,
            )
        });
        // Zoom Out and Zoom In before the name once every tool
        // is on the bar and the four equal spaces keep `doc::ZOOM_SPACE`
        // with the name at its full width.
        let (zoom_left, zoom_right) = doc::zoom_margins();
        let margins = self.name_margin_before(multiple)
            + zoom_left
            + zoom_right
            + 2. * glass
            + self.tool_margin(tools.first().copied());
        // The widest the name may be while each space keeps its room.
        let zoom_room = free - doc::ZOOM_PAIR + margins - 4. * doc::ZOOM_SPACE;
        let zoom = available >= 860. && hidden.is_empty() && {
            let (_, second) = self.detail_line(f32::INFINITY, frames);
            let natural = doc::heading_fit(self.filename(), f32::INFINITY, second).width;
            zoom_room >= natural.min(doc::NAME_CAP)
        };
        let room = if zoom {
            room.min(zoom_room)
        } else {
            room.min((free - 2. * doc::NAME_GAP).max(80.))
        };
        let (details, second) = self.detail_line(room, frames);
        let fit = doc::heading_fit(self.filename(), room, second);
        let name = doc::heading(
            self.filename(),
            details,
            &fit,
            Message::Named(self.chrome.name.is_none()),
            Some(Message::DragTitle),
            self.chrome.name.is_some(),
        );
        // Equal gaps between visible ink, including the compact Search icon.
        let before = self.name_margin_before(multiple) + fit.ink.left;
        let after = fit.width - fit.ink.right + glass;
        let last = glass + self.tool_margin(tools.first().copied());
        let (lead, to_name, to_search) = if zoom {
            let [lead, to_name, to_search, _] = doc::even_spaces(
                free - doc::ZOOM_PAIR - fit.width,
                [
                    self.name_margin_before(multiple) + zoom_left,
                    zoom_right + fit.ink.left,
                    after,
                    last,
                ],
            );
            (lead, to_name, to_search)
        } else {
            let [lead, to_search, _] = doc::even_spaces(free - fit.width, [before, after, last]);
            (lead, 0., to_search)
        };
        let name = bar::rename::anchor_popover(
            name,
            self.chrome.name.as_ref().map(|name| {
                let panel = ui::in_front(|| {
                    name.panel(
                        self.current_path(),
                        self.chrome.name_id.clone(),
                        Message::ImageNamed,
                        Message::ImageRename,
                        Message::RevealFile,
                    )
                });
                self.folder.menu(panel, Message::Side)
            }),
            doc::HEIGHT,
            true,
            Message::Named(false),
            Some(Message::Named(false)),
        );

        let drag = (!self.fullscreen).then_some(Message::BarPressed);
        if !self.overflow {
            self.chrome.clear_more_tools();
        }
        let more = self.shell.more_button(
            Message::ToggleOverflow,
            Message::CloseOverflow,
            Some(std::convert::identity),
            || {
                if let Some(panel) = self.sharpen_view() {
                    return panel;
                }
                let key = MoreBar {
                    width: available,
                    current: self.current,
                    filmstrip: multiple,
                    svg,
                    animated: frames > 1,
                    markup: self.markup_shown(),
                    laser: self.laser.active,
                    fullscreen: self.fullscreen,
                };
                let tools = self.chrome.more_tools.for_bar(key, || hidden);
                self.more(&tools)
            },
        );
        let split_button = split.then(|| {
            self.shell
                .split_button(Message::Reading, || self.more_panel(Group::Split))
        });
        let mut controls =
            doc::leading(leading, split_button, self.fullscreen).push(space().width(lead));
        if zoom {
            controls = controls
                .push(doc::zoom_pair(
                    Some(Message::ZoomOut),
                    Some(Message::ZoomIn),
                ))
                .push(space().width(to_name));
        }
        let controls = controls
            .push(name)
            .push(space().width(to_search))
            .push(self.search_control(search_width, tabs))
            .push(space().width(Fill))
            .extend(tools.iter().map(|tool| self.tool(*tool, None)));
        doc::bar(controls, more, drag, edge)
    }

    /// The room from the window buttons' ink (or the filmstrip button's
    /// symbol; in full screen, the screen's edge) to where the space before
    /// the name, or the zoom pair, starts.
    fn name_margin_before(&self, multiple: bool) -> f32 {
        let edge = if multiple {
            (doc::LEADING - Glyph::Sidebar.width_at(doc::SCALE)) / 2.
        } else if self.active_split().is_some() {
            doc::tool_margin(Glyph::Split)
        } else {
            doc::leading_clear(self.fullscreen)
        };
        edge + 8.
    }

    /// The room between the first tool's edge and its symbol (`None`:
    /// More). Fit counts its fitted symbol in both states, so the name stays
    /// put while zooming.
    fn tool_margin(&self, tool: Option<Tool>) -> f32 {
        match tool {
            None => doc::tool_margin(Glyph::More),
            Some(Tool::Share) => doc::tool_margin(Glyph::Share),
            Some(Tool::FitWidth) => doc::tool_margin(Glyph::Width),
            Some(Tool::Fit) => doc::tool_margin(Glyph::Page),
            // The bundled Play symbol.
            Some(Tool::Play | Tool::Grid) => (doc::PITCH - 20.) / 2.,
            Some(Tool::RotateLeft) => doc::tool_margin(Glyph::RotateLeft),
            Some(Tool::Rotate) => doc::tool_margin(Glyph::Rotate),
            Some(Tool::Assistant) => doc::tool_margin(Glyph::Assistant),
            Some(Tool::Laser) => doc::tool_margin(Glyph::Laser),
            Some(Tool::Markup) => doc::tool_margin(Glyph::Pen),
            // The background chooser's field, inside six points of padding.
            Some(Tool::Backdrop) => 6.,
        }
    }

    fn detail_line(&self, room: f32, frames: usize) -> (Element<'_, Message>, doc::SecondLine) {
        let format = match self.items[self.current].source {
            Source::Svg => "SVG".into(),
            Source::Raster(_) => self
                .current_path()
                .extension()
                .map_or_else(String::new, |ext| ext.to_string_lossy().to_uppercase()),
        };
        let mut details = Vec::new();
        let has_position = self.order.len() > 1 && self.folder.files.len() <= 1;
        if has_position {
            details.push(crate::fl!(
                "image-position",
                current = (self.photo_position() + 1),
                total = self.order.len()
            ));
        }
        let declared_size = !self.is_svg()
            || self
                .shown()
                .and_then(|shown| shown.image.svg.as_ref())
                .is_some_and(prev_image::svg::Svg::declares_size);
        if let Some((width, height)) = self.items[self.current].size.filter(|_| declared_size) {
            details.push(crate::fl!(
                "image-dimensions",
                width = width,
                height = height
            ));
        } else if self.is_svg() {
            details.push(crate::fl!("reading-vector"));
        }
        details.push(format);
        if frames > 1 {
            details.push(crate::fl!(
                "image-frame-position",
                current = (self.frame + 1),
                total = frames
            ));
        }
        let edited = self.edited();
        let status = if self.is_early_preview() {
            crate::fl!("reading-preparing")
        } else if edited {
            crate::fl!("reading-edited")
        } else {
            String::new()
        };
        let font = ui::font::TEXT;
        // Keep the filmstrip counter first and drop secondary details
        // from the right as the window narrows so "3 of 42" survives longest.
        let min_keep = usize::from(has_position);
        let max_keep = if self.chrome.narrow.get() && room < 155. && !self.is_svg() {
            min_keep
        } else {
            details.len()
        };
        let details = (min_keep..=max_keep)
            .rev()
            .find_map(|count| {
                let mut detail = details[..count].join(" · ");
                if !detail.is_empty() && !status.is_empty() {
                    detail.push_str(" · ");
                }
                (doc::measure(&format!("{detail}{status}"), 12.5, font) <= room
                    || count == min_keep)
                    .then_some(detail)
            })
            .unwrap_or_default();
        let second = doc::second_line(&[&details, &status]);
        let line = row![
            doc::subtitle(details),
            text(status)
                .size(12.5)
                .shaping(text::Shaping::Advanced)
                .wrapping(text::Wrapping::None)
                .style(move |t| text::Style {
                    color: Some(if edited {
                        doc::link(t)
                    } else {
                        bar::paper_hint(t)
                    }),
                }),
        ];
        (line.into(), second)
    }

    pub(super) fn more(&self, hidden: &[Tool]) -> Element<'_, Message> {
        let more = self.shell.more_menu(bar::more::Frame::Document, false);
        let commands = more.commands;
        let svg = self.is_svg();
        let loaded = self.shown().is_some();
        let mut menu = more.start(Message::StartScreen);
        let hidden_tools: Vec<_> = hidden
            .iter()
            .filter(|tool| {
                !matches!(
                    tool,
                    Tool::Backdrop | Tool::Laser | Tool::Assistant | Tool::Share
                )
            })
            .filter(|tool| !(svg && matches!(tool, Tool::RotateLeft | Tool::Rotate)))
            .chain(
                [Tool::Grid, Tool::RotateLeft, Tool::Rotate]
                    .iter()
                    .filter(|_| svg),
            )
            .collect();
        if !hidden_tools.is_empty() {
            let width = doc::PITCH.min((bar::more::ROW_WIDTH - 4.) / hidden_tools.len() as f32);
            menu = menu
                .push(doc::menu_label(crate::fl!("reading-tools")))
                .push(
                    container(
                        row(hidden_tools
                            .into_iter()
                            .map(|tool| self.tool(*tool, Some(width))))
                        .align_y(Center),
                    )
                    .width(Fill)
                    .padding(2)
                    .style(doc::field),
                )
                .push(more.divider());
        }
        let copy_key = shortcuts::label(Action::Copy).unwrap_or_default();
        let save_key = shortcuts::label(Action::Save).unwrap_or_default();
        if !svg || self.marked() {
            menu = menu
                .push(more.undo_redo(
                    self.undo_state(),
                    (crate::fl!("image-undo"), Message::Undo),
                    (crate::fl!("image-redo"), Message::Redo),
                ))
                .push(more.divider());
        }
        let fit = match self.fit {
            Fit::Fit => crate::fl!("menu-zoom-to-fit"),
            Fit::Width => crate::fl!("menu-fit-width"),
            _ => String::new(),
        };
        menu = more.groups(
            menu,
            [
                (Group::Display, &fit),
                (Group::Backdrop, &self.backdrop().label()),
            ],
            self.active_split().is_some(),
            Message::Reading,
            |p| self.more_panel(p),
        );
        // On the bar while it has room; here once it has stepped off.
        let assistant = hidden.contains(&Tool::Assistant).then(|| {
            commands.row(
                Icon::SmartToy,
                crate::fl!("assistant-title"),
                "",
                Some(Message::OpenReadingAssistant),
                "Open or choose your reading assistant.",
            )
        });
        let share = hidden.contains(&Tool::Share).then(|| {
            commands.row(
                Icon::Upload,
                crate::fl!("reading-share"),
                "",
                Some(Message::Share),
                "Choose how to share this image.",
            )
        });
        let inspector_key = shortcuts::label(Action::Inspector).unwrap_or_default();
        menu = menu
            .push(self.reading.locks_row(Message::Reading, true))
            .extend((!svg).then(|| {
                self.reading
                    .flyout(Group::Tools, "", true, Message::Reading, |p| {
                        self.more_panel(p)
                    })
            }))
            .push(more.divider())
            .push(more.laser_menu_row(Some(Message::Laser(bar::laser::Event::Toggle))))
            .push(more.open_file(Message::OpenMenu))
            .extend(assistant)
            .extend(share)
            .push(more.divider())
            // At the top level, as in the Markdown menu.
            .push(commands.row(
                Icon::Info,
                crate::fl!("reading-image-details"),
                &inspector_key,
                Some(Message::TogglePanel(Panel::Inspector)),
                "Show or hide information about this image.",
            ))
            .push(commands.row(
                Icon::ContentCopy,
                if svg {
                    crate::fl!("svg-copy-png")
                } else {
                    crate::fl!("reading-copy-image")
                },
                &copy_key,
                (!self.is_early_preview() && self.shown().is_some()).then_some(Message::CopyImage),
                if svg {
                    "Copy a PNG at twice the original width and height."
                } else {
                    "Copy the image so you can paste it elsewhere."
                },
            ));
        menu = if svg {
            if !hidden.contains(&Tool::Markup) {
                menu = menu.push(commands.row(
                    Icon::Edit,
                    crate::fl!("reading-markup"),
                    &shortcuts::label(Action::ShowMarkup).unwrap_or_default(),
                    self.can_mark_up().then_some(Message::ToggleMarkup),
                    "Draw on a copy and keep the original SVG unchanged.",
                ));
            }
            if self.marked() {
                menu = menu.push(commands.row(
                    Icon::Output,
                    "Save Copy".to_owned(),
                    &save_key,
                    self.can_save_current().then_some(Message::Save),
                    "Save a marked-up PNG beside the original SVG.",
                ));
            }
            menu.push(commands.row(
                Icon::ContentCopy,
                crate::fl!("svg-copy-source"),
                "",
                Some(Message::CopySvg),
                "Copy the original SVG code to the clipboard.",
            ))
            .push(more.divider())
            .push(commands.row(
                Icon::FileExport,
                crate::fl!("svg-export-png"),
                "",
                loaded.then_some(Message::QuickExportSvg2x),
                "Save a PNG at twice the original width and height.",
            ))
        } else {
            let exports_copy = self.save_format().is_none() || self.marked();
            menu.push(commands.row(
                Icon::Output,
                if exports_copy {
                    crate::fl!("reading-save-copy")
                } else {
                    crate::fl!("reading-save")
                },
                &save_key,
                self.can_save_current().then_some(Message::Save),
                photo_save_help(exports_copy),
            ))
        };
        let ready = loaded || self.is_early_preview();
        let export = if svg {
            crate::fl!("reading-export-image")
        } else {
            crate::fl!("reading-export")
        };
        more.finish(
            Message::Reading,
            menu.push(more.export_print(
                (export, ready.then_some(Message::Export)),
                (crate::fl!("reading-print"), ready.then_some(Message::Print)),
            )),
            Some(Message::Tips(true)),
            Message::OpenSettings,
        )
    }

    /// The image options beside the More menu.
    fn more_panel(&self, group: Group) -> Element<'_, Message> {
        let editable = self.can_edit_current() && !self.marked();
        let turn = self.can_rotate_or_flip();
        let rows = match group {
            Group::Backdrop => column![self.backdrop_control(true)],
            Group::Display => {
                let target = self.bar_zoom();
                let zoom = |icon, name: String, action, message, help| {
                    let shortcut = shortcuts::label(action).unwrap_or_default();
                    controls::explain(
                        controls::choice_row(
                            icon,
                            name,
                            &shortcut,
                            target.selected == Some(action),
                            Some(message),
                        ),
                        help,
                    )
                };
                column![
                    zoom(
                        Icon::FitWidth,
                        crate::fl!("menu-fit-width"),
                        Action::FitWidth,
                        Message::FitWidth,
                        "Fill the available width, leaving your chosen margins."
                    ),
                    zoom(
                        Icon::FitPage,
                        crate::fl!("menu-zoom-to-fit"),
                        Action::ZoomToFit,
                        Message::FitToWindow,
                        "Show the entire image in the available space."
                    ),
                    zoom(
                        Icon::OneToOne,
                        crate::fl!("menu-actual-size"),
                        Action::ActualSize,
                        Message::ActualSize,
                        "Return the image to its original size."
                    ),
                    doc::divider(),
                    controls::pointer_section(
                        self.hand_active(),
                        Message::Pointer,
                        [
                            "Click and select as usual.",
                            "Drag the image to move around it.",
                        ],
                    ),
                    doc::divider(),
                    self.reading.speed_section(Message::Reading),
                ]
            }
            Group::Tools => {
                let tool = |icon, name: String, action, message, help| {
                    let shortcut = shortcuts::label(action).unwrap_or_default();
                    controls::explain(
                        doc::menu_row(icon, name, &shortcut, editable.then_some(message)),
                        help,
                    )
                };
                let explain = |button: Element<'static, Message>, help| {
                    controls::explain(container(button).width(Fill).center_x(Fill), help)
                };
                let rotate = |glyph, name: String, action, edit, help| {
                    explain(
                        bar::boxed_glyph(
                            glyph,
                            shortcuts::hint(name, action),
                            turn.then_some(Message::Edit(edit)),
                            false,
                            44.,
                            bar::BarScale::Standard,
                        ),
                        help,
                    )
                };
                let flip = |icon, name: String, action, edit, help| {
                    explain(
                        bar::document_tool(
                            icon,
                            shortcuts::hint(name, action),
                            false,
                            turn.then_some(Message::Edit(edit)),
                        ),
                        help,
                    )
                };
                let transforms = row![
                    rotate(
                        Glyph::RotateLeft,
                        crate::fl!("reading-rotate-left"),
                        Action::RotateLeft,
                        Edit::RotateLeft,
                        "Turn the photo a quarter turn to the left."
                    ),
                    rotate(
                        Glyph::Rotate,
                        crate::fl!("reading-rotate-right"),
                        Action::RotateRight,
                        Edit::RotateRight,
                        "Turn the photo a quarter turn to the right."
                    ),
                    flip(
                        Icon::Flip,
                        crate::fl!("reading-flip-horizontal"),
                        Action::FlipHorizontal,
                        Edit::FlipHorizontal,
                        "Mirror the photo from left to right."
                    ),
                    flip(
                        Icon::FlipVertical,
                        crate::fl!("reading-flip-vertical"),
                        Action::FlipVertical,
                        Edit::FlipVertical,
                        "Flip the photo from top to bottom."
                    ),
                ]
                .width(Fill)
                .align_y(Center);
                column![
                    tool(
                        Icon::Crop,
                        crate::fl!("reading-crop"),
                        Action::Crop,
                        Message::StartCrop,
                        "Choose which part of the picture to keep."
                    ),
                    tool(
                        bar::sharpen::ICON,
                        bar::sharpen::NAME.into(),
                        Action::Sharpen,
                        Message::OpenSharpen,
                        bar::sharpen::HELP
                    ),
                    tool(
                        Icon::Tune,
                        crate::fl!("reading-adjust-color"),
                        Action::AdjustColor,
                        Message::TogglePanel(Panel::AdjustColor),
                        "Adjust light and color in the photo."
                    ),
                    tool(
                        Icon::AspectRatio,
                        crate::fl!("reading-resize"),
                        Action::ResizeImage,
                        Message::TogglePanel(Panel::AdjustSize),
                        "Change the picture’s pixel dimensions."
                    ),
                    doc::divider(),
                    doc::menu_label(crate::fl!("reading-rotate-flip")),
                    container(transforms).padding(2).style(doc::field),
                ]
            }
            Group::Split => self.shell.split_menu_rows(
                self.split_view_active(),
                Message::ToggleSplitOrientation,
                Some(Message::Side(crate::ui::Outside::new(Action::SwapSides))),
                Some(Message::LinkScrolling),
                Message::Reading,
            ),
            Group::Locks => unreachable!("shared reading controls own these rows"),
            Group::Layout | Group::Paper => column![],
        };
        controls::panel(group, rows)
    }
}
