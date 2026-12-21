use super::{column, *};

impl PdfWindow {
    pub fn sync_folder_margin(&mut self) {
        let margin = if self.in_slideshow() || self.image_mode {
            0.
        } else {
            self.folder.clearance()
        };
        if let Some(viewer) = self.viewer_mut() {
            viewer.set_folder_margin(margin);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.set_folder_margin(margin);
        }
    }

    /// One device pixel along the bar's lower edge, spanning only the
    /// visible page width(s) scrolled beneath the bar so the side paper
    /// margins flow seamlessly into the bar. Hidden while a page's top edge
    /// is at or below the bar; faded in over the next eight points.
    fn scrolled_edge<'a>(&self, viewer: &PdfViewer) -> Element<'a, Message> {
        let scale = self.device_scale.max(1.);
        let thickness = 1. / scale;
        let view_w = viewer.view.width.max(0.);
        let drawn_x = viewer.view.x.round();
        let mut spans: Vec<(f32, f32, f32)> = viewer
            .layout
            .pages
            .iter()
            .flatten()
            .filter_map(|page| {
                if page.y >= viewer.view.y || page.bottom() <= viewer.view.y {
                    return None;
                }
                let shown = ((viewer.view.y - page.y) / 8.).clamp(0., 1.);
                if shown <= 0. {
                    return None;
                }
                let x = ((page.x - drawn_x) * scale).round() / scale;
                let width = (page.width * scale - 0.01).ceil().max(0.) / scale;
                let left = x.clamp(0., view_w);
                let right = (x + width).clamp(0., view_w);
                (right > left).then_some((left, right, shown))
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut row = iced::widget::Row::new().height(thickness);
        let mut cursor = 0.0_f32;
        for (left, right, shown) in spans {
            let start = left.max(cursor);
            if right <= start {
                continue;
            }
            if start > cursor {
                row = row.push(space().width(start - cursor).height(thickness));
            }
            row = row.push(
                container(space())
                    .width(right - start)
                    .height(thickness)
                    .style(move |theme| {
                        container::Style::default()
                            .background(ui::reading::scrolled_edge(theme, shown))
                    }),
            );
            cursor = right;
        }
        row.width(Fill).into()
    }

    /// The height of the reading bar at the window's top, in points.
    /// Whether the last bar drawn was the wide full-screen arrangement, with
    /// its own tools, rather than the ordinary bar.
    pub fn wide_full_screen_bar(&self) -> bool {
        self.expanded_bar_shown.get()
    }

    pub fn top_bar_height(&self) -> f32 {
        self.reading_bar_height()
    }

    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.inspector.is_some()
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.view_with(None, None)
    }

    /// The window, with `side` in the place of a panel on the right: the
    /// window's whole height, beside the bars, as the inspector is.
    pub fn view_with<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        self.view_with_comparison(side, strip, None, None)
    }

