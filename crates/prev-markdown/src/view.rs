//! Compose the reading window, split panes and inspector.
use super::*;
use prev_chrome::page_area::{margin_scale, markdown as margins};

/// Give the scroller a full pane as its minimum height so short pages
/// center inside it and the scroll and pointer coordinates stay pane-relative.
struct Pane<'a>(Element<'a, Message>, &'a laser::InsideBars);

impl iced::advanced::Widget<Message, Theme, iced::Renderer> for Pane<'_> {
    prev_chrome::delegate_widget!(self.0, Message =>
        children, diff, size, size_hint, operate, update, mouse_interaction, overlay
    );

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let Some(shown) = layout.bounds().intersection(viewport) else {
            return;
        };
        laser::place_inside(self.1, shown.position(), || {
            self.0.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                layout,
                cursor,
                viewport,
            );
        });
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.0.as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &limits.min_height(limits.max().height),
        )
    }
}

impl MarkdownWindow {
    pub fn view(&self, theme: &Theme) -> Element<'_, Message> {
        self.view_with(theme, None, None, 1040.)
    }

    pub fn view_with<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        self.view_with_companion(theme, side, strip, width, None)
    }

    pub fn view_with_companion<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let extra = self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.edit.more
            || self.edit_sheet_id().is_some();
        self.shell.view_suppressed(extra, || {
            self.view_with_inner(theme, side, strip, width, companion)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        theme: &Theme,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let inspector_width = self.inspector_width.value.min(width * 0.55);
        let body_width = if self.inspector {
            width - inspector_width
        } else {
            width
        };
        // The alternate paper is scoped to the reading panes. Keep chrome,
        // the source editor, exported pictures and print on the app theme.
        *self.theme.borrow_mut() = Some(theme.clone());
        let page_width = (companion.as_ref()).map_or(body_width, |c| c.primary_width(body_width));
        let canvas = if self.edit.active {
            self.edit_body(theme, page_width)
        } else {
            self.reading_body(theme, body_width, page_width)
        };
        let reading_body = bar::frame::with_companion(canvas, companion, 0, Message::Side);
        let paper = self.paper;
        let reading_body = ui::follow::follow(reading_body, u8::from(self.folder.sidebar_shown()))
            .backdrop(move |theme| crate::paper_style(paper, theme));
        let reading_body = self.folder.frame(reading_body.into(), 0, Message::Side);
        // The page moves over, or down, as these come and go.
        let around = u8::from(self.inspector) << 1
            | u8::from(side.is_some()) << 2
            | u8::from(self.edit.active) << 3
            | u8::from(self.edit.external_change) << 4;
        let mut top_bars = vec![self.toolbar(width, strip.is_some())];
        if let Some(strip) = strip {
            top_bars.push(strip);
        }
        let formatting = self.edit.active.then(|| self.edit_strip(width));
        top_bars.push(bar::frame::top_strip(formatting));
        let changed = (self.edit.external_change).then(|| self.external_change_banner());
        top_bars.push(bar::frame::top_strip(changed));
        let body = self.with_outline(reading_body, body_width, around);
        let inspector = self.inspector.then(|| {
            chrome_style::sheet(
                crate::fl!("markdown-inspector"),
                self.inspector_view(inspector_width),
                inspector_width,
                Message::ToggleInspector,
                Message::InspectorResized,
            )
        });
        let page = bar::frame::compose_window(top_bars, None, body, inspector, side);
        let notice = self.notice.as_deref();
        let page = (self.folder).with_notice(page, notice, Message::DismissNotice, false);
        let tips = self.tips.then(|| self.with_tips(bar::frame::full_layer()));
        let export = self
            .export
            .as_ref()
            .filter(|choice| choice.open)
            .map(|choice| self.export_dialog(bar::frame::full_layer(), choice));
        let question = self.edit_sheet();
        let page = if question.is_some() {
            Element::new(ui::bound::Bound::new((), page).block_keyboard(true))
        } else {
            page
        };
        bar::frame::with_dialog(page, question.or(export).or(tips), None)
    }

    /// The document as it reads, not while it is edited.
    fn reading_body(
        &self,
        theme: &Theme,
        body_width: f32,
        page_width: f32,
    ) -> Element<'_, Message> {
        let paper_theme = (self.paper != PaperMode::Original).then(|| self.paper_theme(theme));
        let page_theme = paper_theme.as_ref().unwrap_or(theme);
        let reading_body: Element<'_, Message> = match &self.error {
            Some(trouble) => container(self.folder.trouble(&self.path, trouble, Message::Side))
                .width(Fill)
                .height(Fill)
                .style(bar::paper)
                .into(),
            None if self.split_active => {
                let width = self.reading_page_width(body_width);
                let (primary, secondary) =
                    if self.split_orientation == prev_store::settings::SplitOrientation::Vertical {
                        let usable = (width - ui::resize::HANDLE_WIDTH).max(0.);
                        self.reading.pane.order(
                            (usable * self.split_ratio).max(220.),
                            (usable * (1. - self.split_ratio)).max(220.),
                        )
                    } else {
                        (width, width)
                    };
                let split_pane = self.split_controls.view(
                    [
                        self.document(page_theme, primary),
                        self.split_document(page_theme, secondary),
                    ],
                    self.reading.pane,
                    self.split_orientation,
                    self.split_ratio,
                    Message::SplitResized,
                    None,
                );
                ui::probe::probe(split_pane, &self.split_viewport_bounds)
            }
            None => self.document(page_theme, page_width),
        };
        let reading_body = ui::probe::probe(reading_body, &self.split_viewport_bounds);
        let reading_body = self.locked_pinch(reading_body);
        let reading_body: Element<'_, Message> = match paper_theme {
            Some(theme) => iced::widget::themer(Some(theme), reading_body).into(),
            None => reading_body,
        };
        let laser_paused = self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.history_menu.is_some()
            || self.export_open();
        self.shell.laser_layer(
            reading_body,
            self.split_active,
            laser_paused,
            self.reading.locks.zoom,
            Message::Laser,
        )
    }

    fn paper_theme(&self, theme: &Theme) -> Theme {
        let seed = ui::Scheme::of(theme).primary;
        if let Some((known, paper)) = self.paper_theme.borrow().as_ref()
            && *known == seed
        {
            return paper.clone();
        }
        let paper = ui::scheme::theme("Reading".into(), seed, true, true);
        self.paper_theme.replace(Some((seed, paper.clone())));
        paper
    }

    fn page_style(&self, theme: &Theme) -> container::Style {
        paper_style(self.paper, theme)
    }
    pub(super) fn follow_split(
        &mut self,
        source: usize,
        viewport: scrollable::Viewport,
    ) -> Task<Message> {
        if !self.split_active || self.edit.active {
            return Task::none();
        }
        let y = viewport.absolute_offset().y;
        let extent = (viewport.content_bounds().height - viewport.bounds().height).max(0.);
        let Some((before, old_extent)) = self.split_positions[source].replace((y, extent)) else {
            return Task::none();
        };
        if before != y && (extent == old_extent || viewport.direct_gesture().is_some()) {
            self.results.reference = source == 1;
        }
        let other = 1 - source;
        let Some((offset, travel)) = self.split_positions[other] else {
            return Task::none();
        };
        if viewport.direct_gesture().is_some()
            || !self.reading.linked.enabled
            || self.reading.locks.vertical
            || extent != old_extent
            || extent <= 0.
        {
            return Task::none();
        }
        let scale = match self.reading.mode {
            prev_store::settings::LinkedScrollMode::EqualDistance => 1.,
            prev_store::settings::LinkedScrollMode::MatchPagePosition => travel / extent,
        };
        let side = if source == 0 {
            self.reading.pane
        } else {
            self.reading.pane.other()
        };
        let target =
            (offset + (y - before) * scale * self.reading.linked.ratio(side)).clamp(0., travel);
        if (target - offset).abs() < 0.001 {
            return Task::none();
        }
        self.split_positions[other] = Some((target, travel));
        let id = if other == 0 {
            &self.scroll_id
        } else {
            &self.split_scroll_id
        };
        operation::scroll_to(id.clone(), scrollable::AbsoluteOffset { x: 0., y: target })
    }

    pub fn drop_area(&self) -> iced::Rectangle {
        self.split_viewport_bounds.get()
    }

    fn locked_pinch<'a>(&'a self, reading_body: Element<'a, Message>) -> Element<'a, Message> {
        ui::bound::Bound::new((), reading_body)
            .observe(move |event, cursor, bounds| {
                // AppKit emits a synthetic Command-wheel only where pinch is
                // armed. Route a locked pinch to the notice, even over Laser.
                if let iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) = event {
                    let zooms = cursor.is_over(bounds) && self.reading.locks.zoom;
                    winit::platform::pinch::set_zooms_at((*position).into(), zooms);
                }
                None
            })
            .into()
    }

    pub fn comparison_canvas(&self, theme: &Theme, width: f32) -> Element<'_, Message> {
        if self.edit.active {
            return self.edit_body(theme, width);
        }
        if let Some(trouble) = &self.error {
            return self.folder.trouble(&self.path, trouble, Message::Side);
        }
        if self.paper == PaperMode::Original {
            return self.locked_pinch(self.document(theme, width));
        }
        let paper = self.paper_theme(theme);
        let page = self.document(&paper, width);
        self.locked_pinch(iced::widget::themer(Some(paper), page).into())
    }

    fn markdown_page_width(&self, available_width: f32, side: f32) -> f32 {
        let available = (available_width - 2. * side).max(160.);
        if self.full_width {
            available
        } else {
            available.min(MAX_WIDTH * self.zoom())
        }
    }

    fn markdown_page<'a>(
        &'a self,
        document: Element<'a, Message>,
        width: f32,
        side: f32,
        centered: bool,
    ) -> Element<'a, Message> {
        let scale = margin_scale(self.zoom());
        let document = self.with_front(document);
        let mut page =
            container(container(document).max_width(width).width(Fill)).padding(Padding {
                top: margins::TOP * scale,
                right: side,
                bottom: self.folder.clearance().max(margins::BOTTOM * scale),
                left: side,
            });
        if centered {
            page = page.center_x(Fill);
        }
        page.into()
    }

    pub(super) fn document(&self, theme: &Theme, viewport_width: f32) -> Element<'_, Message> {
        let side = margins::side(viewport_width, false) * margin_scale(self.zoom());
        let page_width = if self.split_active && !self.edit.active {
            viewport_width
        } else {
            self.reading_page_width(viewport_width)
        };
        let width = self.markdown_page_width(page_width, side);
        self.begin_view();
        let document = self.rendered(theme, &self.query, &self.found, width);
        // Focused reading keeps its column width but sits in the middle of
        // the space beside the contents list, with equal margins left and
        // right; when there is no spare room it starts at `side` as before.
        let page = container(self.markdown_page(document, width, side, true)).center(Fill);
        // While editing, a short note starts at the top, as its source does.
        let page = if self.edit.active {
            page.align_y(iced::alignment::Vertical::Top)
        } else {
            page
        };
        let page = self.clicks(page.into());
        let scroll_view = crate::ui::renew::Carried::new(
            self.reading
                .configure(
                    reading_scroll::scroll(
                        links::pan_surface(page, self.chrome.pan_mode, self.is_command_panning()),
                        reading_scroll::Kind::Page,
                    )
                    .grab_pan(),
                    Message::Reading,
                )
                .stretch(true)
                .device_scale(self.reading.device_scale)
                .split_page(self.active_split().is_some())
                .id(self.scroll_id.clone())
                .initial_offset(scrollable::AbsoluteOffset {
                    x: 0.,
                    y: self.geometry.y,
                })
                .on_scroll(Message::Scrolled)
                .width(Fill)
                .height(Fill),
        );
        let scroll_view: Element<'_, Message> = if self.active_split().is_some() {
            scroll_view.into()
        } else {
            reading_scroll::decorate(scroll_view, reading_scroll::Kind::Page)
        };
        let scroll_view = laser::note_bars(
            Element::new(Pane(scroll_view, &self.laser.inside)),
            laser::READING,
            &self.main_bars,
        );
        let article = container(scroll_view).style(move |t| self.page_style(t));
        let base = self.with_context(article.into());
        // Always keep a stable Stack root so showing/hiding the selection pill
        // never replaces the root widget type or resets Rich text drag state.
        let pill = ui::selection_pill::place_for(self.markdown_pill_overlay(
            page_width,
            column_left(page_width, side, width),
            width,
        ));
        let dark = ui::Scheme::of(theme).dark;
        iced::widget::sensor(iced::widget::stack![base, pill])
            .key(dark)
            .on_show(move |_| Message::RichTheme(dark))
            .into()
    }

    fn split_document(&self, theme: &Theme, pane_width: f32) -> Element<'_, Message> {
        let side = margins::side(pane_width, true) * margin_scale(self.zoom());
        let width = self.markdown_page_width(pane_width, side);
        let document = self.rendered(theme, &self.query, &self.picture_found, width);
        let page = self.markdown_page(document, width, side, false);
        let split_scroll: Element<'_, Message> = self
            .reading
            .reference()
            .configure(
                reading_scroll::scroll(
                    links::pan_surface(
                        container(page).center(Fill),
                        self.chrome.pan_mode,
                        self.is_command_panning(),
                    ),
                    reading_scroll::Kind::Page,
                )
                .grab_pan(),
                Message::Reading,
            )
            .stretch(true)
            .device_scale(self.reading.device_scale)
            .split_page(true)
            .id(self.split_scroll_id.clone())
            .initial_offset(scrollable::AbsoluteOffset {
                x: 0.,
                y: self.split_positions[1].map_or(0., |p| p.0),
            })
            .on_scroll(Message::SplitScrolled)
            .width(Fill)
            .height(Fill)
            .into();
        container(Element::new(Pane(split_scroll, &self.laser.inside)))
            .width(Fill)
            .height(Fill)
            .style(move |t| self.page_style(t))
            .into()
    }

    fn inspector_view(&self, width: f32) -> Element<'_, Message> {
        let (words, lines) = self.counts;
        let document = info::sections_view(vec![(
            crate::fl!("markdown-document"),
            vec![
                (crate::fl!("markdown-words"), words.to_string()),
                (crate::fl!("markdown-lines"), lines.to_string()),
                (
                    crate::fl!("reading-characters"),
                    self.source.chars().count().to_string(),
                ),
                (
                    crate::fl!("reading-headings"),
                    self.items
                        .iter()
                        .filter(|item| matches!(item, markdown::Item::Heading(..)))
                        .count()
                        .to_string(),
                ),
                (
                    crate::fl!("markdown-pictures"),
                    self.images_requested.len().to_string(),
                ),
            ],
        )]);
        iced::widget::column![
            info::file_facts_one_line(crate::fl!("markdown-file"), &self.path, width, Vec::new(),),
            document,
        ]
        .spacing(6)
        .into()
    }
}
