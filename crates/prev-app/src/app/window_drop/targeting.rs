use super::*;

impl Prev {
    /// Window `id` moved (`before` was its corner): pressed in its top bar,
    /// it is being dragged by the bar; watch where it goes.
    pub(in super::super) fn window_moved(
        &mut self,
        id: window::Id,
        before: Option<Point>,
    ) -> Task<Message> {
        if !button_down() {
            return Task::none();
        }
        if let Some(drop) = &self.window_drop {
            return match drop.origin {
                Origin::TopBar { .. } if drop.source == id => {
                    pointer_now().map_or_else(Task::none, |point| self.update_drop_targets(point))
                }
                _ => Task::none(),
            };
        }
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        let (Some(corner), Some(pointer)) = (window.position, pointer_now()) else {
            return Task::none();
        };
        // Held by the top bar, not an edge being resized.
        let held = Point::new(pointer.x - corner.x, pointer.y - corner.y);
        if window.fullscreen
            || !window.accepts_tabs()
            || !TOP_BAR.contains(&held.y)
            || !(0.0..window.size.width).contains(&held.x)
            || self.window_busy(id)
        {
            return Task::none();
        }
        let doc = window.active_tab().id;
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        if !docs.iter().all(|&doc| self.can_move_tab(doc)) {
            return Task::none();
        }
        self.window_drop = Some(WindowDrop {
            source: id,
            doc,
            docs,
            origin: Origin::TopBar {
                home: before,
                size: window.size,
            },
            pointer,
            over: None,
            armed: None,
            spot: None,
            rest: pointer,
            chosen: false,
            cancelled: false,
            shown: 1.0,
            shown_since: Instant::now(),
            pictured: false,
            serial: next_serial(),
            touched: std::collections::BTreeSet::from([id]),
            up_frames: 0,
        });
        Task::batch([
            tick(self.window_drop.as_ref().unwrap().serial),
            self.update_drop_targets(pointer),
        ])
    }

    /// Tab `doc` of window `id`, pulled out of its row, is over `screen`,
    /// or no longer (`None`), or over a tab row that takes it (`row`).
    pub(in super::super) fn tab_drop_moved(
        &mut self,
        id: window::Id,
        doc: DocId,
        screen: Option<Point>,
        row: bool,
    ) -> Task<Message> {
        let Some(screen) = screen else {
            return self.end_window_drop();
        };
        let start = match self.window_drop.as_mut() {
            Some(drop) if drop.doc == doc && drop.source == id => {
                drop.pointer = screen;
                false
            }
            Some(_) => return Task::none(),
            None => {
                self.window_drop = Some(WindowDrop {
                    source: id,
                    doc,
                    docs: vec![doc],
                    origin: Origin::Tab,
                    pointer: screen,
                    over: None,
                    armed: None,
                    spot: None,
                    rest: screen,
                    chosen: false,
                    cancelled: false,
                    shown: 1.0,
                    shown_since: Instant::now(),
                    pictured: false,
                    serial: next_serial(),
                    touched: std::collections::BTreeSet::from([id]),
                    up_frames: 0,
                });
                true
            }
        };
        // Re-evaluate on each pointer move as well as each timer frame. A
        // rapid exit and re-entry must restart the hold, even within a frame.
        let serial = self.window_drop.as_ref().unwrap().serial;
        let update = if row {
            self.window_drop.as_mut().unwrap().over = None;
            self.disarm()
        } else {
            self.update_drop_targets(screen)
        };
        Task::batch([update, if start { tick(serial) } else { Task::none() }])
    }

