use super::*;

impl PdfViewer {
    /// Background work on measured scans can also use the parallel pool.
    pub(super) fn pool_for(&self, page: usize) -> Arc<RenderPool> {
        let slow = self
            .tile_costs
            .get(&page)
            .and_then(|cost| cost.slow())
            .unwrap_or(self.slow_pages);
        if slow {
            Arc::clone(&self.pool)
        } else {
            background_pool()
        }
    }

    /// The worker that draws this viewer's cheap pages one at a time.
    pub(crate) fn serial_pool(&self) -> Arc<RenderPool> {
        one_at_a_time()
    }

    /// Follows the scroll's speed and direction from each move of the view.
    pub(super) fn note_scroll(&mut self, view: &Area, resized: bool) {
        let now = Instant::now();
        let dx = view.x - self.view.x;
        let dy = view.y - self.view.y;
        if resized || (dx == 0. && dy == 0.) {
            return;
        }
        let velocity = |delta: f32, previous: f32| {
            if delta == 0. {
                return 0.;
            }
            let Some(elapsed) = self
                .scrolled_at
                .map(|at| now.duration_since(at))
                .filter(|dt| *dt < SCROLL_RESTED)
            else {
                return delta.signum() * 500.;
            };
            let instant = delta / elapsed.as_secs_f32().max(0.001);
            if instant.signum() == previous.signum() {
                (previous + instant) * 0.5
            } else {
                instant
            }
        };
        self.horizontal_speed = velocity(dx, self.horizontal_speed);
        self.scroll_speed = velocity(dy, self.scroll_speed);

        self.scrolled_at = Some(now);
    }

    /// The part of the document whose tiles are drawn ahead of the view:
    /// the view stretched in the scroll's direction by a screen or more,
    /// more the faster it goes, and a little the other way. Down when the
    /// view has not moved.
    pub fn ahead_area(&self) -> Area {
        // Once the view has rested, one screen in the last direction.
        let moving = self
            .scrolled_at
            .is_some_and(|at| at.elapsed() < SCROLL_RESTED);
        let speed = if moving {
            self.scroll_speed
        } else {
            self.scroll_speed.signum() * f32::MIN_POSITIVE
        };
        let screens = (AHEAD_LEAST + speed.abs() / AHEAD_SPEED).min(AHEAD_MOST);
        let (above, below) = if speed < 0.0 {
            (screens, BEHIND)
        } else {
            (BEHIND, screens)
        };
        let height = self.view.height;
        let top = (self.view.y - above * height).max(0.0);
        let bottom = (self.view.y + height + below * height).min(self.layout.content.height);
        let vx = if moving { self.horizontal_speed } else { 0. };
        let lead = (BEHIND + vx.abs() / AHEAD_SPEED).min(1.5);
        let (left, right) = if vx < 0. {
            (lead, BEHIND)
        } else {
            (BEHIND, lead)
        };
        let x = (self.view.x - left * self.view.width).max(0.);
        let end = (self.view.x + (1. + right) * self.view.width).min(self.layout.content.width);
        Area {
            x,
            y: top,
            width: (end - x).max(0.),
            height: (bottom - top).max(0.0),
        }
    }

    /// Give the new mark its finished pixels first, including when MuPDF
    /// changes the transparency of the whole page.
    pub(in crate::pdf) fn tiles_to_render(&self, page: usize, area: &Area) -> Vec<PixelRect> {
        let mut tiles = layout::visible_tiles(area, &self.view, self.device_scale);
        let cx = (self.view.x + self.view.width * 0.5 - area.x) * self.device_scale;
        let cy = (self.view.y + self.view.height * 0.5 - area.y) * self.device_scale;
        tiles.sort_by_cached_key(|t| {
            let dx = t.x as f32 + t.width as f32 * 0.5 - cx;
            let dy = t.y as f32 + t.height as f32 * 0.5 - cy;
            (dx * dx + dy * dy) as u64
        });
        let bounds = self
            .pending_paint(page)
            .filter_map(|o| o.min_generation.map(|_| o.annotation.rect))
            .reduce(|a, b| a.union(&b));
        if let Some(b) = bounds {
            let scale = self.render_scale();
            tiles.sort_by_key(|tile| {
                b.x0 * scale >= tile.x as f32 + tile.width as f32
                    || b.x1 * scale <= tile.x as f32
                    || b.y0 * scale >= tile.y as f32 + tile.height as f32
                    || b.y1 * scale <= tile.y as f32
            });
        }
        tiles
    }

