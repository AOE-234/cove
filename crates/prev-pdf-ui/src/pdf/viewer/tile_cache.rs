use super::*;

impl PdfViewer {
    /// Only promote current, completed tiles. A stand-in may still lack a
    /// previous edit. Allow for the cache key's rounded scale and edge pixels.
    pub(super) fn reuse_outside(&mut self, page: usize, bounds: Rect) {
        let generation = self.generation(page);
        let scale = scale_key(self.render_scale());
        let first = TileKey {
            page,
            generation,
            scale,
            x: i32::MIN,
            y: i32::MIN,
        };
        let last = TileKey {
            x: i32::MAX,
            y: i32::MAX,
            ..first
        };
        let lo = (scale as f32 - 0.5) / 1000.;
        let hi = (scale as f32 + 0.5) / 1000.;
        let outside: Vec<_> = self
            .tiles
            .range(first..=last)
            .map(|(&key, _)| key)
            .filter(|k| {
                let edge = layout::TILE as f32 + 2.;
                k.x as f32 + edge < bounds.x0 * lo
                    || k.x as f32 - 2. > bounds.x1 * hi
                    || k.y as f32 + edge < bounds.y0 * lo
                    || k.y as f32 - 2. > bounds.y1 * hi
            })
            .collect();
        for key in outside {
            let tile = self.tiles.remove(&key).unwrap();
            self.tiles.insert(
                TileKey {
                    generation: generation + 1,
                    ..key
                },
                tile,
            );
        }
    }

    /// Device pixels per point for the current zoom.
    pub fn render_scale(&self) -> f32 {
        layout::points_to_pixels(self.layout.zoom) * self.device_scale
    }

    /// The tile, or the freshest cached tile at the same `(page, scale, x, y)`
    /// from before recent in-place edits (never crossing a geometry-changing
    /// edit like Rotate/Crop) so rapid `Cmd+Z` bursts stay razor-sharp instead
    /// of flashing blurry low-res previews.
    pub fn tile(&self, key: &TileKey) -> Option<&Handle> {
        if let Some(preview) = &self.edit.preview_tiles
            && preview.page == key.page
            && (key.generation == preview.source + 1
                || (key.generation == preview.source + 2 && !self.tiles.contains_key(key)))
            && let Some((handle, _, _)) = self.tiles.get(&TileKey {
                generation: preview.source,
                ..*key
            })
        {
            return Some(handle);
        }
        self.tile_version(key).map(|(_, handle)| handle)
    }

    /// The generation actually drawn can lag behind the one requested.
    pub(in crate::pdf) fn tile_version(&self, key: &TileKey) -> Option<(u32, &Handle)> {
        if let Some((handle, _, _)) = self.tiles.get(key) {
            return Some((key.generation, handle));
        }
        let floor = self
            .geometry_generations
            .get(&key.page)
            .copied()
            .unwrap_or(0);
        if key.generation <= floor {
            return None;
        }
        let previous = TileKey {
            generation: key.generation - 1,
            ..*key
        };
        if let Some((handle, _, _)) = self.tiles.get(&previous) {
            return Some((previous.generation, handle));
        }
        if key.generation <= floor + 1 {
            return None;
        }
        self.tiles
            .range(page_tiles(key.page))
            .filter(|(other, _)| {
                other.page == key.page
                    && other.scale == key.scale
                    && other.x == key.x
                    && other.y == key.y
                    && other.generation >= floor
                    && other.generation < key.generation
            })
            .max_by_key(|(other, _)| other.generation)
            .map(|(other, (handle, _, _))| (other.generation, handle))
    }

    /// Tiles of `page` drawn at other zooms, which stand in while the
    /// current zoom's render: each with its pixels and its device pixels
    /// per point, the nearest zoom last, to lie on top.
    ///
    /// Only the [`STAND_IN_ZOOMS`] zooms that cover most of the page stand
    /// in. A pinch passes through a new zoom on every frame and each leaves
    /// a few tiles behind; with room in memory for thousands of tiles,
    /// drawing all of them, one over another, on every frame of the next
    /// zoom is what made zooming stutter.
    pub fn stand_in_tiles(&self, page: usize) -> Vec<(PixelRect, f32, &Handle)> {
        self.stand_ins(page)
            .map(|(_, pixels, scale, handle)| (pixels, scale, handle))
            .collect()
    }

