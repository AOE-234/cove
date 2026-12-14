//! Moving a tab out of its window (wish 144): pulled out of the tab row and
//! let go over another Cove window of the same kind, it joins that window;
//! let go anywhere else, it gets a window of its own there, over its own
//! window's page too when that window keeps other tabs (wish 184).
//!
//! The tab itself moves: the same `Tab` value, with its document, its
//! unsaved edits, undo history, save state and document thread. Nothing is
//! written, read again or reopened, so no edit can be left behind or reach
//! another file, and the file is never open twice. Everything the app keeps
//! about a document is addressed by its `DocId`, which does not change, so
//! saves, shares, close waits and agent requests under way follow it.
//!
//! What stays behind is what iced keeps in the old window's widgets: how
//! far the document was scrolled. A PDF goes back to its page, zoom and
//! point the way it does when reopened at its reading place; a Markdown
//! page or a zoomed photo is scrolled back once its new window is there.
use super::*;

/// Room between the top of a new window and the pointer, so that a tab let
/// go becomes a window held by its top bar, under the pointer.
pub(super) const GRAB_TOP: f32 = 20.0;

/// How far a moved tab was scrolled, for the views iced builds afresh in
/// its new window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Carry {
    Markdown(f32),
    Photo(f32, f32),
}

/// How far above or below another window's tab row a tab carried over it
/// still counts as over the row.
pub(super) const ROW_REACH: f32 = 12.0;

/// What is under the pointer where a tab is carried or let go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Under {
    /// The tab row of a Cove window that takes the tab, at this point of
    /// that window.
    Takes(window::Id, iced::Point),
    /// The tab's own window, in front there: over its page, with other
    /// tabs left in it, the tab gets a window of its own (wish 184);
    /// elsewhere on it the tab stays where it was.
    Own,
    /// A Cove window showing a choice, a sheet or a menu, or closing: the
    /// tab stays where it was.
    Busy,
    /// No Cove window, one of another kind, or one away from its tab row:
    /// the tab gets a window of its own there.
    Nothing,
}

/// Where a moved tab goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Destination {
    /// A window of its own, its top-left corner at this point of the
    /// screen (or where the system puts new windows, if unknown).
    NewWindow(Option<iced::Point>),
    /// Another window, at this place among its tabs, or last.
    Window(window::Id, Option<usize>),
    /// Dock without changing the receiving window’s active document.
    Companion(window::Id),
}

impl Prev {
    /// Tab `doc` of window `id` was pulled out of the tab row and let go at
    /// `to`; its press began at `from`. Both are in window `id`'s
    /// coordinates.
    pub(super) fn drag_tab_out(
        &mut self,
        id: window::Id,
        doc: DocId,
        from: iced::Point,
        to: iced::Point,
    ) -> Task<Message> {
        // A full-screen window may fill its own vacant side. No tab may
        // detach or move across windows in full screen.
        #[cfg(target_os = "macos")]
        if let Some(win) = self.windows.get(&id).filter(|w| w.fullscreen) {
            return match win.vacant_at(to) {
                Some(ticket) if self.locate(doc).is_some_and(|(owner,_)| owner == id) =>
                    self.fill_pane(ticket, doc),
                _ => Task::none(),
            };
        }
        // Let go on a card another PDF window shows for it (wish 172): it
        // does what the card says.
        let screen = self
            .windows
            .get(&id)
            .and_then(|window| window.position)
            .map(|corner| iced::Point::new(corner.x + to.x, corner.y + to.y));
        #[cfg(target_os = "macos")]
        let indicated = self
            .windows
            .get_mut(&id)
            .and_then(|win| win.file_split.take());
        let (dropped, on_card) = self.tab_dropped(doc, screen);
        self.end_new_window_card();
        if on_card {
            self.clear_incoming();
            self.close_preview();
            return dropped;
        }
        if self.own_thumbnail_target(id, doc, to) {
            // If an insert was blocked, never detach or split the tab as
            // a fallback for dropping it over a page gap.
            self.clear_incoming();
            self.close_preview();
            return dropped;
        }
        #[cfg(target_os = "macos")]
        if let Some(ticket) = self.windows.get(&id).and_then(|w| w.vacant_at(to))
            && self.over_own_page(id, doc, to) {
            self.clear_incoming();
            self.close_preview();
            return Task::batch([dropped, self.fill_pane(ticket, doc)]);
        }
        #[cfg(target_os = "macos")]
        if let Some(edge) = self.pair_drop(id, doc, to) {
            self.clear_incoming();
            self.close_preview();
            if indicated.is_some_and(|h| h.ready(Some(edge), Some(doc), paired::edge_now())) {
                return Task::batch([dropped, self.split_carried_tab(id, doc, edge)]);
            }
            return dropped;
        }
        // Let go away from every tab row, with a tab of a window that
        // keeps others: the picture under the pointer stays until the new
        // window opens there (wish 170). Otherwise it goes now.
        let opens_window = self
            .drag_preview
            .as_ref()
            .is_some_and(|preview| preview.doc == doc && preview.visible && preview.ready)
            && self
                .windows
                .get(&id)
                .is_some_and(|window| window.tabs.len() > 1);
        let count = self.windows.len();
        let task = Task::batch([dropped, self.let_go(id, doc, from, to)]);
        self.clear_incoming();
        if opens_window && self.windows.len() > count {
            Task::batch([task, self.await_preview_window()])
        } else {
            self.close_preview();
            task
        }
    }