    /// The window drag looks at the pointer again.
    pub fn window_drop_tick(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        if !self.windows.contains_key(&drop.source)
            || drop
                .docs
                .iter()
                .any(|&doc| self.locate(doc).map(|(owner, _)| owner) != Some(drop.source))
        {
            return self.end_window_drop();
        }
        let pointer = match drop.origin {
            Origin::TopBar { size, .. } => {
                if !button_down() {
                    return self.window_dropped();
                }
                // A window resized while held is not being moved.
                if self.windows[&drop.source].size != size {
                    return self.end_window_drop();
                }
                pointer_now().unwrap_or(drop.pointer)
            }
            // Its row says where it is carried, and when it is let go or
            // taken back. A let-go its row never hears
            // (the Mac can hand a release elsewhere) would leave the tab and
            // its picture hanging under a still pointer; with the button up
            // two frames running and no let-go, it lands where the pointer
            // is, as a let-go there would.
            Origin::Tab => {
                let up = !tab_button_down();
                if let Some(drop) = self.window_drop.as_mut() {
                    drop.up_frames = if up {
                        drop.up_frames.saturating_add(1)
                    } else {
                        0
                    };
                    if drop.up_frames >= 2 {
                        return self.tab_let_go_unheard();
                    }
                }
                drop.pointer
            }
        };
        // The picture following a carried tab fades on smoothly.
        prev::drag_preview_macos::step_preview();
        let mut tasks = vec![
            tick(drop.serial),
            self.motion_frame(),
            self.update_drop_targets(pointer),
            self.fade_dragged(),
        ];
        // The picture to fly into a tab bar is taken as soon as
        // the dragged window overlaps another Cove window, before any tab
        // bar is reached, so its taking never holds up a frame there.
        if let Some(drop) = self.window_drop.clone()
            && matches!(drop.origin, Origin::TopBar { .. })
            && !drop.pictured
            && self.overlaps_another(&drop)
        {
            tasks.push(self.take_picture(&drop));
        }
        // Only the dragged window and the windows this drag showed anything
        // in are redrawn with this frame, not every Cove window.
        let card = self.join_card.map(|card| card.window);
        if let Some(drop) = self.window_drop.as_mut() {
            drop.touched.insert(drop.source);
            drop.touched.extend(drop.over.map(Over::target));
            drop.touched.extend(drop.armed);
            drop.touched.extend(card);
            drop.touched.extend(self.new_window_card);
            prev_frame_timing::scope_redraw(drop.touched.iter().copied());
        }
        Task::batch(tasks)
    }

    fn update_drop_targets(&mut self, pointer: Point) -> Task<Message> {
        let Some(drop) = &self.window_drop else {
            return Task::none();
        };
        let over = (!drop.cancelled)
            .then(|| self.drop_over(drop, pointer))
            .flatten();
        let previous = drop.armed;
        let leave = if previous.is_some() && previous != over.map(Over::target) {
            self.disarm()
        } else {
            Task::none()
        };
        let spot = over.and_then(|over| self.spot_at(over));
        let now = match spot {
            Some(Spot::Edge(..)) => paired::edge_now(),
            _ => Instant::now(),
        };
        window_motion::trace(format_args!("tick over {over:?} spot {spot:?}"));
        let drop = self.window_drop.as_mut().unwrap();
        drop.pointer = pointer;
        drop.over = over;
        drop.armed = over.map(Over::target);
        let wandered = spot.is_some_and(Spot::needs_rest) && pointer.distance(drop.rest) > STILL;
        if drop.spot.map(|(spot, _)| spot) != spot || wandered {
            drop.spot = spot.map(|spot| (spot, now));
            drop.rest = pointer;
        }
        let timer = drop.spot.and_then(|(spot, since)| {
            spot.settle(self.settings.edge_split_delay)
                .map(|delay| (now.saturating_duration_since(since), delay))
        });
        // Compare durations exactly. Rounding a fraction to 1.0 a frame
        // early must not enable a drop that the release path will reject.
        drop.chosen = timer.is_some_and(|(elapsed, delay)| elapsed >= delay);
        let settle = match timer {
            Some(_) if drop.chosen => 1.,
            Some((elapsed, delay)) => elapsed.as_secs_f32() / delay.as_secs_f32(),
            None => 0.,
        };
        match over {
            Some(over) => Task::batch([leave, self.show_drop(over, settle)]),
            None => leave,
        }
    }

    /// Whether the window moved by its top bar overlaps another Cove
    /// window now.
    fn overlaps_another(&self, drop: &WindowDrop) -> bool {
        let Some(dragged) = self.dragged_rect(drop) else {
            return false;
        };
        self.windows.iter().any(|(&id, window)| {
            id != drop.source
                && window.position.is_some_and(|corner| {
                    dragged
                        .intersection(&Rectangle::new(corner, window.size))
                        .is_some_and(|both| both.width > 1.0 && both.height > 1.0)
                })
        })
    }