    /// Cull in the canvas's coordinate space, after the glide transform.
    /// A turning page passes no clip because its corners can rotate into view.
    pub(in crate::pdf) fn visible_stand_ins(
        &self,
        page: usize,
        paper: iced::Rectangle,
        points_to_pixels: f32,
        clip: Option<iced::Rectangle>,
    ) -> impl Iterator<Item = (iced::Rectangle, &Handle)> {
        self.stand_ins(page)
            .filter_map(move |(_, pixels, scale, handle)| {
                let per_pixel = points_to_pixels / scale;
                let rect = iced::Rectangle {
                    x: paper.x + pixels.x as f32 * per_pixel,
                    y: paper.y + pixels.y as f32 * per_pixel,
                    width: pixels.width as f32 * per_pixel,
                    height: pixels.height as f32 * per_pixel,
                };
                clip.is_none_or(|view| rect.intersects(&view))
                    .then_some((rect, handle))
            })
    }

    /// The tile tree already groups one generation's keys by scale. Rank
    /// whole-page coverage once per scale on the stack, then stream just
    /// those ranges in paint order. Offscreen tiles still count for rank.
    fn stand_ins(&self, page: usize) -> impl Iterator<Item = (TileKey, PixelRect, f32, &Handle)> {
        let generation = self.generation(page);
        let current = scale_key(self.render_scale());
        let first = TileKey {
            page,
            generation,
            scale: 0,
            x: i32::MIN,
            y: i32::MIN,
        };
        let last = TileKey {
            scale: u32::MAX,
            x: i32::MAX,
            y: i32::MAX,
            ..first
        };
        let mut entries = self.tiles.range(first..=last).peekable();
        let mut best = [(0_u32, 0.0_f64); STAND_IN_ZOOMS];
        let mut count = 0;
        while let Some((key, _)) = entries.peek() {
            let scale = key.scale;
            let per_point = f64::from(scale) / 1000.0;
            let mut cover = 0.0;
            let mut found = false;
            while let Some((_, (handle, _, _))) = entries.next_if(|(key, _)| key.scale == scale) {
                if scale != current
                    && let Handle::Rgba { width, height, .. } = handle
                {
                    cover += f64::from(*width) * f64::from(*height) / (per_point * per_point);
                    found = true;
                }
            }
            if found {
                // In increasing scale order, ties keep the lower scale first.
                let at = best[..count].partition_point(|&(_, area)| area >= cover);
                if at < STAND_IN_ZOOMS {
                    count = (count + 1).min(STAND_IN_ZOOMS);
                    best[at..count].rotate_right(1);
                    best[at] = (scale, cover);
                }
            }
        }
        let distance = |scale: u32| (scale as f32 / current as f32).ln().abs();
        best[..count]
            .sort_unstable_by(|a, b| distance(b.0).total_cmp(&distance(a.0)).then(a.0.cmp(&b.0)));
        best.into_iter().take(count).flat_map(move |(scale, _)| {
            self.tiles
                .range(TileKey { scale, ..first }..=TileKey { scale, ..last })
                .filter_map(move |(key, (handle, _, _))| {
                    let Handle::Rgba { width, height, .. } = handle else {
                        return None;
                    };
                    let rect = PixelRect {
                        x: key.x,
                        y: key.y,
                        width: *width,
                        height: *height,
                    };
                    Some((*key, rect, scale as f32 / 1000.0, handle))
                })
        })
    }

    pub fn tile_key(&self, page: usize, tile: &PixelRect) -> TileKey {
        TileKey {
            page,
            generation: self.generation(page),
            scale: scale_key(self.render_scale()),
            x: tile.x,
            y: tile.y,
        }
    }

    /// Whether every tile the view needs of `page` is drawn at its current
    /// generation.
    pub fn page_tiles_ready(&self, page: usize) -> bool {
        let Some(area) = self.layout.page_area(page) else {
            return true;
        };
        layout::visible_tiles(&area, &self.view, self.device_scale)
            .iter()
            .all(|tile| self.tiles.contains_key(&self.tile_key(page, tile)))
    }

    /// Whether all that is in view is drawn, so that it can show with
    /// nothing blank.
    pub fn pictured(&self) -> bool {
        self.place_to_restore.is_none()
            && self.pending_view.is_none()
            && self
                .layout
                .visible_pages(&self.view)
                .into_iter()
                .all(|page| self.page_tiles_ready(page))
    }

    pub fn generation(&self, page: usize) -> u32 {
        self.generations.get(&page).copied().unwrap_or(0)
    }