    pub fn view_with_comparison<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        comparison: Option<Comparison<'a>>,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let extra = self.menu.is_some()
            || self.name_popover.is_some()
            || self.signature_dialog.is_some()
            || self.customizing.is_some()
            || self.markup_customizing.is_some()
            || self.note_color_strip.is_some()
            || self.context_open();
        self.shell.view_suppressed(extra, || {
            self.view_with_inner(side, strip, comparison, companion)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        mut side: Option<Element<'a, Message>>,
        mut strip: Option<Element<'a, Message>>,
        comparison: Option<Comparison<'a>>,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        self.tab_row.set(strip.is_some());
        let name = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let body: Element<'_, Message> = match &self.state {
            State::Opening(_) => {
                component::empty_state(Icon::Draft, crate::fl!("pdf-opening"), name)
            }
            State::Failed(error) => {
                component::empty_state(Icon::Error, crate::fl!("pdf-open-failed"), error.as_str())
            }
            State::Locked {
                password, wrong, ..
            } => self.password_view(name, password, *wrong),
            State::Ready(viewer) if self.slideshow.is_some() => iced::widget::stack![
                self.canvas(viewer, Some(Color::BLACK)),
                self.laser_overlay(),
            ]
            .width(Fill)
            .height(Fill)
            .into(),
            State::Ready(viewer) => {
                // Hidden parts leave an empty slot, so the canvas keeps its
                // place in the widget tree, and with it the scroll position.
                let (sidebar, handle_overlay): (
                    Option<Element<'_, Message>>,
                    Element<'_, Message>,
                ) = match self.sidebar {
                    Some(sidebar) => {
                        let panel = ui::reading::frame::sidebar(
                            self.sidebar_view(viewer, sidebar),
                            self.sidebar_width.value,
                        );
                        let straddle_x = (self.sidebar_width.value - 4.0).max(0.0);
                        let handle = container(resize::handle(Message::SidebarResized))
                            .padding(iced::Padding::default().left(straddle_x))
                            .width(Fill)
                            .height(Fill);
                        (Some(panel), handle.into())
                    }
                    None => (None, space().into()),
                };
                // Each comes and goes in a place of its own, and the page
                // moves over with it: see `panels_around`.
                let sidebar = ui::reading::frame::left_panel(sidebar);
                let markup = self.markup_bar.then(|| self.markup_toolbar(viewer));
                let markup = markup.map(|bar| self.markup_toolbar_context(bar));
                // The Inspector sits under the reading bar, beside the page,
                // as the left sidebar does, so the bar keeps its full width.
                let inspector = ui::reading::frame::right_panel(
                    self.inspector
                        .as_ref()
                        .map(|metadata| self.inspector_view(viewer, metadata.as_ref())),
                );
                // The Assistant goes there too, after the Inspector, as it
                // does under the Markdown and Photo bars.
                let has_side = side.is_some();
                let assistant = ui::reading::frame::right_panel(side.take());
                let bars: Element<'_, Message> = {
                    let has_tabs = strip.is_some();
                    let floating_top = has_tabs && component::floating_bars_enabled();
                    // Keep the page at its exact scroll position. The unified
                    // customizer covers the tab strip and page below this row.
                    let top = iced::widget::column![
                        self.toolbar_context(self.toolbar(viewer)),
                        strip.take().unwrap_or_else(|| space().into()),
                    ];
                    let (top, floating): (Element<'_, Message>, Element<'_, Message>) =
                        if floating_top {
                            let floating = if self.bars_shown() {
                                ui::enter::enter(top, ui::enter::From::Offset(0.0, -1.0)).into()
                            } else {
                                space().into()
                            };
                            (space().into(), floating)
                        } else {
                            (top.into(), space().into())
                        };
                    let secondary_strip = ui::reading::frame::top_strip(markup);
                    let peer = comparison.as_ref().map(|c| c.peer);
                    let primary_pane = iced::widget::stack![
                        self.canvas_beside(
                            viewer,
                            None,
                            peer,
                            self.laser_on_page(),
                            self.panels_around(has_side)
                        ),
                        if has_tabs {
                            space().into()
                        } else {
                            self.scrolled_edge(viewer)
                        },
                    ]
                    .width(Fill)
                    .height(Fill);
                    let split_area: Element<'_, Message> = if let Some(pair) = comparison {
                        pair.view(self, primary_pane.into())
                    } else if let Some(split) = self.split_viewer.as_deref() {
                        let (first, second) = self
                            .reading
                            .pane
                            .order(primary_pane.into(), self.split_canvas_pane(split));
                        ui::reading::split::panes(
                            first,
                            second,
                            self.split_orientation,
                            self.split_ratio,
                            None,
                            Message::SplitResized,
                        )
                    } else {
                        primary_pane.into()
                    };
                    let reading_viewport: Element<'_, Message> =
                        iced::widget::stack![split_area, self.page_laser_overlay(peer),]
                            .width(Fill)
                            .height(Fill)
                            .into();
                    // The page canvas hides the pointer for the Laser; over
                    // a scroll bar it shows.
                    let reading_viewport = laser::veil(
                        reading_viewport,
                        false,
                        self.laser_bars(peer),
                        &self.laser,
                        None,
                    );
                    let reading_viewport = ui::reading::frame::with_companion(
                        reading_viewport,
                        companion,
                        Message::Side,
                    );
                    let content_and_markup = iced::widget::stack![
                        iced::widget::column![
                            secondary_strip,
                            container(iced::widget::stack![
                                iced::widget::row![
                                    sidebar,
                                    self.folder.frame(reading_viewport, Message::Side),
                                    inspector,
                                    assistant
                                ],
                                handle_overlay,
                            ])
                            .height(Fill)
                            .width(Fill)
                            .style(ui::reading::paper),
                        ],
                        space(),
                    ]
                    .width(Fill)
                    .height(Fill);
                    iced::widget::stack![
                        iced::widget::column![top, content_and_markup],
                        floating,
                        self.arrange_layer(viewer)
                    ]
                    .into()
                };
                // Panels on the right run the window's whole height. Last, so
                // opening one leaves the canvas where it is in the widget tree.
                let mut window = iced::widget::row![bars].height(Fill);
                if let Some(side) = side.take() {
                    window = window.push(side);
                }
                window.into()
            }
        };
        let body = if matches!(self.state, State::Ready(_)) {
            body
        } else {
            self.folder.frame(body, Message::Side)
        };
        let body = if !self.fullscreen && !matches!(self.state, State::Ready(_)) {
            let title = container(self.reading_title_surface())
                .width(Fill)
                .height(self.reading_bar_height())
                .style(ui::reading::paper);
            iced::widget::column![title, strip.take().unwrap_or_else(|| space().into()), body,]
                .into()
        } else {
            body
        };
        let body = if self.slideshow.is_none()
            && let Some(strip) = strip
        {
            iced::widget::column![strip, body].into()
        } else {
            body
        };
        let body = container(body)
            .width(Fill)
            .height(Fill)
            .style(style::surface);
        // The right-click menu opens over the whole window, at the click.
        let body = self.with_context_menu(body.into());
        // Stacks take their size from the first layer.
        use ui::reading::frame;
        // Layers over the document are always in the tree, empty when not
        // shown, so opening one keeps the scroll position underneath.
        let notice: Element<'_, Message> = match self.shown_notice() {
            Some(notice) => component::snackbar_above_bar(
                frame::full_layer(),
                notice,
                Message::DismissNotice,
                self.markup_bar,
            ),
            None => space().into(),
        };
        let dialog = if self.unsaved_prompt {
            Some(self.unsaved_dialog(frame::full_layer()))
        } else if self.signature_dialog.is_some() {
            Some(self.signature_dialog_view(frame::full_layer()))
        } else if self.redact_confirm.is_some() {
            Some(self.redact_dialog(frame::full_layer()))
        } else if self.export_dialog.is_some() {
            Some(self.export_dialog_view(frame::full_layer()))
        } else {
            if self.tips {
                return iced::widget::stack![
                    body,
                    notice,
                    frame::dialog_slot(Some(self.tips_view(frame::full_layer())))
                ]
                .into();
            }
            None
        };
        let ghost = if dialog.is_none() {
            self.thumbnail_ghost()
        } else {
            None
        };
        let note_drag = dialog.is_none().then(|| self.note_drag_layer()).flatten();
        let stack = iced::widget::stack![body, notice, frame::dialog_slot(dialog)];
        if let Some(ghost) = ghost.or(note_drag) {
            stack.push(ghost).into()
        } else {
            stack.into()
        }
    }

    fn password_view<'a>(
        &'a self,
        name: String,
        password: &'a str,
        wrong: bool,
    ) -> Element<'a, Message> {
        let mut content = column![
            icon::icon(Icon::Lock, 48).style(style::on_surface_variant),
            ui::styled(
                crate::fl!("pdf-password-protected", name = name),
                Type::TitleLarge
            ),
            container(component::text_field(
                crate::i18n::lasting(crate::fl!("pdf-password")),
                password,
                Backdrop::Surface,
                |input| input
                    .secure(true)
                    .on_input(Message::PasswordChanged)
                    .on_submit(Message::SubmitPassword),
            ))
            .width(320),
        ]
        .spacing(16)
        .align_x(Center);
        if wrong {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("pdf-password-wrong"), Type::BodyMedium)
                    .style(style::error_text),
            ));
        }
        content = content.push(
            ui::button(Kind::Filled, crate::fl!("pdf-unlock")).on_press(Message::SubmitPassword),
        );
        container(content).center(Fill).into()
    }

    fn split_canvas_pane<'a>(&'a self, split: &'a PdfViewer) -> Element<'a, Message> {
        let mut canvas =
            PageCanvas::new(split, Message::SplitViewer, true).laser_active(self.laser_on_page());
        canvas.on_context = Some(|x, y| Message::SplitImageContext { x, y });
        canvas.wheel_speed = self.reading.reference().wheel_speed();
        let scrollbar = component::thin_scrollbar();
        let scroll = self
            .reading
            .reference()
            .configure(scrollable(canvas), Message::Reading)
            .stretch(true)
            .split_page(true)
            .id(self.split_canvas_id.clone())
            .initial_offset(scrollable::AbsoluteOffset {
                x: split.view.x,
                y: split.view.y,
            })
            .direction(Direction::Both {
                vertical: reading_scroll::Kind::Page.native(),
                horizontal: scrollbar,
            })
            .style(paper_page_scrollbar)
            .width(Fill)
            .height(Fill);
        let (scroll, input) = track_pdf_scroll(scroll, Message::SplitViewer);
        let scroll = observe_scroll_input(scroll.into(), input);
        let scroll = laser::note_bars(scroll, laser::READING, &self.split_bars);
        ui::probe::probe(scroll, &self.split_canvas_bounds)
    }

    pub(super) fn canvas<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
    ) -> Element<'a, Message> {
        self.canvas_with_peer(viewer, backdrop, None, self.laser_on_page())
    }

    /// Which panels and rows stand around the pages. When one comes or goes
    /// the pages move over with it. Beside a second pane they do not: its
    /// divider is where it is at once.
    fn panels_around(&self, side: bool) -> u8 {
        if self.reading.comparison.is_some() || self.split_view_active() {
            return 0;
        }
        u8::from(self.sidebar.is_some())
            | u8::from(self.inspector.is_some()) << 1
            | u8::from(self.markup_bar) << 2
            | u8::from(side) << 3
    }

    pub(super) fn canvas_with_peer<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
        peer: Option<&'a PdfWindow>,
        laser_active: bool,
    ) -> Element<'a, Message> {
        self.canvas_beside(viewer, backdrop, peer, laser_active, 0)
    }

    fn canvas_beside<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        backdrop: Option<Color>,
        _peer: Option<&'a PdfWindow>,
        laser_active: bool,
        panels: u8,
    ) -> Element<'a, Message> {
        let mut canvas = PageCanvas::new(viewer, Message::Viewer, !self.image_mode)
            .panels(panels)
            .laser_active(laser_active);
        if !self.image_mode {
            canvas.on_context = Some(|x, y| Message::ContextMenu { x, y });
            canvas.pinch_peer = _peer.map(|p| &p.canvas_bounds);
        }
        canvas.wheel_speed = self.reading.wheel_speed();
        if let Some(color) = backdrop {
            canvas = canvas.backdrop(color);
        }
        // Boxes over the page are placed from the unstretched offset, so the
        // page holds still while one is open.
        let editors = self.page_editors(viewer);
        let over_page = editors.is_some() || self.selection_pill_visible();
        let scroll = self
            .reading
            .configure(scrollable(canvas), Message::Reading)
            .stretch(!over_page)
            .id(self.canvas_id.clone())
            // Prime a split or an explicit handoff before its first
            // viewport report. Full-screen title changes must still use
            // the eligibility checks in place_to_keep. Copying arbitrary
            // stale offsets there can leave no paper under a page command.
            .initial_offset(
                if viewer.place_to_restore.is_some()
                    || self.reading.comparison.is_some()
                    || self.split_view_active()
                {
                    scrollable::AbsoluteOffset {
                        x: viewer.view.x,
                        y: viewer.view.y,
                    }
                } else {
                    scrollable::AbsoluteOffset::default()
                },
            )
            .direction(if backdrop.is_some() {
                Direction::Both {
                    vertical: Scrollbar::hidden(),
                    horizontal: Scrollbar::hidden(),
                }
            } else {
                Direction::Both {
                    vertical: reading_scroll::Kind::Page.native(),
                    horizontal: component::thin_scrollbar(),
                }
            })
            // A photo keeps its own backdrop under the markup.
            .style(if backdrop.is_some() || self.image_mode {
                reading_scroll::style
            } else {
                paper_page_scrollbar
            })
            .width(Fill)
            .height(Fill);
        let (scroll, from_input) = if self.image_mode {
            (
                scroll.grab_pan(),
                std::rc::Rc::new(std::cell::Cell::new(false)),
            )
        } else {
            track_pdf_scroll(scroll, Message::Viewer)
        };
        // The one scroller whose place full screen may keep.
        let scroll = ui::renew::Carried::new(
            scroll.split_page(self.active_split().is_some() && backdrop.is_none()),
        );
        if backdrop.is_some() {
            return scroll.into();
        }
        let scroll = if self.active_split().is_none() {
            reading_scroll::decorate(scroll, reading_scroll::Kind::Page)
        } else {
            scroll.into()
        };
        let scroll = laser::note_bars(scroll, laser::READING, &self.main_bars);
        let scroll = observe_scroll_input(scroll, from_input);
        let scroll = ui::probe::probe(scroll, &self.canvas_bounds);
        if !self.image_mode
            && let Some(editor) = editors
        {
            let gestures = ui::reading::context_menu::capture(self.modifiers, move |_, at| {
                let x = at.x + viewer.view.x;
                let y = at.y + viewer.view.y;
                viewer
                    .layout
                    .hit(x, y)
                    .map(|_| Message::ContextMenu { x, y })
            });
            if let Some(overlay) = self.drop_overlay() {
                return iced::widget::stack![
                    scroll,
                    page_editor::hand_aware(editor, viewer),
                    gestures,
                    overlay
                ]
                .into();
            }
            return iced::widget::stack![scroll, page_editor::hand_aware(editor, viewer), gestures]
                .into();
        }
        let editors = editors.unwrap_or_else(|| space().into());
        if let Some(overlay) = self.drop_overlay() {
            return iced::widget::stack![scroll, editors, overlay].into();
        }
        if let Some(pill) = self.selection_pill_overlay(viewer) {
            return iced::widget::stack![scroll, editors, pill].into();
        }
        iced::widget::stack![scroll, editors].into()
    }
}