    pub fn schedule(&mut self) -> Task<PdfMessage> {
        let mut tasks = Vec::new();
        let visible = self.layout.visible_pages(&self.view);
        let mut wanted_pages: Vec<usize> = visible.clone();
        wanted_pages.extend(self.thumbnails_waiting.difference(&self.displays_requested));
        // Prefetch the pages around the visible ones.
        if let (Some(&first), Some(&last)) = (visible.iter().min(), visible.iter().max()) {
            wanted_pages.extend(first.checked_sub(1));
            wanted_pages.extend((last + 1 < self.page_count()).then_some(last + 1));
        }

        self.texts_requested.retain(|page, ticket| {
            let keep = wanted_pages.contains(page)
                || self
                    .pending_copy
                    .is_some_and(|copy| copy.includes_page(*page));
            if !keep {
                ticket.cancel();
            }
            keep
        });

        for &page in &wanted_pages {
            if self.displays.contains_key(&page) {
                self.touch_display(page);
            }
            tasks.push(self.ensure_display(page));
            tasks.push(self.ensure_markup(page));
            if !self.links.contains_key(&page) && self.links_requested.insert(page) {
                let receiver = self.handle.links(page);
                tasks.push(self.current(receiver, move |result| {
                    PdfMessage::LinksReady(
                        page,
                        result.ok().and_then(Result::ok).unwrap_or_default(),
                    )
                }));
            }
        }

        self.trim_page_caches();
        let scale = self.render_scale();
        let mut wanted_tiles = HashSet::new();
        let moving = self.zooming.is_some();
        if !moving {
            // A Copy or manual recognition started during a zoom must
            // resume even if its page is no longer on screen.
            if let Some(copy) = self.pending_copy {
                tasks.push(self.copy_text(copy));
            }
            if !self.ocr_manual_waiting.is_empty() {
                for page in std::mem::take(&mut self.ocr_manual_waiting) {
                    if let Some(display) = self.displays.get(&page).cloned() {
                        tasks.push(self.request_ocr(page, &display, true));
                    } else {
                        self.ocr_manual_waiting.insert(page);
                        tasks.push(self.ensure_display(page));
                    }
                }
            }
        }
        self.serial_in_flight
            .retain(|key| self.tiles_in_flight.contains_key(key));
        for (order, &page) in visible.iter().enumerate() {
            let Some(display) = self.displays.get(&page).cloned() else {
                continue;
            };
            // Cheap tiles go one at a time, slow ones side by side; a page
            // not yet measured goes as the last one measured did.
            let cost = Arc::clone(self.tile_costs.entry(page).or_default());
            let known = cost.slow();
            // Let the first tiles measure an unknown document. Once a scan
            // is detected, show the next preview before its parallel tiles.
            let preview = order as u32
                + if known.is_none() && !self.slow_pages {
                    17
                } else {
                    0
                };
            tasks.push(self.request_preview(page, &display, preview));
            tasks.push(self.request_text(page, &display));
            if self.should_auto_ocr(page) {
                tasks.push(self.request_ocr(page, &display, false));
            }
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            if let Some(slow) = known {
                self.slow_pages = slow;
            }
            for (rank, tile) in self.tiles_to_render(page, &area).into_iter().enumerate() {
                let key = self.tile_key(page, &tile);
                let serial = self.goes_serial(&key, known);
                wanted_tiles.insert(key);
                // A tile drawn ahead that the view has reached is no longer
                // the first to give way, and if still waiting for a worker
                // is moved up among the view's own.
                let was_ahead = self.ahead_in_flight.remove(&key);
                if let Some(entry) = self.tiles.get_mut(&key) {
                    self.use_clock = crate::memory_budget::touch();
                    entry.2 = self.use_clock;
                    continue;
                }
                // A tile waiting on the one-at-a-time thread for a page now
                // known to be slow moves to the pool.
                if self.serial_in_flight.contains(&key) && !serial {
                    if let Some((ticket, _)) = self.tiles_in_flight.remove(&key) {
                        ticket.cancel();
                    }
                    self.serial_in_flight.remove(&key);
                }
                let priority =
                    16 + (order as u32).min(TEXT_PRIORITY - 32) + (rank as u32 / 5).min(12);
                if let Some((ticket, _)) = self.tiles_in_flight.get(&key) {
                    if was_ahead {
                        let pool = if self.serial_in_flight.contains(&key) {
                            self.serial_pool()
                        } else {
                            Arc::clone(&self.pool)
                        };
                        pool.raise(ticket, priority);
                    }
                    continue;
                }
                let ticket = Ticket::new();
                self.tiles_in_flight
                    .insert(key, (ticket.clone(), Instant::now()));
                let reply = ticket.clone();
                let drawing = paper::screen_images(
                    Arc::clone(&display),
                    self.paper_mode,
                    self.image_edits(page),
                );
                let receiver = if serial {
                    self.serial_in_flight.insert(key);
                    let timed: Arc<dyn PageDisplay> = Arc::new(Timed {
                        display: drawing,
                        cost: Arc::clone(&cost),
                    });
                    self.serial_pool()
                        .render(timed, scale, tile, priority, ticket)
                } else {
                    self.pool.render(drawing, scale, tile, priority, ticket)
                };
                tasks.push(self.picture(None, receiver, move |result| {
                    PdfMessage::TileReady(
                        key,
                        reply,
                        result.ok().and_then(Result::ok).map(to_handle),
                    )
                }));
            }
        }
        if !moving {
            self.draw_ahead(scale, &mut wanted_tiles, &mut tasks);
            if let Some(task) = self.prepare_overviews() {
                tasks.push(task);
            }
        }
        self.tiles_in_flight.retain(|key, (ticket, _)| {
            let keep = wanted_tiles.contains(key);
            if !keep {
                ticket.cancel();
            }
            keep
        });
        self.ahead_in_flight
            .retain(|key| self.tiles_in_flight.contains_key(key));
        Task::batch(tasks)
    }

