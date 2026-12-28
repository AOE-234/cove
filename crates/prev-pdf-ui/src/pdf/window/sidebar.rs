use super::{column, *};

impl PdfWindow {
    pub(super) fn toggle_inspector(&mut self) -> Task<Message> {
        if self.inspector.take().is_some() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let load = self.load_metadata(viewer);
        self.inspector = Some(None);
        load
    }

    pub(super) fn load_metadata(&self, viewer: &PdfViewer) -> Task<Message> {
        let generation = self.viewer_generation;
        Task::perform(viewer.handle.metadata(), move |result| {
            Message::MetadataLoaded(generation, result.unwrap_or_default())
        })
    }

    /// The document was replaced: an open Inspector asks about the new one.
    pub(super) fn reload_inspector(&mut self) -> Task<Message> {
        if self.inspector.is_none() {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let load = self.load_metadata(viewer);
        self.inspector = Some(None);
        load
    }

    /// Everything about the document: the file, its information entries,
    /// and its pages.
    pub(super) fn inspector_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        metadata: Option<&'a prev_pdf::engine::Metadata>,
    ) -> Element<'a, Message> {
        use crate::info::{self, Fact};
        let fact = |label: String, value: String| -> Fact { (label, value) };
        let mut document = Vec::new();
        if let Some(metadata) = metadata {
            document.extend([
                fact(crate::fl!("pdf-inspector-title"), metadata.title.clone()),
                fact(crate::fl!("pdf-inspector-author"), metadata.author.clone()),
                fact(
                    crate::fl!("pdf-inspector-subject"),
                    metadata.subject.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-keywords"),
                    metadata.keywords.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-created"),
                    info::pdf_date(&metadata.created),
                ),
                fact(
                    crate::fl!("pdf-inspector-modified"),
                    info::pdf_date(&metadata.modified),
                ),
                fact(
                    crate::fl!("pdf-inspector-application"),
                    metadata.creator.clone(),
                ),
                fact(
                    crate::fl!("pdf-inspector-producer"),
                    metadata.producer.clone(),
                ),
                fact(crate::fl!("pdf-inspector-version"), metadata.format.clone()),
                fact(
                    crate::fl!("pdf-inspector-security"),
                    match metadata.encryption.as_str() {
                        "" | "None" => crate::fl!("pdf-inspector-not-encrypted"),
                        other => crate::fl!("pdf-inspector-encrypted", method = other),
                    },
                ),
            ]);
        }
        let count = viewer.page_count();
        let mut pages = vec![fact(
            crate::fl!("pdf-inspector-pages"),
            crate::fl!("pdf-inspector-page-count", count = count),
        )];
        if let Some(size) = viewer.info.page_sizes.get(viewer.current) {
            pages.push(fact(
                crate::fl!("pdf-inspector-page-size"),
                info::page_size(size.width, size.height),
            ));
        }
        let width = self.inspector_width.value;
        let content: Element<'a, Message> = if metadata.is_none() {
            ui::styled(crate::fl!("pdf-loading"), Type::BodyMedium)
                .style(style::on_surface_variant)
                .into()
        } else {
            iced::widget::column![
                info::file_facts_one_line(
                    crate::i18n::lasting(crate::fl!("pdf-inspector-file")),
                    &self.path,
                    width,
                    Vec::new(),
                ),
                info::sections_view(vec![
                    (
                        crate::i18n::lasting(crate::fl!("pdf-inspector-document")),
                        document,
                    ),
                    (
                        crate::i18n::lasting(crate::fl!("pdf-inspector-pages")),
                        pages,
                    ),
                ]),
            ]
            .spacing(6)
            .into()
        };
        ui::reading::document::sheet(
            crate::fl!("pdf-inspector"),
            content,
            width,
            Message::ToggleInspector,
            Message::InspectorResized,
        )
    }

    pub(super) fn sidebar_scroll<'a>(
        &self,
        scroll: iced::widget::Scrollable<'a, Message>,
    ) -> Element<'a, Message> {
        let scroll = match self.sidebar {
            Some(which @ (Sidebar::Contents | Sidebar::Notes | Sidebar::Bookmarks)) => scroll
                .id(self.results.rail.clone())
                .on_scroll(move |vp| Message::RailScrolled(which, vp.absolute_offset().y)),
            _ => scroll,
        };
        if !self.image_mode {
            let scroll = scroll
                .direction(Direction::Vertical(reading_scroll::Kind::Sidebar.native()))
                .style(reading_scroll::style);
            return reading_scroll::decorate(scroll, reading_scroll::Kind::Sidebar);
        }
        scroll.into()
    }

    pub(super) fn sidebar_view<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        sidebar: Sidebar,
    ) -> Element<'a, Message> {
        let tab = |label: &'a str, glyph: Icon, which: Sidebar| component::Tab {
            label,
            icon: Some(glyph),
            selected: sidebar == which,
            on_press: Message::ShowSidebar(Some(which)),
        };
        let tabs = component::tabs(vec![
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-pages")),
                Icon::GridView,
                Sidebar::Thumbnails,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-contents")),
                Icon::Toc,
                Sidebar::Contents,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-notes")),
                Icon::StickyNote,
                Sidebar::Notes,
            ),
            tab(
                crate::i18n::lasting(crate::fl!("pdf-tab-bookmarks")),
                Icon::Bookmarks,
                Sidebar::Bookmarks,
            ),
        ]);
        let list: Element<'a, Message> = match sidebar {
            Sidebar::Search => return self.search_results(viewer),
            Sidebar::Thumbnails => {
                let gap = self.dragging_gap();
                let count = viewer.page_count();
                let width = self.thumbnail_width();
                // Preserve the full scroll range and the exact page positions,
                // including rows with differing aspect ratios.
                let (offset, height) = self.thumbnails_view;
                let mut y = 0.;
                let mut top = 0.;
                let mut bottom = 0.;
                let mut rows = Vec::new();
                for (page, &size) in viewer.info.page_sizes.iter().enumerate() {
                    let h = thumbnail_height(&size, width) + THUMBNAIL_SPACING;
                    if y + h < offset - 200. {
                        top += h;
                    } else if y > offset + height + 200. {
                        bottom += h;
                    } else {
                        let dragged = self.is_dragged(page);
                        let key = (
                            page,
                            width.to_bits(),
                            size.width.to_bits(),
                            size.height.to_bits(),
                            viewer.previews.get(&page).map(|handle| handle.id()),
                            viewer.page_label(page),
                            viewer.paper_mode(),
                            viewer.current == page,
                            (
                                viewer.selected_pages.is_empty(),
                                viewer.selected_pages.contains(&page),
                                viewer.result_highlights.contains(&page),
                            ),
                            dragged,
                            ui::dir::rtl(),
                        );
                        let row = iced::widget::lazy(key, move |_| {
                            thumbnail(viewer, page, size, width, dragged)
                        });
                        // Keep Control-click outside the cached row. It sees
                        // modifier changes even while the row stays mounted.
                        let row = super::super::context_macos::area(
                            row.into(),
                            self.modifiers,
                            ContextTarget::Thumbnail(page),
                        );
                        rows.push(Element::from(row));
                    }
                    y += h;
                }
                let list = column![space().height(top)]
                    .extend(rows)
                    .push(space().width(width).height(bottom + 3.))
                    .spacing(0)
                    .width(Fill)
                    .align_x(Center);
                let list = mouse_area(container(list).width(Fill).padding([0., THUMBNAIL_MARGIN]))
                    .on_move(Message::ThumbnailsMoved);
                let scroll_area: Element<'_, Message> = mouse_area(ui::probe::probe(
                    self.sidebar_scroll(
                        component::scroll(list)
                            .on_scroll(Message::ThumbnailsScrolled)
                            .id(self.thumbnails_id.clone())
                            .height(Fill),
                    ),
                    &self.thumbnails_bounds,
                ))
                .on_move(Message::ThumbnailsViewportMoved)
                .on_exit(Message::ThumbnailsLeft)
                .interaction(if self.reordering_thumbnails() {
                    iced::mouse::Interaction::Grabbing
                } else {
                    iced::mouse::Interaction::None
                })
                .into();
                // Draw the gap without invalidating the cached thumbnail rows.
                let gap_y = gap.map(|g| self.gap_top(g) - self.thumbnails_view.0);
                let drop_indicator = pages_ui::drop_indicator_overlay(gap_y, width);
                // Float the insertion cue pill over the scroll area WITHOUT
                // shifting `scroll_area` or altering its widget tree slot (zero
                // scroll jump on drag enter). Dock it at top or bottom away
                // from the pointer so it never obscures the hovered gap.
                let drop_cue: Element<'_, Message> = if let Some(drop_gap) = self.drop_hover {
                    let cue = if drop_gap == 0 {
                        format!("Before page {}", viewer.page_label(0))
                    } else if drop_gap >= count {
                        format!("After page {}", viewer.page_label(count - 1))
                    } else {
                        format!(
                            "Between pages {} and {}",
                            viewer.page_label(drop_gap - 1),
                            viewer.page_label(drop_gap)
                        )
                    };
                    let banner =
                        container(text(cue).size(11.5).font(ui::reading::name_font()).style(
                            |theme| text::Style {
                                color: Some(ui::reading::accent(theme)),
                            },
                        ))
                        .padding([5, 11])
                        .style(|theme| {
                            let dark = ui::Scheme::of(theme).dark;
                            let bg = if dark {
                                Color::from_rgb8(0x35, 0x29, 0x27)
                            } else {
                                Color::from_rgb8(0xFD, 0xF3, 0xF0)
                            };
                            container::Style {
                                background: Some(bg.into()),
                                border: iced::border::rounded(14)
                                    .width(1.0)
                                    .color(ui::reading::accent(theme)),
                                shadow: iced::Shadow {
                                    color: Color::BLACK.scale_alpha(if dark { 0.35 } else { 0.12 }),
                                    offset: iced::Vector::new(0.0, 2.0),
                                    blur_radius: 8.0,
                                },
                                ..container::Style::default()
                            }
                        });
                    let bounds = self.effective_thumbnails_bounds();
                    let pointer_in_top_half = self
                        .thumb_drag_y
                        .is_some_and(|y| y < bounds.y + bounds.height * 0.5);
                    container(banner)
                        .width(Fill)
                        .height(Fill)
                        .padding([8, 10])
                        .align_x(Center)
                        .align_y(if pointer_in_top_half {
                            iced::Bottom
                        } else {
                            iced::Top
                        })
                        .into()
                } else {
                    space().into()
                };
                iced::widget::stack![scroll_area, drop_indicator, drop_cue]
                    .width(Fill)
                    .height(Fill)
                    .into()
            }
            Sidebar::Contents if !self.outline_loaded => {
                component::empty_state(Icon::Toc, crate::fl!("pdf-loading"), "")
            }
            Sidebar::Contents if viewer.info.outline.is_empty() => component::empty_state(
                Icon::Toc,
                crate::fl!("pdf-no-outline"),
                crate::fl!("pdf-no-outline-detail"),
            ),
            Sidebar::Notes => self.notes_view(viewer),
            Sidebar::Bookmarks if self.bookmarks().is_empty() => component::empty_state(
                Icon::Bookmarks,
                crate::fl!("pdf-no-bookmarks"),
                match crate::shortcuts::label(Action::ToggleBookmark) {
                    Some(keys) => crate::fl!("pdf-no-bookmarks-detail", keys = keys),
                    None => crate::fl!("pdf-no-bookmarks-detail-unbound"),
                },
            ),
            Sidebar::Bookmarks => self.bookmarks_view(viewer),
            Sidebar::Contents => {
                let width = self.sidebar_width.value;
                let size = ui::Type::LabelLarge.size().0 - 1.;
                let contents = iced::widget::lazy(
                    (
                        self.viewer_generation,
                        self.outline_revision,
                        viewer.current,
                        &self.path,
                        ui::dir::rtl(),
                        width.to_bits(),
                        size.to_bits(),
                        self.device_scale.to_bits(),
                    ),
                    move |_| contents::list(self, viewer, width, size),
                );
                self.sidebar_scroll(component::scroll(contents).height(Fill))
            }
        };
        column![tabs, list].into()
    }
}