fn paper_page_scrollbar(theme: &iced::Theme, status: scrollable::Status) -> scrollable::Style {
    scrollable::Style {
        container: ui::reading::paper(theme),
        ..reading_scroll::style(theme, status)
    }
}

fn track_pdf_scroll<'a>(
    scroll: iced::widget::Scrollable<'a, Message>,
    wrap: fn(PdfMessage) -> Message,
) -> (
    iced::widget::Scrollable<'a, Message>,
    std::rc::Rc<std::cell::Cell<bool>>,
) {
    let from_input = std::rc::Rc::new(std::cell::Cell::new(false));
    let flag = std::rc::Rc::clone(&from_input);
    let scroll = scroll.grab_pan().on_scroll(move |viewport| {
        let offset = viewport.absolute_offset();
        let bounds = viewport.bounds();
        let view = Area {
            x: offset.x,
            y: offset.y,
            width: bounds.width,
            height: bounds.height,
        };
        wrap(
            if (flag.get() || viewport.hand_pan()) && viewport.direct_gesture().is_none() {
                PdfMessage::UserViewChanged(view)
            } else {
                PdfMessage::ViewChanged(view)
            },
        )
    });
    (scroll, from_input)
}

fn observe_scroll_input<'a>(
    scroll: Element<'a, Message>,
    from_input: std::rc::Rc<std::cell::Cell<bool>>,
) -> Element<'a, Message> {
    // Viewport reports also accompany layout and scroll-to operations.
    // Only reports emitted while handling direct scroll input are user moves.
    ui::bound::Bound::new((), scroll)
        .observe(move |event, _, _| {
            from_input.set(matches!(
                event,
                iced::Event::Mouse(_) | iced::Event::Touch(_)
            ));
            None
        })
        .into()
}