    fn let_go(
        &mut self,
        id: window::Id,
        doc: DocId,
        from: iced::Point,
        to: iced::Point,
    ) -> Task<Message> {
        if self.locate(doc).map(|(owner, _)| owner) != Some(id) || !self.can_move_tab(doc) {
            return Task::none();
        }
        let source = &self.windows[&id];
        let screen = source
            .position
            .map(|corner| iced::Point::new(corner.x + to.x, corner.y + to.y));
        let under = match screen {
            Some(screen) => self.window_under(screen, id, source.kind),
            None if iced::Rectangle::new(iced::Point::ORIGIN, source.size).contains(to) => {
                Under::Own
            }
            None => Under::Nothing,
        };
        match under {
            // A window showing a choice or a sheet keeps it in view: the
            // tab stays where it was. So does one let go over its own
            // window, the front window there, away from its page or as its
            // only tab, as the click that began the drag left it, whatever
            // window may be behind.
            Under::Busy => Task::none(),
            Under::Own if !self.over_own_page(id, doc, to) => Task::none(),
            Under::Takes(target, local) => {
                let window = &self.windows[&target];
                // Where the gap opened for it, or else the nearest one.
                let index = window
                    .strip
                    .landing()
                    .filter(|_| window.strip.incoming() == Some(doc))
                    .or_else(|| {
                        window
                            .strip
                            .drop_index(local, window.tabs.len(), window.active)
                    });
                self.move_tab(doc, Destination::Window(target, index))
            }
            // Wish 184, the reader: "What about pulling a tab out on its own
            // window? And dropping it there can it open a new window?"
            // Over its own window's page, it does, as anywhere else.
            Under::Own | Under::Nothing => {
                // The new window's top bar is under the pointer, as far in
                // from its left as the tab was in from the old window's.
                let grab = iced::Vector::new(from.x.clamp(0.0, source.size.width), GRAB_TOP);
                let corner =
                    screen.map(|at| iced::Point::new(at.x - grab.x, (at.y - grab.y).max(0.0)));
                if source.tabs.len() == 1 {
                    // Its window's only tab: the window goes there, as
                    // macOS moves a window whose last tab is dragged out.
                    return corner.map_or_else(Task::none, |corner| window::move_to(id, corner));
                }
                self.move_tab(doc, Destination::NewWindow(corner))
            }
        }
    }

