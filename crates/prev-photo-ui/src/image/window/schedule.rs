use super::*;

/// The overview is capped at 2048 pixels on each side (at most 4 MP).
fn base_scale(svg: &Svg, wanted: f32) -> f32 {
    let (w, h) = svg.size();
    svg.effective_scale(wanted.min(2048. / w.max(h).max(1.)))
}

impl ImageWindow {
    /// Screen-fitted pixel target for neighbor prefetching.
    fn fitted_target_px(&self) -> u32 {
        let view_max = self.view.2.max(self.view.3) * self.device_scale;
        let target = if view_max >= 200.0 {
            view_max
        } else {
            prev_image::apple::main_display_pixels()
                .map_or(0.0, |(w, h)| (w.max(h) as f32).min(3840.0))
                .max(1600.0)
        };
        target.round().clamp(512.0, 3840.0) as u32
    }

    /// Neighbor positions in direction-biased priority order: 2 ahead, 1 behind.
    pub(super) fn fitted_neighbors(&self) -> Vec<usize> {
        let len = self.order.len();
        if len <= 1 {
            return Vec::new();
        }
        let current = self.photo_position();
        let dir = if self.travel_dir < 0 { -1isize } else { 1isize };
        let mut offsets = Vec::with_capacity(FITTED_AHEAD + FITTED_BEHIND);
        offsets.push(dir);
        offsets.push(-dir);
        for step in 2..=(FITTED_AHEAD as isize) {
            offsets.push(dir * step);
        }
        let mut result = Vec::new();
        for offset in offsets {
            let pos = current as isize + offset;
            if pos >= 0 && (pos as usize) < len {
                let index = self.order[pos as usize];
                if !result.contains(&index) {
                    result.push(index);
                }
            }
        }
        result
    }

    /// Pre-decodes and uploads screen-fitted GPU textures for neighbors ahead
    /// and behind in the direction of travel so arrow-key switches draw crisp
    /// on the very first frame.
    fn prefetch_fitted(&mut self) -> Task<Message> {
        if self.order.len() <= 1 {
            return Task::none();
        }
        let neighbors = self.fitted_neighbors();
        let target_px = self.fitted_target_px();
        let current = self.current;
        for (index, item) in self.items.iter_mut().enumerate() {
            if index != current && !neighbors.contains(&index) {
                item.fitted = None;
            }
        }
        let mut tasks = Vec::new();
        for index in neighbors {
            if self.prefetch_limited {
                break;
            }
            if self.fitted_loading.len() >= MAX_CONCURRENT_FITTED {
                break;
            }
            if self.fitted_loading.contains(&index) {
                continue;
            }
            let item = &self.items[index];
            let Source::Raster(format) = item.source else {
                continue;
            };
            // Don't clobber edited or already-loaded items, and don't spin on
            // a neighbor whose fitted decode already failed for this exact file.
            let unchanged_failure =
                item.fitted_failed
                    .as_ref()
                    .is_some_and(|(failed_load, failed_id)| {
                        *failed_load == item.load
                            && *failed_id
                                == prev_store::atomic::FileIdentity::of_path(&item.path).ok()
                    });
            if matches!(item.state, ItemState::Loaded(_) | ItemState::Failed(_))
                || unchanged_failure
                || markup::keeps(item)
            {
                continue;
            }
            let fresh = item
                .fitted
                .as_ref()
                .is_some_and(|fitted| fitted.target_px.abs_diff(target_px) <= 128);
            if fresh {
                continue;
            }
            self.fitted_loading.insert(index);
            let load = item.load;
            let path = item.path.clone();
            tasks.push(Task::perform(
                spawn(move || decode_fitted_neighbor(&path, format, target_px)),
                move |result| Message::FittedReady(index, load, target_px, result.ok().flatten()),
            ));
        }
        Task::batch(tasks)
    }

    // Once a large still has been shown, its screen allocation can serve
    // as the fitted neighbor on the way back without a decode or upload.
    pub(super) fn keep_return_picture(&mut self) {
        let target_px = self.fitted_target_px();
        let item = &mut self.items[self.current];
        let ItemState::Loaded(shown) = &item.state else {
            return;
        };
        if shown.editor.is_some()
            || shown.image.frames.len() != 1
            || u64::from(shown.image.width) * u64::from(shown.image.height) < LARGE_STILL
        {
            return;
        }
        if let Some((_, allocation)) = shown
            .levels
            .iter()
            .filter(|(level, _)| **level > 1)
            .min_by_key(|(level, _)| **level)
        {
            item.fitted = Some(Fitted {
                handle: allocation.handle().clone(),
                allocation: Some(allocation.clone()),
                target_px,
                revision: shown.image.revision.clone(),
            });
        }
    }