    /// Whether a tile goes to the one-at-a-time thread: those of cheap
    /// pages do, those of slow pages do not. On a page not yet measured the
    /// first two do, so they are timed, and the rest go as the last page
    /// measured did.
    fn goes_serial(&self, key: &TileKey, known: Option<bool>) -> bool {
        // Independent image tiles benefit from parallel replacement. Dense
        // type contends on MuPDF's glyph cache, so keep the measured policy
        // below for text, even on edits that repaint the entire page.
        if key.generation > 0
            && (self.edit.image_mode
                || (self.is_page_ocr(key.page) && !self.page_has_native_text(key.page)))
            && self.tiles.contains_key(&TileKey {
                generation: key.generation - 1,
                ..*key
            })
        {
            return false;
        }
        match known {
            Some(slow) => !slow,
            None => {
                !self.slow_pages
                    || self.serial_in_flight.contains(key)
                    || self
                        .serial_in_flight
                        .iter()
                        .filter(|other| other.page == key.page)
                        .count()
                        < 2
            }
        }
    }

    /// Takes in a drawn tile. Only the reply to the request now on its way
    /// settles that request: an older one for the same tile, from before it
    /// moved between workers, leaves its replacement waiting. A tile that
    /// replaces one already kept frees the bytes of the one replaced.
    pub(super) fn tile_ready(
        &mut self,
        key: TileKey,
        ticket: &Ticket,
        result: Option<(Handle, usize)>,
    ) -> Task<PdfMessage> {
        let answered = self
            .tiles_in_flight
            .get(&key)
            .is_some_and(|(waiting, _)| waiting.is(ticket));
        let (was_ahead, was_serial) = if answered {
            if let Some((_, requested)) = self.tiles_in_flight.remove(&key) {
                if self.tile_latencies.len() == LATENCY_SAMPLES {
                    self.tile_latencies.pop_front();
                }
                self.tile_latencies.push_back(requested.elapsed());
            }
            (
                self.ahead_in_flight.remove(&key),
                self.serial_in_flight.remove(&key),
            )
        } else {
            (false, false)
        };
        // A late tile no longer asked for, at a zoom no longer shown, is kept
        // only as a stand-in for a page with nothing drawn: otherwise stale scales
        // would accumulate again after a pinch.
        let unasked = !answered && !self.tiles_in_flight.contains_key(&key);
        let old_zoom = key.scale != scale_key(self.render_scale())
            && self.tiles.range(page_tiles(key.page)).next().is_some();
        // Nor is one for a page out of view, such as a tile drawn ahead and
        // given up once drawn, kept past the three quarters of memory that
        // drawing ahead may fill.
        let no_room = result
            .as_ref()
            .is_some_and(|(_, bytes)| *bytes > self.ahead_room(self.tile_share()))
            && !self.layout.visible_pages(&self.view).contains(&key.page);
        let background =
            self.tile_share.is_none() && !self.layout.visible_pages(&self.view).contains(&key.page);
        let unwanted = background || (unasked && (old_zoom || no_room));
        if let Some((handle, bytes)) = result.filter(|_| !unwanted) {
            // Keep the previous pixels of the last edit for instant Undo.
            // They remain the first to be evicted under memory pressure.
            if key.generation > 0 {
                let stale: Vec<TileKey> = self
                    .tiles
                    .range(page_tiles(key.page))
                    .map(|(k, _)| *k)
                    .filter(|other| {
                        other.page == key.page
                            && other.scale == key.scale
                            && other.x == key.x
                            && other.y == key.y
                            && other.generation < key.generation
                    })
                    .collect();
                for old_key in stale {
                    if old_key.generation + 1 == key.generation
                        && self
                            .edit
                            .last_paint
                            .as_ref()
                            .is_some_and(|p| p.page == key.page && p.generation == key.generation)
                    {
                        self.tiles.get_mut(&old_key).unwrap().2 = 0;
                        continue;
                    }
                    if let Some((_, old_bytes, _)) = self.tiles.remove(&old_key) {
                        self.tile_bytes -= old_bytes;
                    }
                }
            }
            self.use_clock = crate::memory_budget::touch();
            // A tile drawn ahead and not yet seen, or one no longer asked
            // for, is the first to go when memory runs short.
            let used = if was_ahead || !answered {
                0
            } else {
                self.use_clock
            };
            if let Some((_, replaced, _)) = self.tiles.insert(key, (handle, bytes, used)) {
                self.tile_bytes -= replaced;
            }
            self.tile_bytes += bytes;
            crate::memory_budget::incoming(bytes);
            self.evict_tiles();
        }
        self.settle_lift();
        // A page found slow moves its waiting tiles to the pool.
        let page_slow = self
            .tile_costs
            .get(&key.page)
            .is_some_and(|cost| cost.slow() == Some(true));
        if was_serial
            && page_slow
            && self
                .serial_in_flight
                .iter()
                .any(|other| other.page == key.page)
        {
            return self.schedule();
        }
        Task::none()
    }