    /// Tab `doc` of window `id`, pulled out of its row, is carried over
    /// `at` (window `id`'s coordinates), held `grab` in from its corner, or
    /// no longer (`None`). The tab row of the front Cove window there, if
    /// it would take the tab, opens a gap for it; every other closes up.
    pub(super) fn carry_tab(
        &mut self,
        id: window::Id,
        doc: DocId,
        at: Option<iced::Point>,
        grab: iced::Vector,
    ) -> Task<Message> {
        if self.windows.get(&id).is_some_and(|w| w.fullscreen) { return Task::none(); }
        let over = at
            .filter(|_| self.locate(doc).map(|(owner, _)| owner) == Some(id))
            .filter(|_| self.can_move_tab(doc))
            .and_then(|at| {
                let source = &self.windows[&id];
                let corner = source.position?;
                let screen = iced::Point::new(corner.x + at.x, corner.y + at.y);
                match self.window_under(screen, id, source.kind) {
                    Under::Takes(target, local) => Some((target, local.x - grab.x)),
                    _ => None,
                }
            });
        let name = self
            .tab(doc)
            .map(|tab| tab.content.title())
            .unwrap_or_default();
        let screen = at.and_then(|at| {
            let corner = self.windows.get(&id)?.position?;
            Some(iced::Point::new(corner.x + at.x, corner.y + at.y))
        });
        let preview = self.follow_preview(id, doc, screen, over.is_some());
        let cards = self.tab_drop_moved(id, doc, screen, over.is_some());
        // Over its own window's page: the card saying it opens in a new
        // window there (wish 184), the picture following the pointer faded
        // so the card shows through it, as over another window's cards.
        let own = at.is_some_and(|at| {
            self.over_own_page(id, doc, at) && !self.own_thumbnail_target(id, doc, at)
        });
        #[cfg(target_os = "macos")]
        let cards = {
            let edge = at
                .filter(|_| own && !self.window_drop.as_ref().is_some_and(|d| d.cancelled))
                .and_then(|point| self.pair_drop(id, doc, point));
            let wake = self.windows.get_mut(&id).map_or_else(Task::none, |win| {
                win.track_edge(id, edge, Some(doc), self.settings.edge_split_delay)
            });
            Task::batch([cards, wake])
        };
        if own {
            self.new_window_card = Some(id);
            #[cfg(target_os = "macos")]
            prev::drag_preview_macos::set_faded(true);
        } else {
            self.end_new_window_card();
        }
        for (&window_id, window) in &self.windows {
            let incoming = over
                .filter(|&(target, _)| target == window_id)
                .map(|(_, left)| tabs::Incoming {
                    doc,
                    name: name.clone(),
                    left,
                    // A tab carried over a row joins it wherever let go
                    // there (wish 164).
                    settled: true,
                    group: Vec::new(),
                });
            if incoming.is_some() || window.strip.incoming().is_some() {
                window.strip.set_incoming(incoming);
            }
        }
        Task::batch([preview, cards])
    }

    /// Wish 184: whether tab `doc` of window `id`, pulled out of its row
    /// and at `at` (window `id`'s coordinates), is over its own window's
    /// page, below its tab row, where letting go gives it a window of its
    /// own. Only with other tabs left in that window, not in full screen,
    /// not while that window shows a choice, a sheet or a menu, and only
    /// where that window is the front Cove window.
    pub(super) fn over_own_page(&self, id: window::Id, doc: DocId, at: iced::Point) -> bool {
        let Some(window) = self.windows.get(&id) else {
            return false;
        };
        if window.tabs.len() < 2
            || window.fullscreen
            || self.locate(doc).map(|(owner, _)| owner) != Some(id)
            || !self.can_move_tab(doc)
            || self.window_busy(id)
        {
            return false;
        }
        let Some(row) = window.strip.bounds.get() else {
            return false;
        };
        if !iced::Rectangle::new(iced::Point::ORIGIN, window.size).contains(at)
            || at.y < row.y + row.height
        {
            return false;
        }
        window.position.is_none_or(|corner| {
            let screen = iced::Point::new(corner.x + at.x, corner.y + at.y);
            self.window_under(screen, id, window.kind) == Under::Own
        })
    }

    /// The Open in New Window card goes, and the picture following the
    /// pointer shows fully again (wish 184).
    pub(super) fn end_new_window_card(&mut self) {
        if self.new_window_card.take().is_some() {
            #[cfg(target_os = "macos")]
            prev::drag_preview_macos::set_faded(false);
        }
    }