    /// Loads the current image first, then nearby photos and (when the
    /// filmstrip is open) sidebar thumbnails, dropping full images far from
    /// the current one unless they are being edited.
    pub(super) fn load_next(&mut self) -> Task<Message> {
        if self.order.is_empty() {
            return Task::none();
        }
        let prefetch = self.prefetch_fitted();
        // One full decode at a time, and one more for the photo in front: it
        // does not wait for one read ahead.
        let loading = |item: &&Item| matches!(item.state, ItemState::Loading);
        let front_waits = (self.items.get(self.current))
            .is_some_and(|item| matches!(item.state, ItemState::Waiting));
        if self.items.iter().filter(loading).count() > usize::from(front_waits) {
            return prefetch;
        }
        let current = self.photo_position();
        let dir = if self.travel_dir < 0 { -1isize } else { 1isize };
        let show_filmstrip = !self.folder_browsing || self.sidebar || self.chrome.filmstrip_overlay;
        // Use positions in the current filmstrip order, not decoder indices.
        let outward = (1..self.order.len()).flat_map(move |step| {
            let offset = dir * step as isize;
            [
                current.checked_add_signed(offset),
                current.checked_add_signed(-offset),
            ]
            .into_iter()
            .flatten()
        });
        let keep = if self.prefetch_limited {
            0
        } else {
            KEEP_AROUND
        };
        let next = std::iter::once(current)
            .chain(outward.clone().take_while(|p| p.abs_diff(current) <= keep))
            .filter_map(|position| self.order.get(position).copied())
            .find(|&index| {
                let item = &self.items[index];
                matches!(item.state, ItemState::Waiting)
                    && (index == self.current
                        || (!self.fitted_loading.contains(&index)
                            && !(item.fitted.is_some()
                                && item.size.is_some_and(|(w, h)| {
                                    u64::from(w) * u64::from(h) >= LARGE_STILL
                                }))))
            });
        for (position, &index) in self.order.iter().enumerate() {
            let editing = self.must_keep(index);
            let item = &mut self.items[index];
            let ready_neighbor = index != self.current
                && item.fitted.as_ref().is_some_and(|f| f.allocation.is_some())
                && item
                    .size
                    .is_some_and(|(w, h)| u64::from(w) * u64::from(h) >= LARGE_STILL);
            if (position.abs_diff(current) > KEEP_AROUND || ready_neighbor)
                && matches!(item.state, ItemState::Loaded(_))
                && !editing
            {
                item.state = ItemState::Waiting;
            }
        }
        let Some(index) = next else {
            if !show_filmstrip {
                return prefetch;
            }
            let mut tasks = vec![prefetch];
            // The reader can scroll the strip independently of selection.
            // Use actual row sightings, including reordered or narrow images.
            let rows: Vec<_> = self.filmstrip_rows.iter().copied().collect();
            let radius = if self.prefetch_limited {
                2
            } else {
                THUMBNAILS_AROUND
            };
            let nearby = outward
                .take_while(|p| p.abs_diff(current) <= radius)
                .filter_map(|p| self.order.get(p).copied())
                .collect::<Vec<_>>();
            for index in rows.into_iter().chain(nearby) {
                if self.thumbnail_loading.len() >= MAX_THUMBNAILS {
                    break;
                }
                let Some(item) = self.items.get(index) else {
                    continue;
                };
                if index == self.current || !self.order.contains(&index) {
                    continue;
                }
                if item.thumbnail.is_some()
                    || !matches!(item.state, ItemState::Waiting)
                    || self.thumbnail_loading.contains_key(&index)
                    || self.fitted_loading.contains(&index)
                {
                    continue;
                }
                if let Some(task) = self.start_thumbnail(index) {
                    tasks.push(task);
                } else {
                    // Other formats and failed thumbnails still use the
                    // single full decoder, one photo at a time.
                    tasks.push(self.load_item_now(index));
                    break;
                }
            }
            return Task::batch(tasks);
        };
        let item = &mut self.items[index];
        item.state = ItemState::Loading;
        let this_load = next_load();
        item.load = this_load;
        // The photo engine's copy from an earlier load, of a file since
        // reverted or reloaded, never shows under this one.
        item.early = None;
        // The one shown is read once for both the photo engine's
        // screen-sized copy, shown while the full decode runs, and prev's
        // own decode.
        if index == self.current
            && let Some(task) = self.start_current(index, this_load)
        {
            return Task::batch([prefetch, task]);
        }
        let item = &self.items[index];
        let (path, source) = (item.path.clone(), item.source);
        // Use the same sharp first frame as a camera photo for a large PNG,
        // TIFF or other still without an ImageIO preview. The worker returns
        // the original pixels for editing, and a ready-to-draw display level.
        let screen = (index == self.current && matches!(source, Source::Raster(_)))
            .then(|| self.screen_pixels());
        let viewport = (self.view.2, self.view.3);
        let (fit, bottom, device) = (self.fit, self.folder.clearance(), self.device_scale);
        let selected = index == self.current;
        let decode = Task::perform(
            spawn(move || {
                load_for_display(&path, source, screen, |svg| {
                    if !selected {
                        return None;
                    }
                    let (w, h) = svg.size();
                    let size = (w.round().max(1.), h.round().max(1.));
                    let placement = view::placement(size, 1., viewport, fit, true, bottom);
                    Some(base_scale(svg, placement.zoom * device))
                })
            }),
            move |result| {
                Message::Loaded(
                    index,
                    this_load,
                    result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
                )
            },
        );
        Task::batch([prefetch, decode])
    }