    pub(super) fn ensure_markup(&mut self, page: usize) -> Task<PdfMessage> {
        if self.markup.contains_key(&page) || !self.markup_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.handle.markup(page);
        self.picture(Some(page), receiver, move |result| {
            PdfMessage::MarkupReady(page, result.ok().and_then(Result::ok))
        })
    }

    pub(super) fn touch_display(&mut self, page: usize) {
        self.use_clock = crate::memory_budget::touch();
        self.display_use.insert(page, self.use_clock);
    }

    // The worker owns the document. Evict only derived pictures, never
    // pending edits. Protect the visible area even at extreme zoom-out.
    pub(super) fn trim_page_caches(&mut self) {
        const CAP: usize = 48;
        // Keep cheap stand-ins well beyond the parsed-page cache. The
        // shared budget can reclaim them earlier if necessary.
        const PREVIEWS: usize = 384;
        if self.displays.len() <= CAP && self.previews.len() <= PREVIEWS {
            return;
        }
        let visible = self.layout.visible_pages(&self.view);
        let protected = |p: &usize| visible.contains(p) || self.thumbnail_pages.contains(p);
        let oldest = |p: &usize| self.display_use.get(p).copied().unwrap_or_default();
        if self.displays.len() > CAP {
            let ahead = self.layout.visible_pages(&self.ahead_area());
            let mut victims: Vec<_> = self
                .displays
                .keys()
                .copied()
                .filter(|p| !protected(p) && !ahead.contains(p) && p.abs_diff(self.current) > 1)
                .collect();
            victims.sort_unstable_by_key(&oldest);
            for page in victims.into_iter().take(self.displays.len() - CAP) {
                self.displays.remove(&page);
                if self.sharpened.remove(&page).is_some() {
                    self.previews_stale.insert(page);
                }
            }
        }
        if self.previews.len() > PREVIEWS {
            let mut victims: Vec<_> = self
                .previews
                .keys()
                .copied()
                .filter(|p| !protected(p))
                .collect();
            victims.sort_unstable_by_key(oldest);
            for page in victims.into_iter().take(self.previews.len() - PREVIEWS) {
                self.previews.remove(&page);
                self.previews_stale.remove(&page);
            }
        }
        self.display_use
            .retain(|p, _| self.displays.contains_key(p) || self.previews.contains_key(p));
    }

    /// Requests the parsed page, unless it is loaded or on its way.
    pub(super) fn ensure_display(&mut self, page: usize) -> Task<PdfMessage> {
        if self.displays.contains_key(&page) || !self.displays_requested.insert(page) {
            return Task::none();
        }
        let receiver = self.handle.display(page);
        self.picture(Some(page), receiver, move |result| {
            PdfMessage::DisplayReady(page, result.ok().and_then(Result::ok).map(SharedDisplay))
        })
    }