    /// The tab carried by drag `self.window_drop`, whose let-go
    /// its row never heard, lands where the pointer is now.
    fn tab_let_go_unheard(&mut self) -> Task<Message> {
        let Some(drop) = self.window_drop.clone() else {
            return Task::none();
        };
        let Some(window) = self.windows.get(&drop.source) else {
            return self.end_window_drop();
        };
        let Some(from) = window.strip.take_pulled(drop.doc) else {
            // The row ended it itself.
            return self.end_window_drop();
        };
        let pointer = pointer_now().unwrap_or(drop.pointer);
        let corner = window.position.unwrap_or(Point::ORIGIN);
        let to = Point::new(pointer.x - corner.x, pointer.y - corner.y);
        self.drag_tab_out(drop.source, drop.doc, from, to)
    }

    /// What window drag `drop` is over at `pointer`: another Cove window's
    /// pages or page that would take it, or (moved by its top bar) a tab
    /// row that would.
    pub(super) fn drop_over(&self, drop: &WindowDrop, pointer: Point) -> Option<Over> {
        let source = &self.windows[&drop.source];
        let (target, local) = match drop.origin {
            // The window under the dragged one.
            Origin::TopBar { .. } => self.window_beneath(pointer, drop.source)?,
            Origin::Tab => match self.window_under(pointer, drop.source) {
                Under::Own => {
                    let corner = source.position?;
                    let local = pointer - iced::Vector::new(corner.x, corner.y);
                    if !self.own_thumbnail_target(drop.source, drop.doc, local) {
                        return None;
                    }
                    (drop.source, local)
                }
                Under::Other(id, local) => (id, local),
                Under::Takes(..) | Under::Busy | Under::Nothing => return None,
            },
        };
        if self.window_busy(target) {
            return None;
        }
        let window = &self.windows[&target];
        if matches!(window.active_tab().content, Content::Start(_)) {
            return start::inside_drop_ring(window.size, local).then_some(Over::Start(target));
        }
        if let Some(ticket) = window.vacant_at(local) {
            return self
                .tab(drop.doc)
                .is_some_and(Tab::can_share_pane)
                .then_some(Over::Vacant(ticket));
        }
        if !source.accepts_tabs() || !window.accepts_tabs() {
            return None;
        }
        if window.strip.contains(local) {
            let joins = matches!(drop.origin, Origin::TopBar { .. });
            return joins.then_some(Over::Row(target, local));
        }
        let mut fallback = None;
        // Any window splits, however many tabs it has: the
        // document it shows takes the side and the rest come along as tabs.
        if self.settings.edge_split_delay.duration().is_some()
            && target != drop.source
            && self.tab(drop.doc).is_some_and(Tab::can_share_pane)
            && let Some(area) = window.split_area(false)
        {
            if let Some(edge) = window.split_edge(local, false) {
                return Some(Over::Edge(target, edge));
            }
            if area.contains(local) {
                fallback = Some(Over::Rails(target));
            }
        }
        if let Some(pdf) = self.pdf_shown_in(target) {
            let cards = self.cards_for(drop);
            let over_pages =
                pdf.is_over_pages(local.x, local.y) || pdf.drops_on_pages(local.x, local.y);
            // The left edge opens the Pages sidebar, as for a dragged file.
            let left_edge = cards.add
                && local.x <= pdf_window::PAGES_REVEAL_WIDTH
                && local.y >= 54.0
                && local.y <= window.size.height;
            return (over_pages || left_edge).then_some(Over::Pages(target, local));
        }
        // A viewer shows the join card alone.
        let (top, area) = self.page_area(target)?;
        let joins = window.kind == Kind::Viewer && local.y >= top && local.y <= top + area.height;
        joins.then_some(Over::Join(target, local)).or(fallback)
    }

    /// The receiver must be visible and distinct from the carried tab.
    /// Never insert a document into itself or into a hidden neighbour.
    pub(in super::super) fn own_thumbnail_target(
        &self,
        id: window::Id,
        doc: DocId,
        at: Point,
    ) -> bool {
        self.active(id).is_some_and(|shown| shown != doc)
            && self.locate(doc).is_some_and(|(owner, _)| owner == id)
            && self.can_move_tab(doc)
            && !self.window_busy(id)
            && self
                .pdf_shown_in(id)
                .is_some_and(|p| p.drops_on_pages(at.x, at.y))
            && matches!(self.drop_offer(doc), Some(Offer::Pdf))
    }

