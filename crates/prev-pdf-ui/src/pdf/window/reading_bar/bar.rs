use super::*;

impl PdfWindow {
    pub(super) fn bar_message(&self, viewer: &PdfViewer, glyph: Glyph) -> Option<Message> {
        Some(match glyph {
            Glyph::Sidebar => Message::ShowSidebar(if self.sidebar.is_some() {
                None
            } else {
                Some(Sidebar::Thumbnails)
            }),
            Glyph::Back => {
                return viewer
                    .can_go_back()
                    .then_some(Message::Viewer(PdfMessage::Back));
            }
            Glyph::Forward => {
                return viewer
                    .can_go_forward()
                    .then_some(Message::Viewer(PdfMessage::Forward));
            }
            Glyph::Width => Message::Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            Glyph::Page => Message::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
            Glyph::Rotate => Message::PageAction(PageAction::RotateRight),
            Glyph::Pen => Message::ToggleMarkupBar,
            Glyph::Info => Message::ToggleInspector,
            Glyph::Share => return self.share_available().then_some(Message::ShowShareMenu),
            Glyph::Assistant => Message::OpenReadingAssistant,
            Glyph::More => {
                Message::Overflow((self.overflow != Some(Bar::Main)).then_some(Bar::Main))
            }
            Glyph::OneColumn => Message::ModeSelected(ModeChoice(ViewMode::Continuous)),
            Glyph::Split if self.active_split().is_some() => {
                Message::Reading(controls::Control::SplitOptions(true))
            }
            Glyph::Split => Message::ToggleSplitView,
            Glyph::TwoPages => Message::ModeSelected(ModeChoice(ViewMode::TwoPages)),
            Glyph::Bookmark | Glyph::Bookmarked => Message::ReadingShortcut(Action::ToggleBookmark),
            Glyph::AddNote => Message::ReadingAddNoteButton,
            Glyph::Undo => {
                return self
                    .undo_state()
                    .undo
                    .map(|_| Message::ReadingShortcut(Action::Undo));
            }
            Glyph::Redo => {
                return self
                    .undo_state()
                    .redo
                    .map(|_| Message::ReadingShortcut(Action::Redo));
            }
            Glyph::Select => Message::Edit(EditMessage::SetTool(crate::pdf::markup::Tool::Select)),
            Glyph::Hand => Message::ChooseReadingHand,
            Glyph::ZoomOut => Message::ReadingShortcut(Action::ZoomOut),
            Glyph::ZoomIn => Message::ReadingShortcut(Action::ZoomIn),
            Glyph::RotateLeft => Message::PageAction(PageAction::RotateLeft),
            Glyph::Laser => {
                return Some(Message::Laser(super::super::laser::Event::Button));
            }
            Glyph::Search | Glyph::SearchTool | Glyph::ClearSearch => return None,
        })
    }

    /// Full screen keeps the window's larger controls, so entering it
    /// does not change their size.
    pub(super) fn bar_scale(&self) -> BarScale {
        if self.image_mode {
            BarScale::Standard
        } else {
            BarScale::Windowed
        }
    }

    pub(in crate::pdf::window) fn reading_bar_height(&self) -> f32 {
        match self.bar_scale() {
            BarScale::Standard => 46.,
            BarScale::Windowed => crate::title_bar_macos::PDF_BAR_HEIGHT,
        }
    }

    pub(super) fn reading_tip(&self, viewer: &PdfViewer, glyph: Glyph) -> String {
        match glyph {
            Glyph::Split => bar::split::tip(self.active_split().is_some()),
            Glyph::Undo => named(self.undo_state().title(false), Some(Action::Undo)),
            Glyph::Redo => named(self.undo_state().title(true), Some(Action::Redo)),
            Glyph::Laser if self.laser.active => crate::fl!("laser-options"),
            Glyph::AddNote if viewer.edit.tool == crate::pdf::markup::Tool::Note => {
                crate::fl!("reading-note-stop")
            }
            _ => tip(glyph),
        }
    }

