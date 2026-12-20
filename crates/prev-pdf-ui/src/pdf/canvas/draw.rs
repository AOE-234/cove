use super::*;

fn page_rect_to_screen(
    page_rect: Rectangle,
    points_to_pixels: f32,
    rect: prev_pdf::geometry::Rect,
) -> Rectangle {
    Rectangle::new(
        iced::Point::new(
            page_rect.x + rect.x0 * points_to_pixels,
            page_rect.y + rect.y0 * points_to_pixels,
        ),
        Size::new(
            rect.width() * points_to_pixels,
            rect.height() * points_to_pixels,
        ),
    )
}

fn draw_viewport_geometry(
    renderer: &mut iced::Renderer,
    viewport: Rectangle,
    geometry: iced::widget::canvas::Geometry,
) {
    use iced::advanced::Renderer as _;
    use iced::advanced::graphics::geometry::Renderer as _;
    renderer.with_layer(viewport, |renderer| {
        renderer.with_translation(iced::Vector::new(viewport.x, viewport.y), |renderer| {
            renderer.draw_geometry(geometry);
        });
    });
}

impl<Message> PageCanvas<'_, Message> {
    fn tint(renderer: &mut iced::Renderer, bounds: Rectangle, color: Color) {
        use iced::advanced::Renderer as _;
        renderer.fill_quad(
            Quad {
                bounds,
                ..Quad::default()
            },
            Background::Color(color),
        );
    }

    /// Draw the immediate preview only over tiles that don't yet include
    /// the mark. Tinting a newer tile a second time fades black type.
    fn paint_pending(
        &self,
        renderer: &mut iced::Renderer,
        page: usize,
        view: Area,
        mapping: &Mapping,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::graphics::geometry::Renderer as _;
        use iced::widget::canvas::{Cache, Frame};
        let viewer = self.viewer;
        let size = Size::new(view.width, view.height);
        let viewport = Rectangle::with_size(size);
        let mut whole = None;
        for pending in viewer.pending_paint(page) {
            let annotation = &pending.annotation;
            let painted_from = pending.min_generation;
            // Use one painter from release to the last tile. Changing from
            // rectangles to paths mid-refresh would shift line edges.
            let straight = match &annotation.kind {
                Kind::Markup {
                    style: TextMarkup::Highlight,
                    quads,
                } if quads.iter().all(overlay::axis_aligned) => Some(quads),
                _ => None,
            };
            let paint = |frame: &mut Frame| {
                if let Some(image) = &pending.image {
                    let (origin, size) = mapping.rect(annotation.rect);
                    frame.draw_image(Rectangle::new(origin, size), Image::new(image.clone()));
                    return;
                }
                if annotation.kind == Kind::FreeText {
                    live_text::paint(frame, annotation, mapping, viewer.paper_mode());
                    return;
                }
                overlay::paint(
                    frame,
                    annotation,
                    mapping,
                    viewer.device_scale,
                    viewer.paper_mode(),
                );
            };
            let cache = Cache::new();
            let mut draw = |renderer: &mut iced::Renderer, clip: Rectangle| {
                if let Some(quads) = straight {
                    let color = overlay::highlight_tint(&annotation.style);
                    for quad in quads {
                        let (origin, size) = mapping.rect(quad.bounds());
                        let bounds = Rectangle::new(origin, size);
                        if bounds.intersection(&clip).is_some() {
                            Self::tint(renderer, bounds, color);
                        }
                    }
                } else if painted_from.is_some() {
                    renderer.draw_geometry(cache.draw(renderer, size, paint));
                } else {
                    paint(whole.get_or_insert_with(|| Frame::new(renderer, size)));
                }
            };
            let Some(generation) = painted_from else {
                draw(renderer, viewport);
                continue;
            };
            let Some(area) = viewer.layout.page_area(page) else {
                continue;
            };
            let per_pixel = mapping.scale / viewer.render_scale();
            for tile in visible_tiles(&area, &view, viewer.device_scale) {
                let key = viewer.tile_key(page, &tile);
                if viewer
                    .tile_version(&key)
                    .is_some_and(|(g, _)| g >= generation)
                {
                    continue;
                }
                let clip = Rectangle {
                    x: mapping.origin.x + tile.x as f32 * per_pixel,
                    y: mapping.origin.y + tile.y as f32 * per_pixel,
                    width: tile.width as f32 * per_pixel,
                    height: tile.height as f32 * per_pixel,
                };
                if let Some(part) = clip.intersection(&viewport) {
                    renderer.with_layer(part, |renderer| draw(renderer, part));
                }
            }
        }
        if let Some(frame) = whole {
            renderer.draw_geometry(frame.into_geometry());
        }
    }

    /// Paints `pages` in `viewport`, with what is on them when `marks` is
    /// set: matches, fields, the selection and what is being drawn.
    #[expect(
        clippy::too_many_arguments,
        reason = "Draw one page layer using the current viewport and renderer state"
    )]
    pub(super) fn draw_pages(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: Cursor,
        viewport: &Rectangle,
        pages: &[Placed],
        marks: bool,
    ) {
        use iced::advanced::Renderer as _;
        use iced::advanced::image::Renderer as _;

        let viewer = self.viewer;
        if let Some(color) = self.backdrop {
            Self::tint(renderer, *viewport, color);
        }
        let points_to_pixels = viewer.render_scale() / viewer.device_scale;
        let mut drawn = viewer.drawn_pictures.borrow_mut();
        let at_rest = !tree.state.downcast_ref::<State>().pages.moving();
        let palette = theme.extended_palette();
        let selection_color = Color {
            a: 0.35,
            ..palette.primary.base.color
        };

        // Previews and tiles share the linear filter: iced batches images by
        // filter method, which would otherwise reorder them.
        for &Placed {
            page,
            area,
            rect: page_rect,
            scale: shown_scale,
            angle,
        } in pages
        {
            let shadow = if self.backdrop.is_some() {
                Shadow::default()
            } else {
                crate::ui::elevation::shadow(&crate::ui::Scheme::of(theme), 2)
            };
            // Quads soften their edges over about a pixel, so the paper
            // backing sits a device pixel inside the page, where the tiles
            // drawn over it hide that edge.
            let inset = 1.0 / viewer.device_scale.max(0.01);
            let image = |handle: &iced::widget::image::Handle| {
                Image::new(handle.clone())
                    .filter_method(FilterMethod::Linear)
                    .rotation(iced::Radians(angle))
            };
            let paper = page_rect.shrink(inset);
            if angle == 0.0 {
                renderer.fill_quad(
                    Quad {
                        bounds: paper,
                        border: Border::default(),
                        shadow,
                        snap: false,
                    },
                    Background::Color(viewer.paper_color()),
                );
            } else {
                renderer.draw_image(
                    image(&glide::swatch(viewer.paper_color())),
                    paper,
                    *viewport,
                );
            }
            // Device pixels of the page's own tiles, as they show.
            let per_device = shown_scale / viewer.device_scale;
            let view = if angle == 0.0 {
                Area {
                    x: area.x + (viewport.x - page_rect.x) / shown_scale,
                    y: area.y + (viewport.y - page_rect.y) / shown_scale,
                    width: viewport.width / shown_scale,
                    height: viewport.height / shown_scale,
                }
            } else {
                area
            };
            // The pages at rest ask for exactly what the view shows.
            let view = if at_rest {
                visible_area(bounds, viewport)
            } else {
                view
            };
            let tiles: Vec<_> = visible_tiles(&area, &view, viewer.device_scale)
                .into_iter()
                .map(|tile| {
                    let rect = Rectangle::new(
                        iced::Point::new(
                            page_rect.x + tile.x as f32 * per_device,
                            page_rect.y + tile.y as f32 * per_device,
                        ),
                        Size::new(
                            tile.width as f32 * per_device,
                            tile.height as f32 * per_device,
                        ),
                    );
                    (rect, viewer.tile(&viewer.tile_key(page, &tile)))
                })
                .collect();
            let points_to_pixels = points_to_pixels * shown_scale;
            // While tiles render, as after a zoom, the page's tiles from the
            // zooms before stand in, over its preview for what they miss.
            if tiles.iter().any(|(_, handle)| handle.is_none()) {
                if let Some(preview) = viewer.page_preview(page) {
                    drawn.push(preview.id());
                    renderer.draw_image(image(preview), page_rect, *viewport);
                }
                // Draw the same GPU tiles throughout the turn, under the
                // replacement tiles. Rotate each centre about the page centre.
                if let crate::pdf::viewer::PageMove::Turned {
                    pages,
                    quarter_turns,
                } = viewer.last_page_move()
                    && pages.contains(&page)
                {
                    let rotation = angle + *quarter_turns as f32 * std::f32::consts::FRAC_PI_2;
                    let (w, h) = if quarter_turns % 2 != 0 {
                        (page_rect.height, page_rect.width)
                    } else {
                        (page_rect.width, page_rect.height)
                    };
                    for (key, handle) in viewer.turned_tiles(page) {
                        let iced::widget::image::Handle::Rgba { width, height, .. } = handle else {
                            continue;
                        };
                        let scale = points_to_pixels * 1000. / key.scale as f32;
                        let tile = Rectangle {
                            x: page_rect.center_x() - w / 2. + key.x as f32 * scale,
                            y: page_rect.center_y() - h / 2. + key.y as f32 * scale,
                            width: *width as f32 * scale,
                            height: *height as f32 * scale,
                        };
                        drawn.push(handle.id());
                        renderer.draw_image(
                            image(handle).rotation(iced::Radians(rotation)),
                            glide::turned(tile, page_rect, rotation),
                            *viewport,
                        );
                    }
                }
                let clip = (angle == 0.0).then_some(*viewport);
                for (rect, handle) in
                    viewer.visible_stand_ins(page, page_rect, points_to_pixels, clip)
                {
                    drawn.push(handle.id());
                    prev_frame_timing::tile(handle.id());
                    renderer.draw_image(
                        image(handle),
                        glide::turned(rect, page_rect, angle),
                        *viewport,
                    );
                }
            }
            for (rect, handle) in tiles {
                if let Some(handle) = handle {
                    drawn.push(handle.id());
                    prev_frame_timing::tile(handle.id());
                    renderer.draw_image(
                        image(handle),
                        glide::turned(rect, page_rect, angle),
                        *viewport,
                    );
                }
            }
            let on_page = |rect| page_rect_to_screen(page_rect, points_to_pixels, rect);
            if angle != 0.0 {
                // The fields' tints turn with their page; the rest of what
                // is drawn over a page comes back when it is in place.
                if let Some(markup) = viewer.markup.get(&page)
                    && marks
                    && viewer.edit.tool == Tool::Select
                {
                    for field in markup.fields.iter().filter(|field| field.fillable()) {
                        renderer.draw_image(
                            image(&glide::swatch(FIELD_TINT)),
                            glide::turned(on_page(field.rect), page_rect, angle),
                            *viewport,
                        );
                    }
                }
                continue;
            }
            // An annotation being moved: the page without it where it was,
            // then the annotation where it is going.
            let mut draw_lift = |handle: &_, rect| {
                renderer.draw_image(
                    Image::new(iced::widget::image::Handle::clone(handle))
                        .filter_method(FilterMethod::Linear),
                    on_page(rect),
                    page_rect,
                );
            };
            if let Some(((without, from), alone)) = viewer.lift_images(page) {
                draw_lift(without, from);
                if let Some((alone, to)) = alone {
                    draw_lift(alone, to);
                }
            } else if let Some((background, area, _)) = viewer.circle_lift(page) {
                draw_lift(background, area);
            }
        }
        if !marks {
            return;
        }
        // What is drawn over the pages follows those lying straight.
        let pages: Vec<(usize, Rectangle, f32)> = pages
            .iter()
            .filter(|placed| placed.angle == 0.0)
            .map(|placed| (placed.page, placed.rect, points_to_pixels * placed.scale))
            .collect();

        // Quads draw before images within a layer, so highlights need their own.
        let mut slanted_selections: Vec<(usize, prev_pdf::geometry::Quad)> = Vec::new();
        let highlights = viewer.selection().is_some()
            || viewer.pointed.is_some()
            || pages.iter().any(|&(page, _, _)| {
                viewer.page_matches(page).next().is_some()
                    || (viewer.edit.tool == Tool::Select
                        && self.backdrop.is_none()
                        && viewer
                            .markup
                            .get(&page)
                            .is_some_and(|m| !m.fields.is_empty()))
            });
        if highlights {
            renderer.with_layer(*viewport, |renderer| {
                for &(page, page_rect, points_to_pixels) in &pages {
                    let to_screen = |rect| page_rect_to_screen(page_rect, points_to_pixels, rect);
                    // Find's marks use soft rounded tints, and the
                    // current match drawn last, in amber with a ring and glow
                    // that draw in as it becomes current.
                    let (current, others): (Vec<_>, Vec<_>) =
                        viewer.page_matches(page).partition(|(_, current)| *current);
                    for (rect, _) in others {
                        let (bounds, radius) = find_marks::mark(to_screen(rect));
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border::default().rounded(radius),
                                ..Quad::default()
                            },
                            Background::Color(find_marks::MATCH),
                        );
                    }
                    let focus = find_marks::focus(
                        viewer.search.focused_at,
                        std::time::Instant::now(),
                        crate::ui::motion::reduced(),
                    );
                    for (rect, _) in current {
                        let (bounds, radius) = find_marks::mark(to_screen(rect));
                        let reach = find_marks::FOCUS_REACH * (1.0 - focus);
                        let faded = |color: Color| Color {
                            a: color.a * focus,
                            ..color
                        };
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border::default().rounded(radius),
                                shadow: Shadow {
                                    color: faded(find_marks::GLOW),
                                    offset: iced::Vector::ZERO,
                                    blur_radius: find_marks::GLOW_BLUR,
                                },
                                ..Quad::default()
                            },
                            Background::Color(find_marks::mix(
                                find_marks::MATCH,
                                find_marks::CURRENT,
                                focus,
                            )),
                        );
                        let (ring_rect, ring_radius) =
                            find_marks::ring_bounds(bounds, radius, reach);
                        renderer.fill_quad(
                            Quad {
                                bounds: ring_rect,
                                border: Border {
                                    color: faded(find_marks::RING),
                                    width: find_marks::RING_WIDTH,
                                    radius: ring_radius.into(),
                                },
                                ..Quad::default()
                            },
                            Background::Color(Color::TRANSPARENT),
                        );
                    }
                    // An area an agent points at, outlined in the accent.
                    if let Some((pointed_page, rect, _)) = viewer.pointed
                        && pointed_page == page
                    {
                        let accent = theme.palette().primary;
                        // Room around the area, and a shadow that sets the
                        // outline off on light and dark pages alike.
                        let bounds = to_screen(rect).expand(6.0);
                        renderer.fill_quad(
                            Quad {
                                bounds,
                                border: Border {
                                    color: accent,
                                    width: 4.0,
                                    radius: 8.0.into(),
                                },
                                shadow: Shadow {
                                    color: Color::from_rgba8(0, 0, 0, 0.45),
                                    offset: iced::Vector::ZERO,
                                    blur_radius: 10.0,
                                },
                                ..Quad::default()
                            },
                            Background::Color(Color { a: 0.15, ..accent }),
                        );
                    }
                    // Fillable form fields get Preview's light blue tint.
                    if viewer.edit.tool == Tool::Select
                        && self.backdrop.is_none()
                        && let Some(markup) = viewer.markup.get(&page)
                    {
                        for field in markup.fields.iter().filter(|field| field.fillable()) {
                            let bounds = to_screen(field.rect);
                            // Radio buttons are round, so their tint is too.
                            let radius = if field.kind == FieldKind::Radio {
                                bounds.width.min(bounds.height) / 2.0
                            } else {
                                0.0
                            };
                            renderer.fill_quad(
                                Quad {
                                    bounds,
                                    border: Border {
                                        radius: radius.into(),
                                        color: theme.palette().primary,
                                        width: if viewer
                                            .edit
                                            .field
                                            .as_ref()
                                            .is_some_and(|e| e.field.id == field.id)
                                        {
                                            2.
                                        } else {
                                            0.
                                        },
                                    },
                                    ..Quad::default()
                                },
                                Background::Color(FIELD_TINT),
                            );
                        }
                    }
                    if let Some((_, _, quads)) = viewer.selection_with_quads(page) {
                        for quad in quads {
                            if overlay::axis_aligned(&quad) {
                                Self::tint(renderer, to_screen(quad.bounds()), selection_color);
                            } else {
                                slanted_selections.push((page, quad));
                            }
                        }
                    }
                }
            });
        }
        let mapping_for = |page: usize| {
            let (_, page_rect, points_to_pixels) =
                *pages.iter().find(|(visible, _, _)| *visible == page)?;
            Some(Mapping {
                origin: iced::Point::new(page_rect.x - viewport.x, page_rect.y - viewport.y),
                scale: points_to_pixels,
            })
        };
        if !slanted_selections.is_empty() {
            let mut sel_frame = iced::widget::canvas::Frame::new(renderer, viewport.size());
            for (page, quad) in slanted_selections {
                if let Some(mapping) = mapping_for(page) {
                    let path = iced::widget::canvas::Path::new(|b| {
                        b.move_to(mapping.point(quad.ul));
                        b.line_to(mapping.point(quad.ur));
                        b.line_to(mapping.point(quad.lr));
                        b.line_to(mapping.point(quad.ll));
                        b.close();
                    });
                    sel_frame.fill(&path, selection_color);
                }
            }
            draw_viewport_geometry(renderer, *viewport, sel_frame.into_geometry());
        }

        if self.backdrop.is_some() {
            return;
        }
        // Annotations being made or moved, and the selection, as vector
        // geometry above everything else.
        let accent = crate::ui::Scheme::of(theme).primary;
        let preview = viewer.preview();
        let selected = viewer.selected_annotation();
        let outlines = &tree.state.downcast_ref::<State>().outlines;
        let overlays = preview.is_some()
            || selected.is_some()
            || viewer.edit.text.is_some()
            || viewer.shown_area().is_some()
            || viewer.edit.tool == Tool::Eraser
            || viewer.live_ink().is_some()
            || !outlines.is_empty()
            || pages.iter().any(|&(page, _, _)| {
                viewer.circle_lift(page).is_some()
                    || viewer.pending_overlays(page).next().is_some()
                    || viewer.markup.get(&page).is_some_and(|m| {
                        m.annotations
                            .iter()
                            .any(|a| matches!(a.kind, Kind::Redact | Kind::Note))
                    })
            });
        if overlays {
            let mut frame = iced::widget::canvas::Frame::new(renderer, viewport.size());
            for &(page, _, _) in &pages {
                if let Some((_, _, Some(survivor))) = viewer.circle_lift(page)
                    && let Some(mapping) = mapping_for(page)
                {
                    overlay::circle_ink(&mut frame, survivor, &mapping, viewer.paper_mode());
                }
                if viewer.edit.tool == Tool::Eraser
                    && let Some(mapping) = mapping_for(page)
                {
                    for pending in viewer.pending_erase_annotations(page) {
                        overlay::eraser_outline(
                            &mut frame,
                            pending,
                            &mapping,
                            accent.scale_alpha(0.45),
                        );
                    }
                }
            }
            // A moved annotation shows as its own image. Until that is ready it
            // stays as the page shows it, rather than as an outline, which is
            // all text boxes and images would get here.
            let lifted = |page: usize, id: &str| {
                viewer
                    .edit
                    .lift
                    .as_ref()
                    .is_some_and(|lift| lift.page == page && lift.id == id)
            };
            // Redaction marks have no outline of their own; the selected one
            // gets its handles with it below.
            for (page, _, _) in &pages {
                let (Some(markup), Some(mapping)) = (viewer.markup.get(page), mapping_for(*page))
                else {
                    continue;
                };
                for mark in &markup.annotations {
                    let chosen =
                        selected.is_some_and(|(at, chosen)| at == *page && chosen.id == mark.id);
                    if mark.kind == Kind::Redact && !chosen {
                        overlay::redaction_outline(&mut frame, mark, &mapping, viewer.device_scale);
                    }
                }
            }
            // Keep the real samples outside the page so a pen may leave and
            // re-enter at any angle. Clip only the drawing, including the
            // period between mouse-up and arrival of the committed tiles.
            let live = viewer.live_ink();
            let mut ink = tree.state.downcast_ref::<State>().ink.borrow_mut();
            if live.is_none() {
                *ink = None;
            }
            for &(page, rect, _) in &pages {
                let active = live.filter(|(p, _, _)| *p == page);
                let pending = viewer.pending_overlays(page).next().is_some();
                if active.is_none() && !pending {
                    continue;
                }
                let Some(clip) = rect.intersection(viewport) else {
                    continue;
                };
                let Some(mapping) = mapping_for(page) else {
                    continue;
                };
                renderer.with_layer(clip, |renderer| {
                    renderer.with_translation(
                        iced::Vector::new(viewport.x, viewport.y),
                        |renderer| {
                            if pending {
                                self.paint_pending(
                                    renderer,
                                    page,
                                    visible_area(bounds, viewport),
                                    &mapping,
                                );
                            }
                            if let Some((_, stroke, style)) = active {
                                ink.get_or_insert_default().draw(
                                    renderer,
                                    viewport.size(),
                                    stroke,
                                    &mapping,
                                    style,
                                    viewer.paper_mode(),
                                );
                            }
                        },
                    );
                });
            }
            if let Some((page, annotation)) = &preview
                && let Some(mapping) = mapping_for(*page)
                && !lifted(*page, &annotation.id)
            {
                overlay::paint(
                    &mut frame,
                    annotation,
                    &mapping,
                    viewer.device_scale,
                    viewer.paper_mode(),
                );
            }
            let pin_color = |annotation: &prev_pdf::annotation::Annotation| {
                super::super::window::markup_ui::palette::note_dot(
                    annotation
                        .style
                        .color
                        .unwrap_or(prev_pdf::annotation::Rgb::CREAM_CORAL),
                    theme,
                )
            };
            if let Some((page, text)) = viewer.live_text()
                && let Some(mapping) = mapping_for(page)
            {
                live_text::paint(&mut frame, &text, &mapping, viewer.paper_mode());
            }
            for outline in outlines {
                if let Some(mapping) = mapping_for(outline.page)
                    && let Some(around) = outline.frame(viewer, mapping.scale.recip())
                {
                    let (origin, size) = mapping.rect(around);
                    let (shown, joined) = (outline.shown.value(), outline.joined.value());
                    overlay::text_outline(&mut frame, origin, size, shown, joined);
                }
            }
            let open_note = viewer
                .edit
                .text
                .as_ref()
                .filter(|edit| edit.annotation.kind == Kind::Note);
            if let Some(edit) = open_note
                && let Some(mapping) = mapping_for(edit.page)
            {
                if edit.fresh
                    || selected.is_some_and(|(_, original)| {
                        original.style.color != edit.annotation.style.color
                    })
                {
                    overlay::note_pin(&mut frame, &edit.annotation, &mapping);
                }
                overlay::note_focus(
                    &mut frame,
                    &edit.annotation,
                    &mapping,
                    pin_color(&edit.annotation),
                );
            }
            if let Some((page, annotation)) = selected
                && let Some(mapping) = mapping_for(page)
            {
                let shown = match &preview {
                    Some((_, moved)) if moved.id == annotation.id => moved,
                    _ => annotation,
                };
                if shown.kind == Kind::Note {
                    if open_note.is_none() {
                        overlay::note_focus(&mut frame, shown, &mapping, pin_color(shown));
                    }
                } else if shown.kind != Kind::FreeText {
                    overlay::selection(&mut frame, shown, &mapping, viewer.device_scale);
                }
            }
            if !viewer.hand_active()
                && !viewer.command()
                && !viewer.panning()
                && let Some(position) = cursor.position_over(*viewport)
            {
                let (x, y) = (position.x - bounds.x, position.y - bounds.y);
                match viewer.edit.tool {
                    Tool::Eraser => {
                        let center =
                            iced::Point::new(position.x - viewport.x, position.y - viewport.y);
                        if let Some(radius) = viewer.circle_eraser_radius() {
                            if viewer.layout.hit(x, y).is_some() {
                                overlay::eraser_circle(
                                    &mut frame,
                                    center,
                                    radius,
                                    viewer.circle_erasing(),
                                    accent,
                                );
                            }
                        } else if viewer.layout.hit(x, y).is_some() {
                            let mut hovered_target = false;
                            if let Some((page, annotation)) = viewer.eraser_at(x, y)
                                && let Some(mapping) = mapping_for(page)
                            {
                                hovered_target = true;
                                overlay::eraser_outline(&mut frame, annotation, &mapping, accent);
                            }
                            overlay::eraser_object_cross(
                                &mut frame,
                                center,
                                hovered_target,
                                viewer.object_erasing(),
                                accent,
                            );
                        }
                    }
                    Tool::Select | Tool::Note => {
                        let state = tree.state.downcast_ref::<State>();
                        let at = iced::Point::new(position.x - viewport.x, position.y - viewport.y);
                        let previews = open_note.is_none();
                        let under = viewer.layout.hit(x, y).and_then(|(page, point)| {
                            let note = viewer
                                .markup
                                .get(&page)?
                                .hit(point, markup::HIT_SLOP / points_to_pixels)?;
                            (note.kind == Kind::Note).then_some((page, note, mapping_for(page)?))
                        });
                        // Once shown, the hover stays while the pointer is
                        // within the note's keep area.
                        let shown = under.or_else(|| {
                            let (page, id) = state.hovered_note.as_ref()?;
                            let note = viewer
                                .markup
                                .get(page)?
                                .annotations
                                .iter()
                                .find(|note| note.kind == Kind::Note && note.id == *id)?;
                            let mapping = mapping_for(*page)?;
                            NoteKeep::new(note, &mapping, viewport.size(), previews)
                                .contains(at)
                                .then_some((*page, note, mapping))
                        });
                        *state.note_keep.borrow_mut() =
                            shown.as_ref().map(|(page, note, mapping)| {
                                (
                                    (*page, note.id.clone()),
                                    NoteKeep::new(note, mapping, viewport.size(), previews),
                                )
                            });
                        if let Some((page, note, mapping)) = shown {
                            if !selected.is_some_and(|(at, annotation)| {
                                at == page && annotation.id == note.id
                            }) {
                                overlay::note_focus(&mut frame, note, &mapping, pin_color(note));
                            }
                            if previews
                                && let Some((snippet, pill)) =
                                    note_preview(note, &mapping, viewport.size())
                            {
                                let scheme = crate::ui::Scheme::of(theme);
                                let pill_path = iced::widget::canvas::Path::rounded_rectangle(
                                    pill.position(),
                                    pill.size(),
                                    7.0.into(),
                                );
                                frame.fill(&pill_path, scheme.menu);
                                frame.stroke(
                                    &pill_path,
                                    iced::widget::canvas::Stroke::default()
                                        .with_color(scheme.outline_variant)
                                        .with_width(1.0),
                                );
                                frame.fill_text(iced::widget::canvas::Text {
                                    content: snippet,
                                    position: iced::Point::new(pill.x + 8.0, pill.y + 6.0),
                                    max_width: (pill.width - 16.0).max(40.0),
                                    color: scheme.on_surface,
                                    size: iced::Pixels(11.5),
                                    line_height: iced::widget::text::LineHeight::Absolute(
                                        iced::Pixels(15.0),
                                    ),
                                    font: crate::ui::font::TEXT,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Some((page, area, handles)) = viewer.shown_area()
                && let Some(mapping) = mapping_for(page)
            {
                overlay::area(
                    &mut frame,
                    area,
                    &mapping,
                    accent,
                    handles,
                    viewer.device_scale,
                );
            }
            draw_viewport_geometry(renderer, *viewport, frame.into_geometry());
        } else {
            *tree.state.downcast_ref::<State>().ink.borrow_mut() = None;
        }
        // A link's peek, as a card over everything.
        if let Some(rect) = peek_rect(viewer, bounds, viewport)
            && let Some(image) = viewer.peek.as_ref().and_then(|peek| peek.image.clone())
        {
            let scheme = crate::ui::Scheme::of(theme);
            renderer.with_layer(*viewport, |renderer| {
                let pad = 6.0;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle {
                            x: rect.x - pad,
                            y: rect.y - pad,
                            width: rect.width + 2.0 * pad,
                            height: rect.height + 2.0 * pad,
                        },
                        border: Border {
                            color: scheme.outline_variant,
                            width: 1.0,
                            radius: 14.0.into(),
                        },
                        shadow: crate::ui::elevation::shadow(&scheme, 3),
                        snap: false,
                    },
                    Background::Color(viewer.paper_color()),
                );
                renderer.draw_image(
                    Image::new(image).filter_method(FilterMethod::Linear),
                    rect,
                    rect,
                );
            });
        }
    }
}

/// Preview's light blue over a form field that can be filled in.
const FIELD_TINT: Color = Color::from_rgba8(80, 140, 255, 0.12);
