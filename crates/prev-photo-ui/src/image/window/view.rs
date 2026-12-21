use super::{column, *};
use crate::info;
use crate::ui::reading::reading_scroll::{self, Kind as Bar};

struct PhotoPane<'a> {
    reading: ui::reading::controls::Reading,
    handle: Option<&'a iced::widget::image::Handle>,
    placement: Placement,
    on_canvas: fn(CanvasEvent) -> Message,
    svg_slot: usize,
    primary: bool,
    id: iced::widget::Id,
    offset: (f32, f32),
    bars: &'a laser::NotedBars,
}

impl ImageWindow {
    // Views.

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
        self.markup_pointer(inside);
    }

    fn photo_scroll_pane<'a>(&'a self, pane: PhotoPane<'a>) -> Element<'a, Message> {
        let mut canvas =
            ImageCanvas::new(pane.handle, pane.placement, self.next_frame, pane.on_canvas)
                .turns(self.shown().map_or(0, |s| s.pending_turns))
                .lock_zoom(self.reading.locks.zoom)
                .svg(self.is_svg())
                .svg_tile(
                    self.shown()
                        .and_then(|s| s.svg_tile[pane.svg_slot].as_ref())
                        .map(|t| SvgTileDraw {
                            handle: t.allocation.handle(),
                            origin_px: t.origin_px,
                            size_px: t.size_px,
                            tile_scale: t.scale,
                        }),
                )
                .search(&self.chrome.search.hits, self.chrome.search.current)
                .pixel_grid(self.chrome.pixel_grid)
                .shadow(!self.transparent() && self.backdrop() != chrome::Backdrop::Check)
                .hand(self.chrome.hand && !self.selecting)
                .device_scale(self.device_scale);
        if pane.primary {
            canvas = canvas
                .selection(
                    self.selecting && self.editable(),
                    self.selection.filter(|_| self.editable()),
                )
                .cropping(self.cropping);
        }
        let split = !pane.primary || self.active_split().is_some();
        let scroll = pane
            .reading
            .configure(scroll(canvas), Message::Reading)
            .grab_pan()
            .stretch(true)
            .split_page(split)
            .id(pane.id)
            .initial_offset(scrollable::AbsoluteOffset {
                x: pane.offset.0,
                y: pane.offset.1,
            })
            .direction(Direction::Both {
                vertical: Bar::Page.native(),
                horizontal: component::thin_scrollbar(),
            })
            .style(reading_scroll::style)
            .width(Fill)
            .height(Fill);
        // The divider draws both panes' bars in a split.
        let scroll = if split {
            scroll.into()
        } else {
            reading_scroll::decorate(scroll, Bar::Page)
        };
        laser::note_bars(scroll, laser::READING, pane.bars)
    }

    pub fn comparison_canvas(&self) -> Element<'_, Message> {
        if let Some(markup) = self.markup() {
            return markup
                .window
                .comparison_canvas()
                .map(markup::wrap(self.current));
        }
        match &self.items[self.current].state {
            ItemState::Failed(error) => component::empty_state(
                Icon::BrokenImage,
                crate::fl!("image-open-failed"),
                error.as_str(),
            ),
            _ => match self.placement() {
                Some(placement) => self.photo_scroll_pane(PhotoPane {
                    reading: self.reading,
                    handle: self.display_handle(),
                    placement,
                    on_canvas: Message::Canvas,
                    svg_slot: 0,
                    primary: true,
                    id: self.canvas_id.clone(),
                    offset: (self.view.0, self.view.1),
                    bars: &self.main_bars,
                }),
                None => component::empty_state(Icon::Image, crate::fl!("image-opening"), ""),
            },
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        self.view_with(None, None, 1040.)
    }

    /// The window, with `side` in the place of a panel on the right: the
    /// window's whole height, beside the bars, as the inspector is.
    pub fn view_with<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
    ) -> Element<'a, Message> {
        self.view_with_companion(side, strip, width, None)
    }

    pub fn view_with_companion<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        let extra = self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some();
        self.shell.view_suppressed(extra, || {
            self.view_with_inner(side, strip, width, companion)
        })
    }

    fn view_with_inner<'a>(
        &'a self,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        width: f32,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        self.chrome.narrow.set(width < 640.);
        let index = self.current;
        let (primary_canvas, bar, overlay) = if let Some(parts) = self.markup_parts() {
            let wrap = markup::wrap(index);
            let bar = parts.bar.map(|bar| bar.map(wrap.clone()));
            (
                self.with_image_context(parts.canvas.map(wrap.clone())),
                bar,
                parts.overlay.map(wrap),
            )
        } else {
            (
                self.comparison_canvas(),
                self.markup_preparing_shown().then(markup::preparing_bar),
                space().into(),
            )
        };
        let canvas: Element<'_, Message> = if let Some(pane) = self.split_pane.as_ref()
            && let Some((w, h)) = self
                .items
                .get(self.current)
                .and_then(|item| item.size)
                .or_else(|| self.last_shown.as_ref().map(|(_, s)| *s))
        {
            let size = (w as f32, h as f32);
            let split_placement = pane.placement(size, self.is_svg());
            let split_scroll = self.photo_scroll_pane(PhotoPane {
                reading: self.reading.reference(),
                handle: self.display_handle_at(Some(split_placement)),
                placement: split_placement,
                on_canvas: Message::SplitCanvas,
                svg_slot: 1,
                primary: false,
                id: pane.scroll_id.clone(),
                offset: (pane.view.0, pane.view.1),
                bars: &self.split_bars,
            });
            let split_layout = self.split_controls.view(
                [primary_canvas, split_scroll],
                self.reading.pane,
                self.split_orientation,
                self.split_ratio,
                Message::SplitResized,
                self.reading
                    .linked
                    .enabled
                    .then_some(ui::reading::split::ScrollLink {
                        scroll: self.reading.linked,
                        mode: self.reading.mode,
                    }),
            );
            ui::probe::probe(split_layout, &self.split_bounds)
        } else {
            primary_canvas
        };
        self.frame_view(canvas, bar, overlay, side, strip, companion)
    }

    pub fn drop_area(&self) -> iced::Rectangle {
        self.split_bounds.get()
    }

    pub fn tab_strip_visible(&self) -> bool {
        true
    }

    /// The window around `canvas`: bars, sidebar, panel, notices and
    /// dialogs, with `overlay` on top.
    fn frame_view<'a>(
        &'a self,
        canvas: Element<'a, Message>,
        markup_bar: Option<Element<'a, Message>>,
        overlay: Element<'a, Message>,
        side: Option<Element<'a, Message>>,
        strip: Option<Element<'a, Message>>,
        companion: Option<ui::reading::split::Companion<'a>>,
    ) -> Element<'a, Message> {
        use ui::reading::frame;
        let bottom = markup_bar.is_some();
        let canvas = ui::probe::probe(self.with_canvas_chrome(canvas), &self.split_bounds);
        let filmstrip = (self.sidebar && self.order.len() > 1 && !self.chrome.narrow.get())
            .then(|| frame::sidebar(self.sidebar_view(), self.sidebar_width.value));
        // The photo moves over as these come and go.
        let panels = u8::from(filmstrip.is_some())
            | u8::from(self.panel.is_some()) << 1
            | u8::from(side.is_some()) << 2
            | u8::from(bottom) << 3;
        let canvas =
            if self.chrome.narrow.get() && self.chrome.filmstrip_overlay && self.order.len() > 1 {
                iced::widget::stack![
                    mouse_area(canvas).on_press(Message::ToggleSidebar),
                    container(self.sidebar_view())
                        .width(132)
                        .height(Fill)
                        .style(ui::reading::menu_surface),
                ]
                .into()
            } else {
                canvas
            };
        let laser_paused = self.chrome.name.is_some()
            || self.chrome.context.is_some()
            || self.chrome.filmstrip_context.is_some()
            || self.export_dialog_open()
            || self.pending_export.is_some()
            || self.close_prompt
            || self.unsaved_prompt;
        let canvas = self.shell.laser_layer(
            canvas,
            self.split_pane.is_some(),
            laser_paused,
            true,
            Message::Laser,
        );
        let canvas = frame::with_companion(canvas, companion, Message::Side);
        let backdrop = self.backdrop();
        let body = ui::follow::follow(canvas, panels)
            .subject(self.photo_shown())
            .backdrop(move |theme| container::Style::default().background(backdrop.color(theme)))
            .into();
        // A row under the bar draws its own edge.
        let scrolled = self.view.1 > 0.5 && strip.is_none() && !bottom;
        let mut top_bars =
            vec![self.toolbar(scrolled.then(|| self.scrolled_edge()), strip.is_some())];
        if let Some(strip) = strip {
            top_bars.push(strip);
        }
        top_bars.push(frame::top_strip(markup_bar));
        let panel = self.panel.map(|panel| {
            Element::new(ui::bound::Bound::new(
                (self.current, self.items[self.current].load),
                self.panel_view(panel),
            ))
        });
        let page = frame::compose_window(
            top_bars,
            Some(frame::left_panel(filmstrip)),
            self.folder.frame(body, Message::Side),
            panel,
            side,
        );
        let page = frame::with_notice(page, self.notice.as_deref(), Message::DismissNotice, bottom);
        let pending = self
            .pending_export
            .as_ref()
            .map(|pending| self.export_prompt(frame::full_layer(), pending));
        let export = self
            .export_choice
            .as_ref()
            .filter(|choice| choice.open)
            .map(|choice| self.export_dialog_view(frame::full_layer(), choice));
        let close = if self.close_prompt {
            Some(self.close_prompt_view(frame::full_layer()))
        } else {
            self.unsaved_prompt
                .then(|| self.unsaved_dialog(frame::full_layer()))
        };
        let reading = (self.chrome.revert.is_some() || self.tips)
            .then(|| self.with_reading_dialog(frame::full_layer()));
        frame::stack_dialogs(page, [pending, export, close, reading], Some(overlay))
    }

    /// Where the photo shows in its part of the window.
    fn photo_shown(&self) -> Option<iced::Rectangle> {
        if self.split_pane.is_some() || self.markup_parts().is_some() {
            return None;
        }
        let image = self.placement()?.image;
        Some(iced::Rectangle {
            x: image.x - self.view.0,
            y: image.y - self.view.1,
            width: image.width,
            height: image.height,
        })
    }

    /// The line under the scrolled bar spans the picture's width alone, as
    /// a PDF's spans its pages: the backdrop beside a narrow
    /// picture flows into the bar. Across the window in Split View, while
    /// marking up, and before the canvas has first been drawn.
    fn scrolled_edge(&self) -> (f32, f32) {
        let canvas = self.split_bounds.get();
        let Some(shown) = self.photo_shown().filter(|_| canvas.width > 0.) else {
            return ui::reading::document::FULL_EDGE;
        };
        let snap = |x: f32| (x * 2.).round() / 2.;
        let left = snap(canvas.x + shown.x).clamp(canvas.x, canvas.x + canvas.width);
        let right = snap(canvas.x + shown.x + shown.width).clamp(left, canvas.x + canvas.width);
        (left, right)
    }

    pub(super) fn export_dialog_open(&self) -> bool {
        self.export_choice
            .as_ref()
            .is_some_and(|choice| choice.open)
    }

    /// prev's export dialog: the format, the JPEG quality and, for SVG
    /// drawings, the size.
    fn export_dialog_view<'a>(
        &'a self,
        page: Element<'a, Message>,
        choice: &'a ExportChoice,
    ) -> Element<'a, Message> {
        let svg_ref = self.shown().and_then(|shown| shown.image.svg.as_ref());
        let mut limit_warning: Option<&'static str> = None;
        let mut can_choose = true;
        let sizes = svg_ref.map(|svg| {
            let (width, height) = svg.size();
            let note = if choice.size == "custom" {
                let w = choice.custom_width.parse::<u32>().ok().unwrap_or(0);
                let h = choice.custom_height.parse::<u32>().ok().unwrap_or(0);
                if w == 0 || h == 0 {
                    can_choose = false;
                    "Enter width and height in pixels.".to_owned()
                } else if w > prev_image::svg::MAX_EXPORT_SIDE
                    || h > prev_image::svg::MAX_EXPORT_SIDE
                {
                    can_choose = false;
                    limit_warning = Some("Up to 8192 px per side.");
                    format!("{w} × {h} px")
                } else if u64::from(w) * u64::from(h) > 64 * 1024 * 1024 {
                    can_choose = false;
                    limit_warning = Some("Up to 64 megapixels total.");
                    format!("{w} × {h} px")
                } else if !choice.lock_aspect {
                    let s = (w as f32 / width.max(1.0)).min(h as f32 / height.max(1.0));
                    let dw = (width * s).round().max(1.0) as u32;
                    let dh = (height * s).round().max(1.0) as u32;
                    format!("Drawing {dw} × {dh} px, centred in {w} × {h} px")
                } else {
                    format!("{w} × {h} px")
                }
            } else {
                let scale = svg.effective_scale(editor::svg_scale_for_choice(&choice.size));
                let pw = (width * scale).ceil().max(1.0) as u32;
                let ph = (height * scale).ceil().max(1.0) as u32;
                if pw > prev_image::svg::MAX_EXPORT_SIDE || ph > prev_image::svg::MAX_EXPORT_SIDE {
                    can_choose = false;
                    limit_warning = Some("Up to 8192 px per side.");
                }
                crate::fl!("export-size-pixels", width = pw, height = ph)
            };
            ui::export::Sizes {
                options: editor::SVG_SIZES,
                chosen: &choice.size,
                note,
            }
        });
        let svg_opts = svg_ref.map(|_| ui::export::SvgOptions {
            custom_width: &choice.custom_width,
            custom_height: &choice.custom_height,
            lock_aspect: choice.lock_aspect,
            background: choice.background,
            auto_black_note: choice.auto_black,
            limit_warning,
            can_choose,
            on_custom_width: Message::ExportCustomWidth,
            on_custom_height: Message::ExportCustomHeight,
            on_toggle_lock: Message::ExportToggleLock,
            on_background: Message::ExportBackground,
        });
        ui::export::dialog(
            page,
            ui::export::Dialog {
                format: &choice.format,
                quality: &choice.quality,
                warning: self
                    .markup()
                    .is_some_and(Markup::may_have_notes)
                    .then(|| crate::fl!("image-export-notes")),
                sizes,
                svg: svg_opts,
                on_format: Message::ExportFormat,
                on_quality: Message::ExportQuality,
                on_size: Message::ExportSize,
                on_cancel: Message::ExportCancel,
                on_choose: Message::ExportChoose,
            },
        )
    }

    fn export_prompt<'a>(
        &'a self,
        page: Element<'a, Message>,
        pending: &'a PendingExport,
    ) -> Element<'a, Message> {
        let name = pending
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let format = editor::format_label(&pending.format_choice);
        let body = match pending.path.extension() {
            Some(extension) => crate::fl!(
                "image-name-mismatch",
                name = name,
                format = format,
                extension = extension.to_string_lossy().into_owned()
            ),
            None => crate::fl!(
                "image-name-mismatch-no-extension",
                name = name,
                format = format
            ),
        };
        component::dialog(
            page,
            Some(Icon::Warning),
            crate::fl!("image-name-mismatch-title"),
            body,
            vec![
                ui::button(Kind::Text, crate::fl!("image-choose-again"))
                    .on_press(Message::ExportChooseAgain)
                    .into(),
                ui::button(Kind::Text, crate::fl!("image-save-as-is"))
                    .on_press(Message::ExportAsIs)
                    .into(),
            ],
        )
    }

    /// The toolbar, with groups that do not fit the window's width in a
    /// "More" menu at its end.
    pub(super) fn panel_view(&self, panel: Panel) -> Element<'_, Message> {
        let (title, content) = match panel {
            Panel::AdjustColor => (crate::fl!("image-adjust-color"), self.color_panel()),
            Panel::AdjustSize => (crate::fl!("image-adjust-size"), self.size_panel()),
            Panel::Inspector => (crate::fl!("image-inspector"), self.inspector_panel()),
        };
        reader::sheet(
            title,
            content,
            self.panel_width.value,
            Message::TogglePanel(panel),
            Message::PanelResized,
        )
    }

    fn color_panel(&self) -> Element<'_, Message> {
        let adjust = self.color;
        let control = |label: String,
                       range: std::ops::RangeInclusive<f32>,
                       value: f32,
                       set: fn(ColorAdjust, f32) -> ColorAdjust| {
            let backdrop = move |theme: &iced::Theme, status| {
                let mut appearance = style::slider(reading::field(theme))(theme, status);
                appearance.rail.backgrounds =
                    (reading::accent(theme).into(), reading::field(theme).into());
                appearance.handle.border_color = reading::accent(theme);
                appearance
            };
            column![
                row![
                    ui::aligned(ui::styled(label, Type::BodyMedium)),
                    ui::styled(format!("{value:+.2}"), Type::LabelMedium)
                        .style(style::on_surface_variant),
                ],
                slider(range, value, move |value| Message::Edit(Edit::Color(set(
                    adjust, value
                ))))
                .step(0.01_f32)
                .height(style::SLIDER_HEIGHT)
                .style(backdrop)
                .on_release(Message::Edit(Edit::ColorCommitted)),
            ]
            .spacing(0)
        };
        column![
            control(
                crate::fl!("image-exposure"),
                -2.0..=2.0,
                adjust.exposure,
                |a, v| { ColorAdjust { exposure: v, ..a } }
            ),
            control(
                crate::fl!("image-contrast"),
                -1.0..=1.0,
                adjust.contrast,
                |a, v| { ColorAdjust { contrast: v, ..a } }
            ),
            control(
                crate::fl!("image-saturation"),
                0.0..=2.0,
                adjust.saturation,
                |a, v| { ColorAdjust { saturation: v, ..a } }
            ),
            control(
                crate::fl!("image-temperature"),
                -1.0..=1.0,
                adjust.temperature,
                |a, v| {
                    ColorAdjust {
                        temperature: v,
                        ..a
                    }
                }
            ),
            control(crate::fl!("image-tint"), -1.0..=1.0, adjust.tint, |a, v| {
                ColorAdjust { tint: v, ..a }
            }),
            control(
                crate::fl!("image-sepia"),
                0.0..=1.0,
                adjust.sepia,
                |a, v| ColorAdjust { sepia: v, ..a }
            ),
            control(
                crate::fl!("image-sharpness"),
                0.0..=1.0,
                adjust.sharpness,
                |a, v| { ColorAdjust { sharpness: v, ..a } }
            ),
            component::section(crate::fl!("image-levels")),
            control(
                crate::fl!("image-black-point"),
                0.0..=0.9,
                adjust.black,
                |a, v| ColorAdjust {
                    black: v.min(a.white - 0.05),
                    ..a
                }
            ),
            // A log scale centres the default gamma of 1: one third to three.
            control(
                crate::fl!("image-midtones"),
                -1.0..=1.0,
                adjust.gamma.ln() / 3f32.ln(),
                |a, v| ColorAdjust {
                    gamma: 3f32.powf(v),
                    ..a
                },
            ),
            control(
                crate::fl!("image-white-point"),
                0.1..=1.0,
                adjust.white,
                |a, v| ColorAdjust {
                    white: v.max(a.black + 0.05),
                    ..a
                }
            ),
            container(
                ui::with_icon(
                    Kind::Outlined,
                    Icon::ResetAll,
                    crate::fl!("image-reset-all")
                )
                .on_press(Message::Edit(Edit::ResetColor))
            )
            .padding(Padding {
                top: 12.0,
                ..Padding::ZERO
            }),
        ]
        .spacing(4)
        .into()
    }

    fn size_panel(&self) -> Element<'_, Message> {
        let current = self.items[self.current].size.unwrap_or((0, 0));
        column![
            ui::styled(
                crate::fl!("image-current-size", width = current.0, height = current.1),
                Type::BodyMedium
            )
            .style(style::on_surface_variant),
            component::text_field(
                crate::fl!("image-width"),
                &self.size_input.0,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::SizeWidth),
            ),
            component::text_field(
                crate::fl!("image-height"),
                &self.size_input.1,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::SizeHeight),
            ),
            row![
                ui::aligned(ui::styled(
                    crate::fl!("image-scale-proportionally"),
                    Type::BodyLarge
                )),
                toggler(self.keep_proportions)
                    .on_toggle(Message::KeepProportions)
                    .size(28)
                    .style(style::switch),
            ]
            .align_y(Center),
            ui::button(Kind::Filled, crate::fl!("image-resize"))
                .on_press(Message::Edit(Edit::ApplySize)),
        ]
        .spacing(16)
        .into()
    }

    fn inspector_panel(&self) -> Element<'_, Message> {
        let Some(inspector) = self
            .inspector
            .as_ref()
            .filter(|inspector| inspector.index == self.current)
        else {
            return ui::styled(crate::fl!("image-inspector-loading"), Type::BodyMedium)
                .style(style::on_surface_variant)
                .into();
        };
        // The file first, as Preview's inspector shows it.
        let item = &self.items[self.current];
        let mut file = vec![(
            crate::fl!("image-format"),
            match item.source {
                Source::Raster(format) => crate::i18n::format_name(format),
                Source::Svg => "SVG".to_owned(),
            },
        )];
        if let Some((width, height)) = item.size {
            file.push((
                crate::fl!("image-dimensions-label"),
                crate::fl!("image-pixels", width = width, height = height),
            ));
        }
        let mut content = column![info::file_facts_one_line(
            crate::fl!("image-file"),
            &item.path,
            self.panel_width.value,
            file,
        )]
        .spacing(6);
        let fields = &inspector.details.fields;
        content = content.push(info::sections_view(
            fields
                .chunk_by(|a, b| a.section == b.section)
                .map(|group| {
                    let facts = group
                        .iter()
                        .map(|field| (meta_label(field.label), meta_value(&field.value)))
                        .collect();
                    (meta_section(group[0].section), facts)
                })
                .collect(),
        ));
        if fields.is_empty() {
            content = content.push(
                ui::styled(crate::fl!("image-no-camera"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            );
        }
        content = content.push(component::section(crate::fl!("image-location")));
        content = match inspector.details.location {
            Some((latitude, longitude)) => content
                .push(
                    row![
                        icon::icon(Icon::LocationOn, 20).style(style::on_surface_variant),
                        ui::styled(format!("{latitude:.5}, {longitude:.5}"), Type::BodyMedium),
                    ]
                    .spacing(8)
                    .align_y(Center),
                )
                .push(
                    ui::with_icon(
                        Kind::Outlined,
                        Icon::LocationOff,
                        crate::fl!("image-remove-location"),
                    )
                    .on_press(Message::RemoveLocation),
                ),
            None => content.push(
                ui::styled(crate::fl!("image-no-location"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            ),
        };
        content = content
            .push(component::section(crate::fl!("image-keywords-description")))
            .push(component::text_field(
                crate::fl!("image-keywords-hint"),
                &inspector.keywords,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::KeywordsChanged),
            ))
            .push(component::text_field(
                crate::fl!("image-description"),
                &inspector.description,
                Backdrop::ContainerLow,
                |input| input.on_input(Message::DescriptionChanged),
            ))
            .push(
                container(
                    ui::button(Kind::Tonal, crate::fl!("common-save"))
                        .on_press_maybe(inspector.writable_xmp.then_some(Message::SaveMetadata)),
                )
                .padding(Padding {
                    top: 4.0,
                    ..Padding::ZERO
                }),
            );
        if !inspector.writable_xmp {
            content = content.push(ui::aligned(
                ui::styled(crate::fl!("image-keywords-unsupported"), Type::BodySmall)
                    .style(style::on_surface_variant),
            ));
        }
        content = content.push(component::section(crate::fl!("image-revert-to")));
        if inspector.versions.is_empty() {
            content = content.push(
                ui::styled(crate::fl!("image-no-versions"), Type::BodyMedium)
                    .style(style::on_surface_variant),
            );
        }
        for version in &inspector.versions {
            content = content.push(
                row![
                    icon::icon(Icon::History, 20).style(style::on_surface_variant),
                    column![
                        ui::styled(versions::describe_age(version.saved_at), Type::BodyMedium),
                        ui::styled(format_bytes(version.size), Type::BodySmall)
                            .style(style::on_surface_variant),
                    ]
                    .width(Fill),
                    ui::button(Kind::Text, crate::fl!("image-revert"))
                        .on_press(Message::AskRevert(version.clone())),
                ]
                .spacing(12)
                .align_y(Center),
            );
        }
        content.into()
    }
}

/// The inspector's heading for a group of the camera's fields.
fn meta_section(section: metadata::Section) -> String {
    use metadata::Section;
    match section {
        Section::Camera => crate::fl!("image-meta-camera"),
        Section::Exposure => crate::fl!("image-meta-exposure"),
        Section::Image => crate::fl!("image-meta-image"),
    }
}

pub(super) fn meta_label(label: metadata::Label) -> String {
    use metadata::Label;
    match label {
        Label::Make => crate::fl!("image-meta-make"),
        Label::Model => crate::fl!("image-meta-model"),
        Label::Lens => crate::fl!("image-meta-lens"),
        Label::ExposureTime => crate::fl!("image-meta-exposure-time"),
        Label::FNumber => crate::fl!("image-meta-f-number"),
        Label::Iso => crate::fl!("image-meta-iso"),
        Label::FocalLength => crate::fl!("image-meta-focal-length"),
        Label::ExposureBias => crate::fl!("image-meta-exposure-bias"),
        Label::Flash => crate::fl!("image-meta-flash"),
        Label::DateTaken => crate::fl!("image-meta-date-taken"),
        Label::Orientation => crate::fl!("image-meta-orientation"),
        Label::ColorSpace => crate::fl!("image-meta-color-space"),
        Label::Software => crate::fl!("image-meta-software"),
        Label::Artist => crate::fl!("image-meta-artist"),
        Label::Copyright => crate::fl!("image-meta-copyright"),
    }
}

pub(super) fn meta_value(value: &metadata::Value) -> String {
    use metadata::{ColorSpace, FlashMode, Value};
    let yes = |on: bool| if on { "yes" } else { "no" };
    match value {
        Value::Text(text) => text.clone(),
        Value::Seconds(value) => crate::fl!("image-meta-seconds", value = value.as_str()),
        Value::Millimeters(value) => crate::fl!("image-meta-millimeters", value = value.as_str()),
        Value::Ev(value) => crate::fl!("image-meta-ev", value = value.as_str()),
        Value::Orientation(value) => {
            let value = *value;
            crate::fl!("image-meta-orientation-value", value = value)
        }
        Value::Flash {
            fired,
            mode,
            red_eye,
        } => {
            let mode = match mode {
                FlashMode::On => "on",
                FlashMode::Off => "off",
                FlashMode::Auto => "auto",
                FlashMode::Unknown => "unknown",
            };
            crate::fl!(
                "image-meta-flash-value",
                fired = yes(*fired),
                mode = mode,
                redeye = yes(*red_eye)
            )
        }
        Value::ColorSpace(space) => {
            let (space, code) = match space {
                ColorSpace::Srgb => ("srgb", 1),
                ColorSpace::AdobeRgb => ("adobe", 2),
                ColorSpace::Uncalibrated => ("uncalibrated", 0xffff),
                ColorSpace::Other(code) => ("other", *code),
            };
            crate::fl!("image-meta-color-space-value", space = space, code = code)
        }
    }
}