    pub(in super::super) fn load_item_now(&mut self, index: usize) -> Task<Message> {
        let Some(item) = self.items.get_mut(index) else {
            return Task::none();
        };
        if !matches!(item.state, ItemState::Waiting) {
            return Task::none();
        }
        item.state = ItemState::Loading;
        let this_load = next_load();
        item.load = this_load;
        item.early = None;
        let (path, source) = (item.path.clone(), item.source);
        Task::perform(spawn(move || load(&path, source)), move |result| {
            Message::Loaded(
                index,
                this_load,
                result.unwrap_or_else(|_| Err(crate::fl!("image-loading-stopped"))),
            )
        })
    }

    /// A tab that gave up SVG detail under pressure still has its overview.
    /// Refill both panes when that tab becomes visible again.
    pub fn resume_picture(&mut self) -> Option<Task<Message>> {
        std::mem::take(&mut self.resume_detail).then(|| self.schedule())
    }

    /// Makes the downscaled copy or SVG render the current view needs.
    pub(super) fn schedule(&mut self) -> Task<Message> {
        let display = self.schedule_display();
        if self
            .chrome
            .sharpen
            .as_ref()
            .is_some_and(|panel| panel.state.before)
        {
            Task::batch([display, self.draw_original()])
        } else {
            display
        }
    }