    /// Whether window `id` shows its tab row: with two tabs or more, and
    /// with one while another Cove window of its kind is open, so that tab
    /// can be dragged into that window and back (wish 164). Not in full
    /// screen with one tab, where no tab leaves its window.
    pub(super) fn shows_tab_row(&self, id: window::Id) -> bool {
        let Some(window) = self.windows.get(&id) else {
            return false;
        };
        let document = |window: &Window| {
            window
                .tabs
                .iter()
                .any(|tab| matches!(tab.content, Content::Document(_)))
        };
        window.tabs.len() > 1
            || window.tabs.len() == 1
                && window.kind != Kind::Single
                && !window.fullscreen
                && document(window)
                && self.windows.iter().any(|(&other, partner)| {
                    other != id
                        && partner.kind == window.kind
                        && !partner.closing_native
                        && document(partner)
                })
    }

    /// The Cove windows, front to back, in the order they last had the
    /// focus, then any never focused.
    fn front_to_back(&self) -> Vec<window::Id> {
        let mut order = Vec::new();
        for id in self
            .focus_order
            .iter()
            .rev()
            .chain(self.windows.keys())
            .copied()
        {
            if self.windows.contains_key(&id) && !order.contains(&id) {
                order.push(id);
            }
        }
        order
    }

    /// Whether window `id` holds documents whose tabs may join another
    /// window: not a single-file window, not one closing.
    fn mergeable(&self, id: window::Id) -> bool {
        self.windows.get(&id).is_some_and(|window| {
            window.kind != Kind::Single
                && !window.closing_native
                && window
                    .tabs
                    .iter()
                    .any(|tab| matches!(tab.content, Content::Document(_)))
        })
    }

    /// Whether Window > Merge All Windows has windows to merge: two of one
    /// kind or more.
    pub(super) fn can_merge_windows(&self) -> bool {
        [Kind::Reading, Kind::Viewer].into_iter().any(|kind| {
            self.windows
                .iter()
                .filter(|&(&id, window)| window.kind == kind && self.mergeable(id))
                .count()
                > 1
        })
    }

    /// Window > Merge All Windows (wish 164): every Cove window's tabs join
    /// window `into`, after its own, window by window from front to back,
    /// and the emptied windows close. PDFs and Markdown or photos keep to
    /// their own windows, as a tab dragged between them does: the other
    /// kind gathers in its front window. Each tab moves as one dragged
    /// does, edits and place and all; one that may not move now (asking
    /// about unsaved edits, being renamed, in full screen) stays where it
    /// is. The tab shown in `into` stays shown.
    pub(super) fn merge_all_windows(&mut self, into: window::Id) -> Task<Message> {
        let order = self.front_to_back();
        let mut tasks = Vec::new();
        for kind in [Kind::Reading, Kind::Viewer] {
            let windows: Vec<_> = order
                .iter()
                .copied()
                .filter(|&id| {
                    self.windows
                        .get(&id)
                        .is_some_and(|window| window.kind == kind)
                        && self.mergeable(id)
                })
                .collect();
            let target = if windows.contains(&into) {
                into
            } else {
                match windows.first() {
                    Some(&front) => front,
                    None => continue,
                }
            };
            if self.window_busy(target) || self.windows[&target].fullscreen && target != into {
                continue;
            }
            let shown = self.active(target);
            for source in windows.into_iter().filter(|&id| id != target) {
                let docs: Vec<_> = self.windows[&source]
                    .tabs
                    .iter()
                    .map(|tab| tab.id)
                    .collect();
                for doc in docs {
                    if self.can_move_tab(doc) && !self.window_busy(target) {
                        tasks.push(self.move_tab(doc, Destination::Window(target, None)));
                    }
                }
            }
            if let Some(shown) = shown
                && self.active(target) != Some(shown)
            {
                tasks.push(self.select(target, shown));
            }
        }
        if tasks.is_empty() {
            return Task::none();
        }
        // Each move brings its target forward; the window the command came
        // from ends in front, as the one the reader is looking at.
        Task::batch(tasks).chain(tools::bring_forward(into))
    }

    /// No tab is carried over any window's row any more.
    pub(super) fn clear_incoming(&mut self) {
        for window in self.windows.values() {
            if window.strip.incoming().is_some() {
                window.strip.set_incoming(None);
            }
        }
    }