    /// Only a single, up-to-date source can also offer page insertion.
    pub(super) fn cards_for(&self, drop: &WindowDrop) -> WindowCards {
        if drop.docs.len() == 1 {
            if self.drop_offer(drop.doc).is_some() {
                return WindowCards::BOTH;
            }
            if let Some(Content::Document(Document {
                images: Some(images),
                ..
            })) = self.tab(drop.doc).map(|t| &t.content)
            {
                return WindowCards {
                    blocked: Some(if images.share_status().stale {
                        "File changed"
                    } else if images.has_unexported_markup() {
                        "Save a copy first"
                    } else if images.is_marking_up() {
                        "Use the saved copy"
                    } else {
                        "Save edits first"
                    }),
                    ..WindowCards::opens(1)
                };
            }
        }
        WindowCards::opens(drop.docs.len())
    }

    /// Window `id`'s page below its tab row: how far down it starts, and
    /// how large it is.
    pub fn page_area(&self, id: window::Id) -> Option<(f32, Size)> {
        let window = self.windows.get(&id)?;
        let top = window
            .strip
            .bounds
            .get()
            .map_or(window.title_bar.max(0.0), |row| row.y + row.height);
        Some((
            top,
            Size::new(window.size.width, (window.size.height - top).max(0.0)),
        ))
    }

    /// What letting go at `over` would choose.
    pub(super) fn spot_at(&self, over: Over) -> Option<Spot> {
        match over {
            Over::Start(id) => Some(Spot::Start(id)),
            Over::Vacant(ticket) => Some(Spot::Vacant(ticket)),
            Over::Edge(id, edge) => Some(Spot::Edge(id, edge)),
            Over::Rails(_) => None,
            Over::Row(id, _) => Some(Spot::Row(id)),
            Over::Pages(id, local) => {
                let pdf = self.pdf_shown_in(id)?;
                pdf.window_drop_spot(local.x, local.y)
                    .map(|target| Spot::Card(id, target))
            }
            Over::Join(id, local) => {
                let card = self.windows.get(&id)?.card_bounds();
                card.contains(local).then_some(Spot::Join(id))
            }
        }
    }

    /// The front Cove window other than `skip` at `screen`, and the point
    /// in it.
    fn window_beneath(&self, screen: Point, skip: window::Id) -> Option<(window::Id, Point)> {
        self.focus_order
            .iter()
            .rev()
            .chain(self.windows.keys())
            .copied()
            .filter(|&id| id != skip)
            .find_map(|id| {
                let window = self.windows.get(&id)?;
                let corner = window.position?;
                (!window.fullscreen
                    && window.native_open
                    && Rectangle::new(corner, window.size).contains(screen)
                    && self.shown_at_pointer(id, skip))
                .then(|| (id, Point::new(screen.x - corner.x, screen.y - corner.y)))
            })
    }

    /// Whether window `id` is what the screen shows under the pointer, with
    /// only the dragged window `skip` above it: not covered by another
    /// app's window, not minimized, and on this desktop. Cove's own list
    /// knows none of that, and a window the user cannot see must never take
    /// pages.
    pub(in super::super) fn shown_at_pointer(&self, id: window::Id, skip: window::Id) -> bool {
        #[cfg(headless)]
        {
            let _ = skip;
            !TEST_HIDDEN.with(|hidden| hidden.borrow().contains(&id))
        }
        #[cfg(not(headless))]
        {
            let surface = |id| self.windows.get(&id).and_then(|window| window.surface);
            surface(id).is_some_and(|target| {
                prev::drag_preview_macos::shown_at_pointer(target, surface(skip))
            })
        }
    }

    /// What document `doc` offers another window's pages.
    pub fn drop_offer(&self, doc: DocId) -> Option<Offer> {
        let Content::Document(document) = &self.tab(doc)?.content else {
            return None;
        };
        if document
            .pdf
            .as_ref()
            .is_some_and(|pdf| pdf.viewer().is_some())
        {
            return Some(Offer::Pdf);
        }
        let images = document.images.as_ref()?;
        // Only a file that holds everything the window shows.
        if images.save_state() != SaveState::Saved {
            return None;
        }
        {
            let status = images.share_status();
            if status.edited != status.saved || status.draft || status.stale {
                return None;
            }
        }
        Some(Offer::File(images.current_path().to_path_buf()))
    }

    /// The PDF window `id` shows, if it shows one.
    pub(super) fn pdf_shown_in(&self, id: window::Id) -> Option<&PdfWindow> {
        let window = self.windows.get(&id)?;
        window
            .active_tab()
            .reading_pdf()
            .filter(|pdf| pdf.viewer().is_some())
    }
}