    fn schedule_display(&mut self) -> Task<Message> {
        self.keep_display_levels();
        let Some(placement) = self.placement() else {
            return Task::none();
        };
        let index = self.current;
        let load = self.items[index].load;
        let has_fitted = self.items[index].fitted.is_some();
        let device_scale = self.device_scale;
        let view = self.view;
        let secondary = (self.split_placement()).zip(self.split_pane.as_ref().map(|p| p.view));
        let Some(shown) = self.shown_mut(index) else {
            return Task::none();
        };
        if let Some(svg) = shown.image.svg.clone() {
            let wanted = placement.zoom.max(secondary.map_or(0., |(p, _)| p.zoom)) * device_scale;
            let base_wanted = base_scale(&svg, wanted);
            let opening = shown.image.opening_svg.take();
            let base_current = shown
                .render_pending
                .or_else(|| shown.render.as_ref().map(|(scale, _)| *scale));
            let mut tasks = Vec::new();
            if base_current
                .is_none_or(|scale| (scale - base_wanted).abs() / base_wanted.max(0.001) > 0.05)
            {
                shown.svg_req = shown.svg_req.wrapping_add(1).max(1);
                let req = shown.svg_req;
                shown.render_pending = Some(base_wanted);
                // Keep the base and thumbnail in source orientation across turns.
                // Detail tiles, like exports, render directly in the new axes.
                if let Some((_, handle)) = opening.filter(|(scale, _)| *scale == base_wanted) {
                    tasks.push(Task::done(Message::SvgRendered(
                        index,
                        load,
                        req,
                        base_wanted,
                        Some(handle),
                    )));
                } else {
                    let svg = svg.with_turns(0);
                    tasks.push(Task::perform(
                        spawn(move || svg.render(base_wanted)),
                        move |result| {
                            let handle = result.ok().and_then(Result::ok).map(into_frame_handle);
                            Message::SvgRendered(index, load, req, base_wanted, handle)
                        },
                    ));
                }
            }
            // Tier-2 viewport-cropped Retina tile whenever zoomed deeper than Tier-1.
            if secondary.is_none() {
                shown.discard_svg_tile(1);
            }
            for (split, (placement, view)) in std::iter::once((false, (placement, view)))
                .chain(secondary.map(|pane| (true, pane)))
            {
                let wanted = placement.zoom * device_scale;
                if wanted > base_wanted * 1.05 {
                    let img = placement.image;
                    let vis_x0 = view.0.max(img.x);
                    let vis_y0 = view.1.max(img.y);
                    let vis_x1 = (view.0 + view.2).min(img.x + img.width);
                    let vis_y1 = (view.1 + view.3).min(img.y + img.height);
                    if vis_x1 > vis_x0 && vis_y1 > vis_y0 {
                        let (svg_w, svg_h) = svg.size();
                        let art_w = (svg_w * wanted).ceil().max(1.0) as i32;
                        let art_h = (svg_h * wanted).ceil().max(1.0) as i32;
                        let raw_x0 = ((vis_x0 - img.x) * device_scale).floor() as i32;
                        let raw_y0 = ((vis_y0 - img.y) * device_scale).floor() as i32;
                        let raw_x1 = ((vis_x1 - img.x) * device_scale).ceil() as i32;
                        let raw_y1 = ((vis_y1 - img.y) * device_scale).ceil() as i32;
                        let pad_x = ((raw_x1 - raw_x0) as f32 * 0.25).ceil() as i32;
                        let pad_y = ((raw_y1 - raw_y0) as f32 * 0.25).ceil() as i32;
                        // Pan margins are optional. Never let them displace
                        // actual visible pixels on a larger display.
                        let padded = (i64::from(raw_x1) - i64::from(raw_x0) + 2 * i64::from(pad_x))
                            .saturating_mul(
                                i64::from(raw_y1) - i64::from(raw_y0) + 2 * i64::from(pad_y),
                            );
                        let (pad_x, pad_y) = if padded > prev_image::svg::MAX_VIEW_PIXELS as i64 {
                            (0, 0)
                        } else {
                            (pad_x, pad_y)
                        };
                        let ox = (raw_x0 - pad_x).clamp(0, art_w.saturating_sub(1));
                        let oy = (raw_y0 - pad_y).clamp(0, art_h.saturating_sub(1));
                        // An enormous SVG can reach i32::MAX at the far edge.
                        // Clip the extra margin before it can overflow.
                        let ex = raw_x1.saturating_add(pad_x).clamp(ox + 1, art_w);
                        let ey = raw_y1.saturating_add(pad_y).clamp(oy + 1, art_h);
                        let tw = (ex - ox) as u32;
                        let th = (ey - oy) as u32;
                        let covers = shown.svg_tile[usize::from(split)]
                            .as_ref()
                            .is_some_and(|t| {
                                (t.scale - wanted).abs() / wanted.max(0.001) <= 0.05
                                    && t.origin_px.0 <= raw_x0
                                    && t.origin_px.1 <= raw_y0
                                    && t.origin_px.0 + t.size_px.0 as i32 >= raw_x1
                                    && t.origin_px.1 + t.size_px.1 as i32 >= raw_y1
                            });
                        let slot = usize::from(split);
                        let center = iced::Point::new(
                            (raw_x0 as f32 + raw_x1 as f32) * 0.5,
                            (raw_y0 as f32 + raw_y1 as f32) * 0.5,
                        );
                        let pending = &mut shown.svg_tile_pending[slot];
                        // Let useful overlapping work finish during a continuous pan.
                        // Supersede a jump or a scale change without waiting for it.
                        if covers
                            || u64::from(tw) * u64::from(th) > prev_image::svg::MAX_VIEW_PIXELS
                        {
                            if pending.take().is_some() {
                                shown.svg_tile_req[slot] = shown.svg_tile_req[slot].wrapping_add(1);
                            }
                        } else if !pending.as_ref().is_some_and(|job| {
                            (job.scale - wanted).abs() <= wanted * 0.05
                                && job.bounds.contains(center)
                        }) {
                            let req = shown.svg_tile_req[slot].wrapping_add(1);
                            shown.svg_tile_req[slot] = req;
                            let job = pending.insert(PendingTile {
                                scale: wanted,
                                bounds: iced::Rectangle {
                                    x: ox as f32,
                                    y: oy as f32,
                                    width: tw as f32,
                                    height: th as f32,
                                },
                                live: Arc::new(()),
                            });
                            let live = Arc::downgrade(&job.live);
                            let svg = svg.clone();
                            tasks.push(Task::perform(
                                spawn(move || {
                                    svg.render_viewport_while(wanted, ox, oy, tw, th, || {
                                        live.strong_count() != 0
                                    })
                                }),
                                move |result| {
                                    let handle = result
                                        .map_err(|_| crate::fl!("image-rendering-stopped"))
                                        .and_then(|result| {
                                            result.map_err(|e| match e {
                                                prev_image::decode::DecodeError::Invalid(
                                                    detail,
                                                ) => detail,
                                                other => other.describe(),
                                            })
                                        })
                                        .map(into_frame_handle);
                                    Message::SvgTileRendered(
                                        index,
                                        load,
                                        split,
                                        req,
                                        wanted,
                                        (ox, oy),
                                        (tw, th),
                                        handle,
                                    )
                                },
                            ));
                        }
                    }
                } else {
                    shown.discard_svg_tile(usize::from(split));
                }
            }
            return Task::batch(tasks);
        }
        if shown.image.frames.len() != 1 || shown.pending_turns != 0 {
            return Task::none();
        }
        let mut tasks = Vec::new();
        for placement in std::iter::once(placement).chain(secondary.map(|(p, _)| p)) {
            let level =
                view::downscale_level(shown.image.width, placement.image.width * device_scale);
            if shown.levels.contains_key(&level) || shown.levels_pending.contains(&level) {
                continue;
            }
            if level == 1 {
                // An already uploaded fitted copy must not hide the real
                // pixels forever at Actual Size. Swap only after upload.
                let large_step = shown.stepping
                    && shown.editor.is_none()
                    && u64::from(shown.image.width) * u64::from(shown.image.height) >= LARGE_STILL;
                if (has_fitted || large_step || !shown.levels.is_empty())
                    && shown.full_allocation.is_none()
                {
                    let generation = shown.shown_generation;
                    shown.levels_pending.insert(level);
                    tasks.push(allocate(
                        shown.image.frames[0].0.clone(),
                        move |allocation| {
                            Message::LevelAllocated(index, load, generation, level, allocation)
                        },
                    ));
                }
                continue;
            }
            shown.levels_pending.insert(level);
            let (source_level, handle) = shown
                .levels
                .iter()
                .filter(|(n, _)| **n < level)
                .max_by_key(|(n, _)| **n)
                .map_or((1, &shown.image.frames[0].0), |(&n, a)| (n, a.handle()));
            let Handle::Rgba {
                pixels,
                width,
                height,
                ..
            } = handle
            else {
                shown.levels_pending.remove(&level);
                continue;
            };
            let (pixels, width, height) = (pixels.clone(), *width, *height);
            let generation = shown.shown_generation;
            tasks.push(Task::perform(
                spawn(move || downscale(&pixels, width, height, level / source_level)),
                move |result| {
                    Message::LevelReady(index, load, generation, level, result.ok().flatten())
                },
            ));
        }
        Task::batch(tasks)
    }