    /// Whether tab `doc` may move now: not while it, its window or Cove is
    /// closing or quitting, while it waits on a choice about unsaved edits,
    /// while it is being renamed, in full screen or under Settings.
    pub(super) fn can_move_tab(&self, doc: DocId) -> bool {
        let Some((id, index)) = self.locate(doc) else {
            return false;
        };
        let window = &self.windows[&id];
        #[cfg(target_os = "macos")]
        let customizing_share = window.share_customizer_open;
        #[cfg(not(target_os = "macos"))]
        let customizing_share = false;
        let renaming = match &window.tabs[index].content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.rename_in_progress(),
            Content::Document(_) => false,
            Content::Start(_) => true,
        };
        !window.closing_native
            && !window.fullscreen
            && !window.settings_open
            && !customizing_share
            && !renaming
            && !self.quit_in_progress()
            && !self.closing.contains_key(&doc)
            && !self.close_prompts.contains_key(&doc)
            && !self.window_closing(id)
    }

    /// Whether window `id` is waiting to close, or asking first.
    fn window_closing(&self, id: window::Id) -> bool {
        self.closing
            .values()
            .any(|wait| wait.scope == Scope::Window(id))
            || self
                .close_prompts
                .values()
                .any(|scope| *scope == Scope::Window(id))
    }

    /// What is under `screen`, where a tab of window `source` (of `kind`)
    /// is carried or let go: the front Cove window there decides, as it is
    /// the one the reader sees; a window behind it never gets the tab. Another
    /// window takes it only over its tab row. Windows are taken front to
    /// back in the order they last had the focus; a window in full screen
    /// is on a space of its own, not here.
    pub(super) fn window_under(
        &self,
        screen: iced::Point,
        source: window::Id,
        kind: Kind,
    ) -> Under {
        let order = self
            .focus_order
            .iter()
            .rev()
            .chain(self.windows.keys())
            .copied();
        let mut seen = Vec::new();
        for id in order {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            let Some(window) = self.windows.get(&id) else {
                continue;
            };
            let Some(corner) = window.position else {
                continue;
            };
            if window.fullscreen
                || !window.native_open
                || !iced::Rectangle::new(corner, window.size).contains(screen)
                // A window the reader cannot see (behind another app's, minimized,
                // or on another desktop) takes no tab either.
                || (id != source && !self.shown_at_pointer(id, source))
            {
                continue;
            }
            if id == source {
                return Under::Own;
            }
            if self.window_busy(id) {
                return Under::Busy;
            }
            let local = iced::Point::new(screen.x - corner.x, screen.y - corner.y);
            let takes = kind != Kind::Single
                && window.kind == kind
                && matches!(window.active_tab().content, Content::Document(_))
                && window.strip.bounds.get().is_some_and(|row| {
                    local.x >= row.x
                        && local.x <= row.x + row.width
                        && local.y >= row.y - ROW_REACH
                        && local.y <= row.y + row.height + ROW_REACH
                });
            return if takes {
                Under::Takes(id, local)
            } else {
                Under::Nothing
            };
        }
        Under::Nothing
    }

    /// Whether window `id` is busy: closing, or showing a choice, a sheet,
    /// a dialog, a menu or Settings, which a tab arriving in front would
    /// cover (an unsaved grade's recovery choices among them).
    pub(super) fn window_busy(&self, id: window::Id) -> bool {
        self.window_busy_for_split(id, false)
    }

    pub(super) fn window_busy_for_split(&self, id: window::Id, from_split: bool) -> bool {
        let Some(window) = self.windows.get(&id) else {
            return true;
        };
        let showing = match &window.active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.blocks_split_command(from_split),
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images.blocks_split_command(from_split),
            Content::Document(Document {
                markdown: Some(markdown),
                ..
            }) => markdown.blocks_split_command(from_split),
            _ => false,
        };
        window.closing_native
            || self.keyboard_layer(id, window) != KeyboardLayer::Reader
            || showing
            || self.window_closing(id)
            || window.tabs.iter().any(|tab| {
                self.closing.contains_key(&tab.id) || self.close_prompts.contains_key(&tab.id)
            })
    }

    /// Moves tab `doc` to `destination` and shows it there. The source
    /// window, if this was its last tab, closes: nothing is left in it to
    /// write.
    pub(super) fn move_tab(&mut self, doc: DocId, destination: Destination) -> Task<Message> {
        if !self.can_move_tab(doc) {
            return Task::none();
        }
        let Some((source, index)) = self.locate(doc) else {
            return Task::none();
        };
        if let Destination::Window(target, _) | Destination::Companion(target) = destination
            && (target == source || self.window_busy(target))
        {
            return Task::none();
        }
        // As a switch to another tab does: typing goes into the document,
        // gestures and popovers end.
        let settle = self.settle_leaving(doc);
        let carry = self.carry(doc);

        let window = self.windows.get_mut(&source).unwrap();
        window.strip.end_drag();
        let mut tab = window.tabs.remove(index);
        window.strip.forget(doc);
        window.confirmed_photo_closes.retain(|kept| *kept != doc);
        let emptied = window.tabs.is_empty();
        if !emptied {
            if index < window.active || index == window.active && index == window.tabs.len() {
                window.active -= 1;
            }
            let active = window.active;
            let inside = window.pointer_inside;
            window.tabs[active].set_pointer_inside(inside);
            window.tabs[active].set_pdf_active(true);
            window.strip.show_active();
        }
        let size = window.size;
        // A new window shows its page once it knows its title bar; one
        // that learns it later builds its page afresh, at the top. The
        // new window's is the same as this one's.
        let title_bar = window.title_bar;
        let device_scale = window.device_scale;

        let mut tasks = vec![settle];
        match destination {
            Destination::Companion(target) => {
                let window = self.windows.get_mut(&target).unwrap();
                tab.set_fullscreen(window.fullscreen);
                tab.set_pointer_inside(window.pointer_inside);
                tab.set_pdf_active(true);
                window.tabs.push(tab);
                if window.tabs.len() == 2 { window.strip.reveal(); }
                #[cfg(target_os = "macos")]
                tasks.push(self.sync_title_bar(target, false));
                tasks.push(tools::bring_forward(target));
                if let Some(carry) = carry { tasks.push(self.return_to(doc, carry)); }
            }
            Destination::Window(target, at) => {
                if let Some(old) = self.active(target) {
                    tasks.push(self.settle_leaving(old));
                }
                let window = self.windows.get_mut(&target).unwrap();
                window.active_tab_mut().set_pdf_active(false);
                let one = window.tabs.len() == 1;
                let at = at.unwrap_or(window.tabs.len()).min(window.tabs.len());
                tab.set_fullscreen(window.fullscreen);
                tab.set_pointer_inside(window.pointer_inside);
                tab.set_pdf_active(true);
                window.tabs.insert(at, tab);
                window.active = at;
                if one {
                    window.strip.reveal();
                } else {
                    window.strip.show_active();
                }
                #[cfg(target_os = "macos")]
                tasks.push(self.sync_title_bar(target, false));
                tasks.push(tools::bring_forward(target));
                if let Some(carry) = carry {
                    tasks.push(self.return_to(doc, carry));
                }
            }
            Destination::NewWindow(corner) => {
                tab.set_fullscreen(false);
                tab.set_pointer_inside(true);
                tab.set_pdf_active(true);
                let (_, min_size) = window_sizes(&tab.content, self.recent().len());
                let mut window = Window::new(tab, size);
                window.position = corner;
                window.kept_frame = true;
                window.focus_on_open = true;
                window.title_bar = title_bar;
                window.device_scale = device_scale;
                let platform = platform_settings();
                #[cfg(target_os = "macos")]
                let platform = PlatformSpecific {
                    title_hidden: window.integrated_reading_bar(),
                    ..platform
                };
                let (id, opened) = window::open(window::Settings {
                    size,
                    position: corner.map_or_else(window::Position::default, |corner| {
                        window::Position::Specific(corner)
                    }),
                    min_size,
                    platform_specific: platform,
                    // Windows with markup that would be lost ask first.
                    exit_on_close_request: false,
                    icon: window_icon(),
                    ..window::Settings::default()
                });
                self.windows.insert(id, window);
                if let Some(carry) = carry {
                    self.carried.insert(doc, carry);
                }
                tasks.push(opened.map(Message::WindowOpened));
            }
        }
        if emptied {
            tasks.push(self.close_empty_window(source));
        } else {
            #[cfg(target_os = "macos")]
            tasks.push(self.sync_title_bar(source, false));
        }
        Task::batch(tasks)
    }

    /// Moves tab `doc` to place `to` among its window's tabs (wish 165).
    /// The tab shown stays shown; nothing else about any tab changes.
    pub(super) fn reorder_tab(&mut self, doc: DocId, to: usize) -> Task<Message> {
        let Some((id, from)) = self.locate(doc) else {
            return Task::none();
        };
        let window = self.windows.get_mut(&id).unwrap();
        let to = to.min(window.tabs.len() - 1);
        if from == to {
            return Task::none();
        }
        let shown = window.tabs[window.active].id;
        let tab = window.tabs.remove(from);
        window.tabs.insert(to, tab);
        window.active = window
            .tabs
            .iter()
            .position(|tab| tab.id == shown)
            .unwrap_or(to);
        Task::none()
    }

    /// What the views of tab `doc` keep that its new window's will not,
    /// noted before it moves. A PDF keeps it itself.
    pub(super) fn carry(&mut self, doc: DocId) -> Option<Carry> {
        if let Some(pdf) = self.pdf_mut(doc) {
            pdf.carry_place();
            return None;
        }
        if let Some(markdown) = self.markdown_mut(doc) {
            return Some(Carry::Markdown(markdown.scroll_place()));
        }
        self.images_mut(doc)
            .and_then(|images| images.scroll_place())
            .map(|(x, y)| Carry::Photo(x, y))
    }

    /// Scrolls tab `doc` back to where it was before it moved.
    pub(super) fn return_to(&self, doc: DocId, carry: Carry) -> Task<Message> {
        let Some(Content::Document(document)) = self.tab(doc).map(|tab| &tab.content) else {
            return Task::none();
        };
        match carry {
            Carry::Markdown(y) => document
                .markdown
                .as_ref()
                .map_or_else(Task::none, |markdown| {
                    markdown
                        .return_to(y)
                        .map(move |message| Message::Markdown(doc, message))
                }),
            Carry::Photo(x, y) => document.images.as_ref().map_or_else(Task::none, |images| {
                images
                    .return_to(x, y)
                    .map(move |message| Message::Image(doc, message))
            }),
        }
    }

    /// Window `id` has opened, or learned its title bar: tabs moved into
    /// it go back to where they were scrolled. Not before the title bar is
    /// known, as the page is built afresh when it is.
    pub(super) fn arrived(&mut self, id: window::Id) -> Task<Message> {
        let Some(window) = self.windows.get(&id) else {
            return Task::none();
        };
        if window.title_bar <= 0.0 {
            return Task::none();
        }
        let docs: Vec<_> = window.tabs.iter().map(|tab| tab.id).collect();
        Task::batch(docs.into_iter().filter_map(|doc| {
            let carry = self.carried.remove(&doc)?;
            Some(self.return_to(doc, carry))
        }))
    }

    /// Window `id` has no tab left: Cove lets it go now and closes it,
    /// with nothing in it to write or ask about.
    fn close_empty_window(&mut self, id: window::Id) -> Task<Message> {
        let Some(window) = self.windows.remove(&id) else {
            return Task::none();
        };
        debug_assert!(window.tabs.is_empty());
        self.focus_order.retain(|&other| other != id);
        if self.focused == Some(id) {
            self.focused = self.focus_order.last().copied();
        }
        prev_frame_timing::remove(id);
        #[cfg(target_os = "macos")]
        forget_paced_window(id);
        #[cfg(target_os = "macos")]
        if let Some(surface) = window.surface {
            prev::dnd::set_surface_blocked(surface, false);
        }
        window::close(id)
    }
}

#[cfg(test)]
#[path = "tab_move_tests.rs"]
mod tests;