    fn reading_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        glyph: Glyph,
        gap: f32,
    ) -> Element<'a, Message> {
        let control = bar::glyph_button_with_tail(
            glyph,
            self.reading_tip(viewer, glyph),
            self.bar_message(viewer, glyph),
            self.glyph_active(viewer, glyph),
            gap,
            0.,
            self.bar_scale(),
            false,
        );
        if glyph == Glyph::Split && self.active_split().is_some() {
            return self
                .reading
                .split_options_card(control, Message::Reading, || {
                    self.reading_panel(viewer, Panel::Split)
                });
        }
        self.with_laser_options(control, glyph, false)
    }

    fn with_laser_options<'a>(
        &'a self,
        control: Element<'a, Message>,
        glyph: Glyph,
        strip: bool,
    ) -> Element<'a, Message> {
        if glyph != Glyph::Laser {
            return control;
        }
        ui::popover::popover(
            control,
            (self.laser.options_open && self.strip_laser_options == strip).then(|| {
                container(super::super::laser::options_card(&self.laser).map(Message::Laser))
                    .padding([0, 8])
                    .into()
            }),
            Message::Laser(super::super::laser::Event::CloseOptions),
        )
    }

    pub(super) fn glyph_active(&self, viewer: &PdfViewer, glyph: Glyph) -> bool {
        Self::reading_active(viewer, glyph)
            || match glyph {
                Glyph::Split => self.active_split().is_some(),
                Glyph::Sidebar => self.sidebar.is_some(),
                Glyph::AddNote => viewer.edit.tool == crate::pdf::markup::Tool::Note,
                Glyph::Pen => self.markup_bar,
                Glyph::Laser => self.laser.active,
                Glyph::Info => self.inspector.is_some(),
                Glyph::Assistant => self.assistant_shown,
                Glyph::More => self.overflow == Some(Bar::Main),
                _ => false,
            }
    }

    pub(super) fn reading_active(viewer: &PdfViewer, glyph: Glyph) -> bool {
        (glyph == Glyph::Width && viewer.fit == Fit::Width)
            || (glyph == Glyph::Page && viewer.fit == Fit::Page)
            || (glyph == Glyph::OneColumn && viewer.mode == ViewMode::Continuous)
            || (glyph == Glyph::TwoPages && viewer.mode == ViewMode::TwoPages)
            || glyph == Glyph::Bookmarked
            || (viewer.edit.tool == crate::pdf::markup::Tool::Select
                && match glyph {
                    Glyph::Select => !viewer.hand_active(),
                    Glyph::Hand => viewer.hand_active(),
                    _ => false,
                })
    }
    pub(in crate::pdf::window) fn toolbar<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        let suppress = ui::component::tooltips_suppressed();
        container(iced::widget::responsive(move |size| {
            ui::component::with_tooltips_suppressed(suppress, || {
                self.toolbar_at(viewer, size.width)
            })
        }))
        .width(Fill)
        .height(self.reading_bar_height())
        .align_y(Center)
        .style(bar::paper)
        .into()
    }
    fn heading_widths(&self, viewer: &PdfViewer, name: &str, page: &str) -> (f32, f32) {
        let current = self.page_input.as_deref().unwrap_or(page);
        let scale = self.bar_scale();
        let title_floor = PageLine::new(
            &crate::fl!("reading-page"),
            current,
            &crate::fl!("pdf-page-of", count = viewer.page_count()),
            scale,
        )
        .width
        .ceil();
        (
            name_width(name, name_size(scale)).ceil().max(title_floor),
            title_floor,
        )
    }

    fn bar_room(&self, viewer: &PdfViewer, width: f32, name: &str, page: &str) -> BarRoom {
        let (natural, floor) = self.heading_widths(viewer, name, page);
        BarRoom::new(width, self.fullscreen, self.bar_scale(), natural, floor)
    }

    pub(super) fn arrangement_fit(&self, viewer: &PdfViewer, width: f32) -> Option<OrdinaryBar> {
        self.arrangement(viewer, width, &self.reading_bar)
    }

    pub(super) fn arrangement_full_fit(
        &self,
        viewer: &PdfViewer,
        width: f32,
    ) -> Option<OrdinaryBar> {
        self.arrangement(viewer, width, &self.full_screen_bar)
    }

    fn arrangement<const WIDE: bool>(
        &self,
        viewer: &PdfViewer,
        width: f32,
        saved: &BarLayout<WIDE>,
    ) -> Option<OrdinaryBar> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let room = self.bar_room(viewer, width, &name, &page);
        if WIDE != (!self.image_mode && room.can_expand()) {
            return None;
        }
        self.fit_bar(viewer, room, &name, &page, &mut saved.clone(), true)
    }

    fn progressive_tools(&self, arranged: bool) -> bool {
        !arranged
            && !self.image_mode
            && self.reading_bar.is_standard()
            && (!self.fullscreen || self.full_screen_bar.is_standard())
    }

    /// The rendered controls and Customize's drop targets share the same fit.
    fn fit_bar<const WIDE: bool>(
        &self,
        viewer: &PdfViewer,
        room: BarRoom,
        name: &str,
        page: &str,
        layout: &mut BarLayout<WIDE>,
        arranged: bool,
    ) -> Option<OrdinaryBar> {
        let mut keep = Vec::new();
        if !arranged {
            let note = viewer.edit.tool == crate::pdf::markup::Tool::Note;
            let extra_note = !WIDE
                && self.fullscreen
                && !self.image_mode
                && layout.location(Item::AddNote).is_none();
            if !self.image_mode
                && (extra_note || (note && !self.markup_bar))
                && layout.location(Item::AddNote).is_none()
            {
                if WIDE {
                    let at = layout
                        .middle
                        .iter()
                        .position(|&i| i == Item::Undo)
                        .unwrap_or(layout.middle.len());
                    layout.middle.insert(at, Item::AddNote);
                } else {
                    layout.left.push(Item::AddNote);
                }
            }
            if note || extra_note {
                keep.push(Item::AddNote);
            }
            if self.laser.active {
                if !self.image_mode
                    && layout.location(Item::Laser).is_none()
                    && !self.visible_on_strip(Item::Laser.on_strip(), room.width)
                {
                    fullscreen::insert_right_before_mark_up(layout, Item::Laser);
                }
                keep.push(Item::Laser);
            }
            if self.active_split().is_some() {
                if layout.location(Item::Split).is_none() {
                    layout.left.insert(0, Item::Split);
                }
                keep.push(Item::Split);
            }
        }
        let ink = |width| {
            let heading = self.heading_ink(viewer, name, page, width);
            (heading.left, heading.right)
        };
        let search = (!arranged && !viewer.search.query.is_empty())
            .then(|| SearchSizes::searching(room.scale));
        if WIDE {
            return OrdinaryBar::expanded(room, layout, &keep, search, ink);
        }
        let zoom = !arranged
            && !self.image_mode
            && layout.location(Item::ZoomOut).is_none()
            && layout.location(Item::ZoomIn).is_none();
        let fit = progressive_fit(layout, self.progressive_tools(arranged), |trial| {
            OrdinaryBar::fit_with_priority(room, trial, &keep, zoom, search)
        });
        let start = fit.name_start(layout, room.scale);
        let heading = ink(fit.title_width);
        Some(fit.even(heading, start))
    }

    /// Where the heading's ink sits in its box: the shown (perhaps shortened)
    /// name over the page line.
    fn heading_ink(
        &self,
        viewer: &PdfViewer,
        name: &str,
        page: &str,
        title_width: f32,
    ) -> bar::HeadingInk {
        let scale = self.bar_scale();
        let size = name_size(scale);
        let shown = fit_text(name, size, title_width);
        let current = self.page_input.as_deref().unwrap_or(page);
        let line = PageLine::new(
            &crate::fl!("reading-page"),
            current,
            &crate::fl!("pdf-page-of", count = viewer.page_count()),
            scale,
        );
        let name_ink = ink(&shown, size, semibold()).unwrap_or((0., 0.));
        bar::HeadingInk::new(name_ink, size, Some(line.ink), page_size(scale))
    }

    pub(super) fn ordinary_glyph(&self, viewer: &PdfViewer, item: Item) -> Glyph {
        if item == Item::Bookmark && self.bookmarks().iter().any(|b| b.page == viewer.current) {
            Glyph::Bookmarked
        } else {
            item.glyph()
        }
    }

    fn placed_tool<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        placement: customize::Placement,
        arranged: Option<&Customizing>,
        gap: f32,
    ) -> Element<'a, Message> {
        let item = placement.item;
        let width = placement.width;
        if let Some(state) = arranged {
            let selected = state.selected == Some(item) && !state.strip_selected;
            let dragging = state.active_drag().is_some();
            let source = state.active_drag().is_some_and(|drag| {
                drag.item == Some(item) && matches!(drag.source, customize::Source::Bar(..))
            });
            let button = if let Item::Markup(mark) = item {
                let face = markup_ui::capsules::strip_preview(
                    self, mark, viewer, false, true, false, width,
                );
                let tile = container(face)
                    .center_x(width)
                    .center_y(32.)
                    .style(move |theme| {
                        let bg = if source {
                            Color::TRANSPARENT
                        } else {
                            bar::field(theme)
                        };
                        container::Style::default().background(bg).border(
                            iced::border::rounded(8.)
                                .width(if selected { 1.75 } else { 0. })
                                .color(bar::accent(theme)),
                        )
                    });
                bar::hover(
                    iced::widget::mouse_area(tile).interaction(iced::mouse::Interaction::Grab),
                    self.tool_name(item),
                )
            } else {
                bar::arranged_glyph(
                    self.ordinary_glyph(viewer, item),
                    width,
                    0.,
                    self.bar_scale(),
                    bar::Arrangement::Tool {
                        selected,
                        dragging,
                        source,
                    },
                )
            };
            #[cfg(test)]
            return container(button)
                .id(layout_tests::arranged_tool_id(item))
                .into();
            #[cfg(not(test))]
            return button;
        }
        match item {
            Item::Markup(mark) => self.main_markup_button(viewer, mark, width, false),
            _ => self.reading_button(viewer, self.ordinary_glyph(viewer, item), gap),
        }
    }

    /// A reading command placed on the marking strip uses its normal state,
    /// shortcut and document message, including page-target checks.
    pub(in crate::pdf::window) fn strip_reading_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        item: Item,
        named: bool,
        width: f32,
        in_more: bool,
    ) -> Element<'a, Message> {
        let glyph = self.ordinary_glyph(viewer, item);
        let selected = self.glyph_active(viewer, glyph);
        let mut face = iced::widget::Row::new()
            .spacing(4)
            .align_y(Center)
            .push(glyph.image());
        if named {
            face = face.push(label(item.label()).size(11.).wrapping(text::Wrapping::None));
        }
        let action = match glyph {
            Glyph::Laser if in_more => Some(Message::Laser(super::super::laser::Event::Toggle)),
            Glyph::Laser => Some(Message::StripLaser),
            Glyph::AddNote if in_more && selected => Some(Message::StopReadingNote),
            _ => self.bar_message(viewer, glyph),
        };
        let control = button(container(face).center_x(Fill).center_y(30.))
            .height(30.)
            .padding([0, 5])
            .width(width)
            .on_press_maybe(action)
            .style(move |theme, status| {
                if in_more {
                    bar::menu_row_style(theme, status, selected)
                } else {
                    bar::choice_style(theme, status, selected)
                }
            });
        let control = bar::hover(
            ui::bound::Bound::new(item, control),
            self.reading_tip(viewer, glyph),
        );
        if in_more {
            control
        } else {
            self.with_laser_options(control, glyph, true)
        }
    }

    /// Cursor and Hand at the start of the marking strip, then a thin rule.
    /// While the strip is being arranged they only hold their place.
    pub(in crate::pdf::window) fn strip_pointers<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        live: bool,
    ) -> Element<'a, Message> {
        let choice = |glyph: Glyph| -> Element<'a, Message> {
            let face = container(glyph.image()).center_x(Fill).center_y(30.);
            if !live {
                return face
                    .width(28.)
                    .style(|theme| container::Style::default().color(bar::ink(theme)))
                    .into();
            }
            let selected = Self::reading_active(viewer, glyph);
            bar::hover(
                button(face)
                    .width(28.)
                    .height(30.)
                    .padding(0)
                    .on_press_maybe(self.bar_message(viewer, glyph))
                    .style(move |theme, status| bar::choice_style(theme, status, selected)),
                tip(glyph),
            )
        };
        let rule = container(bar::rule().width(1.).height(16.)).padding(iced::Padding {
            left: 4.,
            right: 5.,
            ..iced::Padding::ZERO
        });
        iced::widget::row![
            choice(Glyph::Select),
            space().width(2.),
            choice(Glyph::Hand),
            rule
        ]
        .width(super::super::markup_ui::arranging::LEAD)
        .align_y(Center)
        .into()
    }

    pub(in crate::pdf::window) fn toolbar_at<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let page = viewer.page_label(viewer.current);
        let room = self.bar_room(viewer, width, &name, &page);
        if !self.image_mode
            && room.can_expand()
            && let Some(row) =
                self.draw_bar(viewer, room, &name, &page, self.full_screen_bar.clone())
        {
            return row;
        }
        self.draw_bar(viewer, room, &name, &page, self.reading_bar.clone())
            .expect("the compact bar can hide every tool")
    }

    fn draw_bar<'a, const WIDE: bool>(
        &'a self,
        viewer: &'a PdfViewer,
        room: BarRoom,
        name: &str,
        page: &str,
        mut layout: BarLayout<WIDE>,
    ) -> Option<Element<'a, Message>> {
        use crate::pdf::viewer::ReadingPointer;
        let scale = room.scale;
        let target = if WIDE {
            TargetBar::FullScreen
        } else {
            TargetBar::Window
        };
        let arranged = self
            .customizing
            .as_ref()
            .filter(|state| state.target == target);
        let fit = self.fit_bar(viewer, room, name, page, &mut layout, arranged.is_some())?;
        self.expanded_bar_shown.set(WIDE);
        let pointer = &viewer.reading_pointer;
        if WIDE && pointer.get() == ReadingPointer::Hidden {
            pointer.set(ReadingPointer::Select);
        } else if !WIDE && pointer.get() != ReadingPointer::KeyHand {
            pointer.set(ReadingPointer::Hidden);
        }
        let bar_layout = &layout;
        let zones = place_zones(&fit, bar_layout, scale);
        let OrdinaryBar {
            leading,
            trailing,
            gap,
            tail,
            hidden,
            before_zoom,
            zoom,
            left_to_title,
            title_width,
            search_width,
            between,
            after_search,
            compact,
            ..
        } = fit;
        self.search_compact.set(compact);
        if !compact {
            self.search_open.set(false);
        }
        let button = |placement| self.placed_tool(viewer, placement, arranged, gap);
        // Keep saved custom placements intact. On the standard bar the
        // progressive tools share the zoom pair's group before the title.
        let mut leading_tools = zones.left;
        let mut middle = Vec::new();
        if zoom > 0.
            && self.progressive_tools(arranged.is_some())
            && let Some(index) = leading_tools
                .iter()
                .position(|p| matches!(p.item, Item::Bookmark | Item::AddNote))
        {
            middle = leading_tools.split_off(index);
        }
        let buttons =
            iced::widget::Row::with_children(leading_tools.into_iter().map(button)).align_y(Center);
        let mut row = iced::widget::Row::new()
            .align_y(Center)
            .push(iced::widget::opaque(buttons));
        if WIDE {
            let middle = iced::widget::Row::with_children(zones.middle.into_iter().map(button))
                .align_y(Center);
            row = self
                .add_choices(viewer, row, gap, arranged.is_some())
                .push(iced::widget::opaque(middle));
        } else if zoom > 0. {
            // Zoom Out and Zoom In, just before the name.
            let pair = iced::widget::row![
                self.reading_button(viewer, Glyph::ZoomOut, gap),
                self.reading_button(viewer, Glyph::ZoomIn, gap),
            ]
            .extend(middle.into_iter().map(button))
            .align_y(Center);
            row = row
                .push(space().width(before_zoom))
                .push(iced::widget::opaque(pair));
        }
        let mut row = row
            .push(space().width(left_to_title))
            .push(if title_width > 0. {
                self.reading_heading(viewer, name, page, title_width, arranged.is_some())
            } else {
                space().into()
            })
            .push(space().width(between))
            .push(if search_width > 0. {
                iced::widget::opaque(self.reading_search(
                    viewer,
                    search_width,
                    true,
                    arranged.is_some(),
                    StatusAttach::Below,
                ))
            } else if compact {
                // The Search icon sits where Search does, with the
                // same equal spaces beside it.
                if arranged.is_some() {
                    bar::arranged_glyph(
                        Glyph::SearchTool,
                        Glyph::SearchTool.width_at(scale) + gap,
                        0.,
                        scale,
                        bar::Arrangement::Fixed,
                    )
                } else {
                    self.compact_search(viewer, gap)
                }
            } else {
                space().into()
            })
            .push(space().width(after_search));
        // Keep each density's original pointer interception boundaries.
        if WIDE {
            let right = iced::widget::Row::with_children(zones.right.into_iter().map(button))
                .align_y(Center);
            row = row.push(iced::widget::opaque(right));
        } else {
            for placement in zones.right {
                row = row.push(iced::widget::opaque(button(placement)));
            }
        }
        if self.overflow != Some(Bar::Main) || self.is_customizing() {
            self.more_tools.clear();
        }
        let more = if arranged.is_some() {
            bar::arranged_glyph(
                Glyph::More,
                Glyph::More.width_at(scale) + gap + tail,
                tail,
                scale,
                bar::Arrangement::Fixed,
            )
        } else {
            let missing = (self.overflow == Some(Bar::Main)).then(|| {
                let key = MoreBar {
                    width: room.width,
                    fullscreen: self.fullscreen,
                    expanded: WIDE,
                    markup: self.markup_bar,
                };
                self.more_tools.for_bar(key, || {
                    bar_layout
                        .tools()
                        .filter(|item| hidden.contains(item))
                        .chain(
                            BarLayout::<WIDE>::standard()
                                .tools()
                                .filter(|&item| bar_layout.location(item).is_none()),
                        )
                        // The permanent rows and layout control already offer these commands.
                        .filter(|item| {
                            (WIDE || *item != Item::Split)
                                && !matches!(
                                    item,
                                    Item::Undo
                                        | Item::Redo
                                        | Item::RotateLeft
                                        | Item::Bookmark
                                        | Item::OnePage
                                        | Item::TwoPages
                                        | Item::Laser
                                        | Item::AddNote
                                )
                        })
                        .collect()
                })
            });
            self.more_button(viewer, missing, gap, tail, WIDE)
        };
        let controls = container(doc::with_more(row, more))
            .padding(iced::Padding::default().left(leading).right(trailing))
            .height(Fill)
            .align_y(Center);
        Some(iced::widget::stack![self.reading_title_surface(), controls].into())
    }

    fn reading_heading<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        name: &str,
        page: &str,
        title_width: f32,
        inert: bool,
    ) -> Element<'a, Message> {
        let size = name_size(self.bar_scale());
        let shown = fit_text(name, size, title_width);
        let shortened = shown != name;
        let title = label(shown)
            .font(semibold())
            .size(size)
            .shaping(text::Shaping::Advanced)
            .wrapping(text::Wrapping::None)
            .style(|t| text::Style {
                color: Some(bar::title(t)),
            });
        let clickable: Element<'a, Message> = if self.image_mode || inert {
            title.into()
        } else {
            let anchor = bar::title_drag(
                iced::widget::opaque(
                    button(title)
                        .padding(0)
                        .style(|_, _| button::Style::default())
                        .on_press(Message::ToggleNamePopover),
                ),
                (!self.image_mode && !inert && self.name_popover.is_none())
                    .then_some(Message::DragDocumentTitle),
            );
            let dismissible = !self.rename_in_progress();
            let panel = self.name_popover.as_ref().map(|popover| {
                self.folder.menu(
                    popover.wrapped_panel(
                        &self.path,
                        self.name_popover_id.clone(),
                        Message::NamePopoverAction,
                        Message::RenameSubmitted,
                        Message::CloseNamePopover,
                        Message::RevealInFinder,
                    ),
                    Message::Side,
                )
            });
            bar::rename::anchor_popover(
                anchor,
                panel,
                self.reading_bar_height(),
                dismissible,
                Message::CloseNamePopover,
                None,
            )
        };
        let clickable = if shortened && !inert && self.name_popover.is_none() {
            let page_height = bar::line_metrics(page_size(self.bar_scale()), ui::font::TEXT).height;
            bar::title_hover(clickable, name.to_owned(), page_height)
        } else {
            clickable
        };
        let heading = iced::widget::column![clickable, self.page_subtitle(viewer, page, inert)]
            .align_x(iced::Left);
        let heading: Element<'_, Message> = if self.image_mode || inert {
            heading.into()
        } else {
            bar::title_tile(
                heading.into(),
                self.name_popover.is_some(),
                self.bar_scale(),
                self.heading_ink(viewer, name, page, title_width),
            )
        };
        container(ui::drag_region::no_drag(heading))
            .width(title_width.max(0.))
            .into()
    }

    pub(in crate::pdf::window) fn reading_title_surface(&self) -> Element<'_, Message> {
        doc::drag_surface(
            (!self.fullscreen && self.customizing.is_none()).then_some(Message::ReadingBarPressed),
        )
    }

    fn page_subtitle<'a>(
        &'a self,
        viewer: &PdfViewer,
        page: &str,
        inert: bool,
    ) -> Element<'a, Message> {
        let current = self.page_input.as_deref().unwrap_or(page);
        let scale = self.bar_scale();
        let (before, after) = (
            crate::fl!("reading-page"),
            crate::fl!("pdf-page-of", count = viewer.page_count()),
        );
        let line = PageLine::new(&before, current, &after, scale);
        let small = |s| {
            label(s)
                .size(page_size(scale))
                .wrapping(text::Wrapping::None)
                .style(|t| text::Style {
                    color: Some(bar::paper_hint(t)),
                })
        };
        let focused = self.page_input.is_some();
        let number = text_input("", current)
            .size(page_size(scale))
            .padding(0)
            .width(line.number_width)
            .id(self.page_input_id.clone())
            .style(move |t, s| {
                let mut style = bar::search_input_style(t, s);
                let active = focused || matches!(s, text_input::Status::Focused { .. });
                style.value = if active {
                    bar::title(t)
                } else {
                    bar::paper_hint(t)
                };
                style.selection = bar::selection_fill(t);
                style
            });
        // "of" is placed by its ink, so it may sit over the editable
        // number's spare cursor room; text does not take presses.
        let number = if inert {
            page_field::display(number)
        } else {
            page_field::leaving(
                number
                    .on_input(Message::PageInputChanged)
                    .on_submit(Message::PageInputSubmitted),
                Message::PageInputLeft,
                Some(Message::PageInputFocused),
            )
        };
        let number = if inert {
            number
        } else {
            bar::page_input_pill(number, focused, line.pill_left, line.pill_right)
        };
        let focus = |label| -> Element<'_, Message> {
            if inert {
                small(label).into()
            } else {
                iced::widget::mouse_area(small(label))
                    .on_press(Message::PageInputFocused)
                    .interaction(iced::mouse::Interaction::Text)
                    .into()
            }
        };
        let line = iced::widget::stack![
            iced::widget::row![focus(before), space().width(line.gap_before), number]
                .align_y(Center),
            iced::widget::row![space().width(line.after_x), focus(after)].align_y(Center),
        ]
        .width(line.width);
        if inert {
            line.into()
        } else {
            bar::hover(
                iced::widget::mouse_area(line)
                    .on_press(Message::PageInputFocused)
                    .interaction(iced::mouse::Interaction::Text),
                named(crate::fl!("menu-go-to-page"), Some(Action::GoToPage)),
            )
        }
    }
    fn compact_search<'a>(&'a self, viewer: &'a PdfViewer, gap: f32) -> Element<'a, Message> {
        use unicode_segmentation::UnicodeSegmentation;

        let shown = self.search_dropdown_shown();
        let query = viewer.search.query.trim();
        let tip = if shown || query.is_empty() {
            tip(Glyph::SearchTool)
        } else {
            let mut graphemes = query.graphemes(true);
            let mut query: String = graphemes.by_ref().take(40).collect();
            if graphemes.next().is_some() {
                query.push('…');
            }
            crate::fl!(
                "reading-search-active",
                query = query,
                status = search_status(&viewer.search)
            )
        };
        let height = self.reading_bar_height();
        let anchor = container(bar::glyph_button_with_tail(
            Glyph::SearchTool,
            tip,
            Some(Message::SearchDropdown(!shown)),
            shown || !query.is_empty(),
            gap,
            0.,
            self.bar_scale(),
            false,
        ))
        .center_y(height);
        let scale = self.bar_scale();
        let panel = shown.then(|| {
            iced::widget::responsive(move |viewport| {
                let width = (viewport.width - 16.).clamp(12., 356.);
                container(self.reading_search(
                    viewer,
                    width - 12.,
                    true,
                    false,
                    StatusAttach::InPanel,
                ))
                .padding(6)
                .style(move |t| bar::search_drop_surface(t, scale))
                .into()
            })
            .width(Length::Shrink)
            .height(Length::Shrink)
            .into()
        });
        if self.sidebar == Some(Sidebar::Search) || self.tab_row.get() {
            let top = height
                + 4.
                + if self.tab_row.get() {
                    bar::TAB_ROW_HEIGHT
                } else {
                    0.
                };
            let placement = bar::popover::Placement::Search { top };
            let close = Message::SearchDropdown(false);
            if self.sidebar == Some(Sidebar::Search) {
                // A press on a result folds the floating field and still
                // reaches the row. Escape closes the temporary panel too.
                return bar::popover::anchored_popover_escape(
                    anchor,
                    panel,
                    placement,
                    true,
                    Message::FoldFindField,
                    close,
                );
            }
            // Under the tab row, so the shown tab's name and
            // close button stay in sight while a search is open.
            return bar::popover::anchored_popover(anchor, panel, placement, true, close);
        }
        ui::popover::popover(anchor, panel, Message::SearchDropdown(false))
    }

    fn reading_search<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        clear: bool,
        inert: bool,
        attach: StatusAttach,
    ) -> Element<'a, Message> {
        let scale = self.bar_scale();
        let search = &viewer.search;
        let input = text_input(
            crate::i18n::lasting(crate::fl!("pdf-search")),
            &search.query,
        )
        .id(self.search_id.clone())
        .size(scale.points(11.5))
        .padding(0)
        .width(Fill)
        .align_x(ui::dir::input_align(&search.query))
        .style(bar::search_input_style);
        let input = if inert {
            page_field::display(input)
        } else {
            page_field::search(
                input,
                !search.query.is_empty(),
                |q| Message::Viewer(PdfMessage::SearchChanged(q)),
                Some((self.search_focused, Message::SearchFocusChanged)),
                self.search_keys(),
            )
        };
        let searching = !search.query.trim().is_empty();
        let matches = searching && !search.matches.is_empty();
        SearchPillSpec {
            scale,
            input,
            query: &search.query,
            width,
            focused: self.search_focused && !inert,
            inert,
            attach,
            status: searching.then(|| search_status(search)),
            results: (!inert && matches)
                .then_some(Message::ReadingShortcut(Action::ShowAllResults)),
            arrows: matches.then_some([
                Message::Viewer(PdfMessage::PreviousMatch),
                Message::Viewer(PdfMessage::NextMatch),
            ]),
            clear: clear.then_some(Message::ClearSearch),
        }
        .view()
    }
}