    /// A zoom can finish after another zoom or after closing split view.
    /// Retire temporary previews only once both panes have their own level.
    /// The picture budget reclaims unused levels under memory pressure.
    pub(super) fn keep_display_levels(&mut self) {
        let Some(placement) = self.placement() else {
            return;
        };
        let item = &self.items[self.current];
        let Some((w, _)) = item.size else { return };
        let level = |p: Placement| view::downscale_level(w, p.image.width * self.device_scale);
        let primary = level(placement);
        let secondary = self.split_placement().map_or(primary, level);
        let item = &mut self.items[self.current];
        let ItemState::Loaded(shown) = &mut item.state else {
            return;
        };
        let ready = |n| shown.levels.contains_key(&n);
        if ready(primary) && ready(secondary) {
            item.fitted = None;
            shown.stepping = false;
            shown.reduced = None;
        }
    }

    /// Whether a result made for `load` of image `index`, from its pixels
    /// at edit `generation`, is still for what the image holds.
    pub(super) fn is_current_version(&self, index: usize, load: u64, generation: u64) -> bool {
        let Some(item) = self.items.get(index) else {
            return false;
        };
        let ItemState::Loaded(shown) = &item.state else {
            return false;
        };
        item.load == load && shown.shown_generation == generation
    }

    /// The handle to draw: a newer edit preview, the animation frame, the
    /// best downscaled copy, the SVG render, or the full image.
    pub(super) fn display_handle(&self) -> Option<&Handle> {
        self.display_handle_at(self.placement())
    }