    /// The tiles of [`Self::ahead_area`] not in `wanted` (the view's own):
    /// all of them, to keep those already drawn or on their way; those to
    /// request, nearest to the view first, each with its page and place;
    /// and the pages ahead not yet parsed.
    #[expect(
        clippy::type_complexity,
        reason = "Return requested tiles, upcoming jobs and page priorities together"
    )]
    pub(super) fn plan_ahead(
        &self,
        wanted: &HashSet<TileKey>,
    ) -> (Vec<TileKey>, Vec<(usize, PixelRect, TileKey)>, Vec<usize>) {
        let ahead = self.ahead_area();
        let view = self.view;
        let gap = |start: f32, len: f32, origin: f32, size: f32| {
            (origin - start - len).max(start - origin - size).max(0.)
        };
        let mut all = Vec::new();
        let mut chosen = Vec::new();
        let mut unparsed = Vec::new();
        for page in self.layout.visible_pages(&ahead) {
            if !self.displays.contains_key(&page) {
                unparsed.push(page);
                continue;
            }
            let Some(area) = self.layout.page_area(page) else {
                continue;
            };
            for tile in layout::visible_tiles(&area, &ahead, self.device_scale) {
                let key = self.tile_key(page, &tile);
                if wanted.contains(&key) {
                    continue;
                }
                all.push(key);
                if self.tiles.contains_key(&key) || self.tiles_in_flight.contains_key(&key) {
                    continue;
                }
                let y = area.y + tile.y as f32 / self.device_scale;
                let height = tile.height as f32 / self.device_scale;
                let x = area.x + tile.x as f32 / self.device_scale;
                let dx = gap(x, tile.width as f32 / self.device_scale, view.x, view.width);
                let dy = gap(y, height, view.y, view.height);
                chosen.push((dx + dy, page, tile, key));
            }
        }
        chosen.sort_by(|a, b| a.0.total_cmp(&b.0));
        let chosen = chosen
            .into_iter()
            .map(|(_, page, tile, key)| (page, tile, key))
            .collect();
        (all, chosen, unparsed)
    }

    /// Bytes of tiles that may still be drawn ahead with `share` bytes for
    /// this window's tiles: up to three quarters of it, counting tiles kept
    /// and, at their largest, tiles asked for and not yet arrived.
    pub(super) fn ahead_room(&self, share: usize) -> usize {
        let largest = (layout::TILE * layout::TILE * 4) as usize;
        let expected = self.tile_bytes + self.tiles_in_flight.len() * largest;
        (share / 4 * 3).saturating_sub(expected)
    }

    /// Requests the tiles [`Self::plan_ahead`] chooses, after everything
    /// in view, while the window's tile memory is under three quarters
    /// full; and keeps the ones already on their way, still ahead.
    fn draw_ahead(
        &mut self,
        scale: f32,
        wanted: &mut HashSet<TileKey>,
        tasks: &mut Vec<Task<PdfMessage>>,
    ) {
        // Previews have their own cache. At deep zoom sharp tiles can
        // exhaust their budget several pages before the next fast jump.
        for page in self.layout.visible_pages(&self.ahead_area()) {
            if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
                continue;
            }
            if let Some(display) = self.displays.get(&page).cloned() {
                tasks.push(self.request_preview(page, &display, TEXT_PRIORITY - 1));
            } else {
                tasks.push(self.ensure_display(page));
            }
        }
        let (all, mut chosen, unparsed) = self.plan_ahead(wanted);
        // Don't cancel an entire queue just because it fills the remaining room.
        let already = all.len().saturating_sub(chosen.len());
        wanted.extend(all);
        let share = self.tile_share();
        if !chosen.is_empty() && self.tile_bytes >= share * 5 / 8 && self.scrolled_at.is_some() {
            self.trim_tiles(share / 2, Some(wanted));
        }
        let mut room = self.ahead_room(share);
        if room == 0 {
            return;
        }

        // Until a scroll gives us a direction, spend at most three tiles
        // speculatively. Count completed work too, so each reply doesn't
        // refill another screen of tiles at a zoom we may be leaving.
        if self
            .scrolled_at
            .is_none_or(|at| at.elapsed() >= SCROLL_RESTED)
        {
            chosen.truncate(3usize.saturating_sub(already));
        }
        for page in unparsed {
            tasks.push(self.ensure_display(page));
        }
        let chosen: Vec<_> = chosen
            .into_iter()
            .filter_map(|(page, tile, key)| {
                Some((page, tile, key, self.displays.get(&page).cloned()?))
            })
            .take_while(|(_, tile, _, _)| {
                let bytes = tile.width as usize * tile.height as usize * 4;
                room = room.saturating_sub(bytes);
                room > 0
            })
            .collect();
        for (page, tile, key, display) in chosen {
            let cost = Arc::clone(self.tile_costs.entry(page).or_default());
            let serial = self.goes_serial(&key, cost.slow());
            let ticket = Ticket::new();
            self.tiles_in_flight
                .insert(key, (ticket.clone(), Instant::now()));
            self.ahead_in_flight.insert(key);
            let reply = ticket.clone();
            let display = paper::screen_images(display, self.paper_mode, self.image_edits(page));
            let receiver = if serial {
                self.serial_in_flight.insert(key);
                let timed: Arc<dyn PageDisplay> = Arc::new(Timed { display, cost });
                self.serial_pool()
                    .render(timed, scale, tile, AHEAD_PRIORITY, ticket)
            } else {
                self.pool
                    .render(display, scale, tile, AHEAD_PRIORITY, ticket)
            };
            tasks.push(self.picture(None, receiver, move |result| {
                PdfMessage::TileReady(key, reply, result.ok().and_then(Result::ok).map(to_handle))
            }));
        }
    }

    pub(super) fn request_preview(
        &mut self,
        page: usize,
        display: &Arc<dyn PageDisplay>,
        priority: u32,
    ) -> Task<PdfMessage> {
        if self.previews.contains_key(&page) && !self.previews_stale.contains(&page) {
            return Task::none();
        }
        let generation = self.generation(page);
        if let Some(pending) = self.previews_requested.get_mut(&page)
            && pending.generation == generation
        {
            // Like the sharp tiles, a preview requested ahead moves up
            // when reached. Leave all other pages behind visible work.
            if priority < pending.priority {
                pending.pool.raise(&pending.ticket, priority);
                pending.priority = priority;
            }
            return Task::none();
        }
        let size = display.size();
        let scale = PREVIEW_WIDTH / size.width.max(1.0);
        let (width, height) = prev_pdf::engine::page_pixels(size, scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let pending = PendingPreview {
            pool: self.pool_for(page),
            ticket: Ticket::new(),
            priority,
            generation,
        };
        let receiver = pending.pool.render(
            paper::screen_images(Arc::clone(display), self.paper_mode, self.image_edits(page)),
            scale,
            area,
            priority,
            pending.ticket.clone(),
        );
        self.previews_requested.insert(page, pending);
        self.picture(None, receiver, move |result| {
            PdfMessage::PreviewReady(
                page,
                generation,
                result
                    .ok()
                    .and_then(Result::ok)
                    .map(|bitmap| to_handle(bitmap).0),
            )
        })
    }
}