    /// Requests previews for pages shown as sidebar thumbnails.
    pub fn request_thumbnails(
        &mut self,
        pages: impl IntoIterator<Item = usize>,
    ) -> Task<PdfMessage> {
        let count = self.page_count();
        let mut tasks = Vec::new();
        self.thumbnail_pages.clear();
        for page in pages.into_iter().filter(|page| *page < count) {
            self.thumbnail_pages.insert(page);
            if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
                continue;
            }
            match self.displays.get(&page).cloned() {
                Some(display) => tasks.push(self.request_preview(page, &display, 12)),
                None => {
                    self.thumbnails_waiting.insert(page);
                    tasks.push(self.ensure_display(page));
                }
            }
        }
        Task::batch(tasks)
    }

    /// Gives up the tiles asked for ahead of the view and not yet drawn.
    pub(super) fn cancel_ahead(&mut self) {
        for key in self.ahead_in_flight.drain() {
            if let Some((ticket, _)) = self.tiles_in_flight.remove(&key) {
                ticket.cancel();
            }
        }
    }

    pub(in crate::pdf) fn set_tab_active(&mut self, active: bool) {
        if active == self.tile_share.is_some() {
            return;
        }
        self.tile_share = active.then(super::super::tile_budget::Share::new);
        self.returning = active && self.view.width > 0.;
        if !active {
            self.cancel_ahead();
            let visible = self.layout.visible_pages(&self.view);
            self.tiles.retain(|key, (_, bytes, _)| {
                let keep = visible.contains(&key.page);
                if !keep {
                    self.tile_bytes -= *bytes;
                }
                keep
            });
        }
    }

    /// Gives back tile memory over this window's share, as when another
    /// window opened, without waiting for a tile to arrive.
    pub fn fit_tile_memory(&mut self) {
        self.evict_tiles();
    }

    /// Bytes of tiles this window may keep now.
    pub(super) fn tile_share(&self) -> usize {
        #[cfg(test)]
        if let Some(share) = self.test_share {
            return share;
        }
        super::super::tile_budget::per_window()
    }

    /// Protect exactly what was drawn, plus the requested viewport (which
    /// can have moved since that frame). At 1600% keeping every tile of a
    /// page in view can pin gigabytes. Use the canvas's generation fallback
    /// so an older drawing still stands in while an edit is being rendered.
    fn protected_pictures(&self, pages: &[usize]) -> HashSet<iced::advanced::image::Id> {
        let mut ids: HashSet<_> = self.drawn_pictures.borrow().iter().copied().collect();
        let rect = |area: Area| iced::Rectangle {
            x: area.x,
            y: area.y,
            width: area.width,
            height: area.height,
        };
        for &page in pages {
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            let mut missing = false;
            for tile in layout::visible_tiles(&area, &self.view, self.device_scale) {
                if let Some(handle) = self.tile(&self.tile_key(page, &tile)) {
                    ids.insert(handle.id());
                } else {
                    missing = true;
                }
            }
            if missing {
                let scale = self.render_scale() / self.device_scale;
                let stand_ins = self.visible_stand_ins(
                    page,
                    rect(area),
                    scale,
                    Some(rect(self.view).expand(1.)),
                );
                ids.extend(stand_ins.map(|(_, handle)| handle.id()));
            }
        }
        ids
    }

    /// Evicts least recently used tiles over the budget, keeping those the
    /// view uses now.
    pub(super) fn evict_tiles(&mut self) {
        let budget = self.tile_share();
        if self.tile_bytes <= budget {
            return;
        }
        self.trim_tiles(budget * 3 / 4, None);
    }

    pub(super) fn trim_tiles(&mut self, target: usize, keep: Option<&HashSet<TileKey>>) {
        let mut by_age: Vec<(TileKey, u64, usize)> = self
            .tiles
            .iter()
            .map(|(key, (_, bytes, used))| (*key, *used, *bytes))
            .collect();
        by_age.sort_by_key(|(_, used, _)| *used);
        let protected = self.protected_pictures(&self.layout.visible_pages(&self.view));
        for (key, _, bytes) in by_age {
            if self.tile_bytes <= target {
                break;
            }
            if keep.is_some_and(|set| set.contains(&key))
                || protected.contains(&self.tiles[&key].0.id())
            {
                continue;
            }
            self.tiles.remove(&key);
            self.tile_bytes -= bytes;
        }
    }
}

impl crate::memory_budget::Cache for PdfViewer {
    fn inventory(&self, pictures: &mut crate::memory_budget::Inventory, active: bool) {
        use crate::memory_budget::Priority;
        let visible = self.layout.visible_pages(&self.view);
        let protected = self.protected_pictures(&visible);
        for (handle, _, used) in self.tiles.values() {
            let priority = if protected.contains(&handle.id()) {
                Priority::Visible
            } else if !active {
                Priority::Background
            } else if *used == 0 {
                Priority::Prefetch
            } else {
                Priority::Detail
            };
            pictures.add(handle, priority, *used);
        }
        for (page, (_, handle)) in &self.overviews.pages {
            if protected.contains(&handle.id())
                || (visible.contains(page) && !self.previews.contains_key(page))
            {
                pictures.keep(handle);
            } else {
                pictures.add(handle, Priority::Overview, 0);
            }
        }
        for (page, handle) in &self.previews {
            if visible.contains(page)
                || self.thumbnail_pages.contains(page)
                || protected.contains(&handle.id())
            {
                pictures.keep(handle);
            } else {
                let age = self.display_use.get(page).copied().unwrap_or_default();
                pictures.add(handle, Priority::Preview, age);
            }
        }
        if let Some(handle) = self.peek.as_ref().and_then(|p| p.image.as_ref()) {
            pictures.keep(handle);
        }
    }

    fn release(&mut self, victims: &HashSet<iced::advanced::image::Id>) {
        self.tiles.retain(|_, (handle, bytes, _)| {
            let keep = !victims.contains(&handle.id());
            if !keep {
                self.tile_bytes -= *bytes;
            }
            keep
        });
        self.overviews.release(victims);
        self.previews.retain(|page, handle| {
            let keep = !victims.contains(&handle.id());
            if !keep {
                self.previews_stale.remove(page);
            }
            keep
        });
        self.display_use
            .retain(|p, _| self.displays.contains_key(p) || self.previews.contains_key(p));
    }
}