    pub(super) fn display_handle_at(&self, placement: Option<Placement>) -> Option<&Handle> {
        if let Some(original) = self.original_shown() {
            return Some(original);
        }
        let item = &self.items[self.current];
        let Some(shown) = self.shown() else {
            // A fitted handle can arrive a frame before its upload. An
            // unallocated large handle draws nothing on that first frame.
            // Preserve the already drawn frame until a worker confirms the
            // replacement. Cold opens without a predecessor still draw now.
            return item
                .fitted
                .as_ref()
                .and_then(|f| f.allocation.as_ref())
                .map(Allocation::handle)
                .or_else(|| {
                    self.early_handle().filter(|handle| {
                        self.last_shown.is_none()
                            || item.early.as_ref().is_some_and(|e| e.resident(handle))
                    })
                })
                .or_else(|| self.last_shown.as_ref().map(|(handle, _)| handle))
                .or_else(|| item.fitted.as_ref().map(|f| &f.handle));
        };
        if let Some((generation, allocation)) = &shown.preview
            && *generation > shown.shown_generation
        {
            return Some(allocation.handle());
        }
        if shown.image.svg.is_some() {
            return shown
                .render
                .as_ref()
                .map(|(_, allocation)| allocation.handle())
                .or(Some(&shown.image.thumbnail));
        }
        if shown.image.frames.len() > 1 {
            return shown.image.frames.get(self.frame).map(|(handle, _)| handle);
        }
        let placement = placement?;
        // Placement already reflects the turn. Match its width to the
        // corresponding axis of the still-unrotated resident pixels.
        let width = if shown.pending_turns % 2 == 1 {
            shown.image.height
        } else {
            shown.image.width
        };
        let level = view::downscale_level(width, placement.image.width * self.device_scale);
        shown
            .levels
            .get(&level)
            .map(Allocation::handle)
            .or_else(|| {
                // Prefer a pre-uploaded screen-fitted GPU allocation over a
                // blurry 480 px thumbnail when the item hasn't been edited.
                let unedited = shown.editor.is_none() && shown.shown_generation == 0;
                let fitted_gpu = (unedited && self.split_pane.is_none())
                    .then_some(item.fitted.as_ref())
                    .flatten()
                    .and_then(|fitted| fitted.allocation.as_ref())
                    .map(Allocation::handle);
                let reduced = shown
                    .reduced
                    .as_ref()
                    .filter(|(reduced, _)| *reduced <= level)
                    .map(|(_, handle)| handle);
                let full_on_gpu = shown.full_allocation.is_some();
                let large =
                    u64::from(shown.image.width) * u64::from(shown.image.height) >= LARGE_STILL;
                let ready = shown
                    .levels
                    .iter()
                    .min_by_key(|(n, _)| n.abs_diff(level))
                    .map(|(_, allocation)| allocation.handle());
                if shown.stepping && unedited && large && shown.levels_pending.contains(&level) {
                    // A thumbnail uploads synchronously. Never show another
                    // file once this one's decode enables its commands.
                    return fitted_gpu.or(ready).or(Some(&shown.image.thumbnail));
                }
                fitted_gpu.or(reduced).or_else(|| {
                    if level == 1 && shown.levels_pending.contains(&level) {
                        return ready;
                    }
                    // Do not send a camera original to the GPU for one frame.
                    // The normal worker is already making the precise level.
                    (level > 1
                        && !full_on_gpu
                        && (early::in_play(item.source)
                            || (large && shown.levels_pending.contains(&level))))
                    // The filmstrip can already show the next edit. Use the
                    // thumbnail in the same axes as the resident pixels.
                    .then_some(ready.unwrap_or(&shown.image.thumbnail))
                })
            })
            .or_else(|| shown.image.frames.first().map(|(handle, _)| handle))
    }
}