pub(super) fn thumbnail_height(size: &prev_pdf::geometry::Size, width: f32) -> f32 {
    width * size.height / size.width.max(1.0)
}

fn thumbnail(
    viewer: &PdfViewer,
    page: usize,
    size: prev_pdf::geometry::Size,
    width: f32,
    dragged: bool,
) -> Element<'static, Message> {
    let height = thumbnail_height(&size, width);
    let paper = viewer.paper_color();
    let current = page == viewer.current;
    let selected = if viewer.selected_pages.is_empty() {
        current
    } else {
        viewer.selected_pages.contains(&page) || viewer.result_highlights.contains(&page)
    };
    let outlined = !selected && !dragged;
    let inset = if outlined { 1.0 } else { 0.0 };
    let inner_width = (width - inset * 2.0).max(1.0);
    let inner_height = (height - inset * 2.0).max(1.0);
    let inner_radius = (style::THUMBNAIL_RADIUS - inset).max(0.0);
    let picture: Element<'static, Message> = match viewer.previews.get(&page) {
        Some(handle) => image(handle.clone())
            .width(inner_width)
            .height(inner_height)
            .border_radius(inner_radius)
            .opacity(if dragged { 0.45_f32 } else { 1.0 })
            .into(),
        None => container(space::horizontal())
            .width(inner_width)
            .height(inner_height)
            .style(move |_| container::Style {
                background: Some(paper.scale_alpha(if dragged { 0.45 } else { 1.0 }).into()),
                border: iced::border::rounded(inner_radius),
                ..container::Style::default()
            })
            .into(),
    };
    let picture: Element<'static, Message> = if outlined {
        container(picture)
            .width(width)
            .height(height)
            .padding(1)
            .style(move |theme: &iced::Theme| {
                let border = if theme.extended_palette().is_dark {
                    iced::border::rounded(style::THUMBNAIL_RADIUS)
                } else {
                    iced::border::rounded(style::THUMBNAIL_RADIUS)
                        .width(1.0)
                        .color(ui::reading::hairline(theme))
                };
                container::Style {
                    background: Some(paper.into()),
                    border,
                    ..container::Style::default()
                }
            })
            .into()
    } else {
        picture
    };
    let framed =
        container(picture)
            .padding(style::THUMBNAIL_RING)
            .style(move |theme: &iced::Theme| {
                if dragged {
                    container::Style::default().border(
                        iced::border::rounded(style::THUMBNAIL_RADIUS + style::THUMBNAIL_RING)
                            .width(1.5)
                            .color(ui::reading::accent(theme).scale_alpha(0.45)),
                    )
                } else {
                    style::thumbnail(theme, selected)
                }
            });
    let label = ui::styled(viewer.page_label(page), Type::LabelMedium);
    let label = if current {
        label.style(style::primary_text)
    } else {
        label.style(style::on_surface_variant)
    };
    column![
        space().width(width).height(THUMBNAIL_LEAD - 4.),
        mouse_area(column![framed, label].align_x(Center).spacing(4))
            .on_press(Message::ThumbnailPressed(page)),
    ]
    .align_x(Center)
    .spacing(4)
    .height(Length::Fixed(height + THUMBNAIL_SPACING))
    .into()
}
