use super::*;

impl Strip {
    pub fn reveal(&mut self) {
        self.appeared = Some(Instant::now());
        self.show_active();
    }

    pub fn show_active(&mut self) {
        self.follow_active = true;
    }

    pub fn forget(&mut self, doc: DocId) {
        self.names.get_mut().remove(&doc);
        self.drawn.get_mut().remove(&doc);
    }

    /// Where tab `doc` was last drawn, from the strip's corner.
    pub fn drawn(&self, doc: DocId) -> Option<Rectangle> {
        self.drawn.borrow().get(&doc).copied()
    }

    /// Tabs `docs` arrive together with `lead`, which was carried over the
    /// row (a whole window's tabs joining it): each starts where
    /// `lead` was drawn and slides to its place.
    pub fn arrive_with(&self, lead: DocId, docs: &[DocId]) {
        let Some(from) = self.drawn(lead) else {
            return;
        };
        let mut drawn = self.drawn.borrow_mut();
        for &doc in docs {
            drawn.entry(doc).or_insert(from);
        }
    }

    /// Where the press under way began, in window coordinates.
    pub fn held_from(&self) -> Option<Point> {
        self.drag.get().map(|drag| drag.from)
    }

    /// Whether a picture of the carried tab's window is following it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn previewed(&self) -> bool {
        self.previewed.get()
    }

    /// How strongly the tabs' edges show now, from 0 to 1.
    #[cfg(any(test, feature = "test-support"))]
    pub fn edges(&self) -> f32 {
        self.edges.get()
    }

    /// A picture of the carried tab's window follows the pointer, or no
    /// longer: the tab's own small picture hides while it does.
    pub fn set_previewed(&self, previewed: bool) {
        self.previewed.set(previewed);
    }

    /// Whether any tab is still on its way to its place.
    #[cfg(any(test, feature = "test-support"))]
    pub fn sliding(&self) -> bool {
        self.moving.get()
    }

    /// A tab of another window is carried over this row, or no longer.
    pub fn set_incoming(&self, incoming: Option<Incoming>) {
        if incoming.is_none() {
            self.landing.set(None);
            self.incoming_strength.set(0.0);
            self.strength_moved.set(None);
        }
        self.incoming.replace(incoming);
    }

    /// How strongly the tab coming in shows now, from 0 to 1.
    #[cfg(any(test, feature = "test-support"))]
    pub fn incoming_strength(&self) -> f32 {
        self.incoming_strength.get()
    }

    /// Moves the incoming tab's strength on to `now`: true while it is
    /// still on its way.
    pub(super) fn firm_up(&self, now: Instant) -> bool {
        let Some(settled) = self
            .incoming
            .borrow()
            .as_ref()
            .map(|incoming| incoming.settled)
        else {
            return false;
        };
        let target = if settled { 1.0 } else { PASSING };
        let current = self.incoming_strength.get();
        let elapsed = self
            .strength_moved
            .replace(Some(now))
            .map_or(1.0 / 120.0, |before| {
                now.saturating_duration_since(before).as_secs_f32()
            });
        let next = if crate::ui::motion::reduced() {
            target
        } else {
            target + (current - target) * (-elapsed.max(1.0 / 240.0) / FIRM_UP).exp()
        };
        let next = if (next - target).abs() < 0.01 {
            target
        } else {
            next
        };
        self.incoming_strength.set(next);
        next != target
    }

    /// The tab carried over this row, if any.
    pub fn incoming(&self) -> Option<DocId> {
        self.incoming.borrow().as_ref().map(|incoming| incoming.doc)
    }

    /// Where the tab carried over this row goes if let go now.
    pub fn landing(&self) -> Option<usize> {
        self.landing.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drawn_name(&self, doc: DocId) -> Option<String> {
        self.names
            .borrow()
            .get(&doc)
            .map(|name| name.shortened.clone())
    }

    pub(super) fn label(&self, pill: &Pill, width: f32, font: iced::Font) -> String {
        let mut names = self.names.borrow_mut();
        let name = names.entry(pill.doc).or_default();
        if name.width != width
            || name.font != font
            || name.original != pill.name
            || name.folder != pill.folder
        {
            let shortened = if let Some(folder) = &pill.folder
                && width >= 112.
            {
                bar::fit_name_and_detail(&pill.name, folder, width, |s| bar::measure(s, 12.0, font))
                    .0
            } else {
                bar::fit_name(&pill.name, |name| bar::measure(name, 12.0, font) <= width)
            };
            *name = ShownName {
                original: pill.name.clone(),
                folder: pill.folder.clone(),
                shortened,
                width,
                font,
            };
        }
        name.shortened.clone()
    }

    pub(super) fn opacity(&self) -> f32 {
        if ui::motion::reduced() {
            return 1.0;
        }
        self.appeared.map_or(1.0, |start| {
            ui::motion::eased(start, Instant::now(), ui::motion::Glide::APPEAR)
        })
    }

    pub fn contains(&self, at: Point) -> bool {
        self.bounds.get().is_some_and(|bounds| bounds.contains(at))
    }

    /// The tab drag under way, if any.
    pub fn dragging(&self) -> Option<TabDrag> {
        self.drag.get()
    }

    /// Whether a press on the row waits for its release.
    #[cfg(any(test, feature = "test-support"))]
    pub fn pressing(&self) -> bool {
        self.pressed.get().is_some()
    }

    /// If tab `doc` is pulled out of the row and carried, ends
    /// that drag and says where its press began (window coordinates), for
    /// the app to land it as a let-go its row never heard.
    pub fn take_pulled(&self, doc: DocId) -> Option<Point> {
        let drag = self
            .drag
            .get()
            .filter(|drag| drag.doc == doc && drag.pulled)?;
        self.end_drag();
        Some(drag.from)
    }

    /// For tests: tab `doc`, pressed at `from`, is pulled out of
    /// the row and carried to `at`, as a drag the row follows.
    #[cfg(any(test, feature = "test-support"))]
    pub fn carry_pulled_for_test(&self, doc: DocId, from: Point, at: Point) {
        self.drag.set(Some(TabDrag {
            doc,
            from,
            at,
            grab: Vector::new(20.0, 12.0),
            size: Size::new(200.0, 28.0),
            lifted: true,
            pulled: true,
            out: true,
            slot: None,
        }));
    }

    /// Forgets a drag under way, as when its tab leaves the window.
    pub fn end_drag(&self) {
        self.drag.set(None);
        self.pressed.set(None);
        self.up_seen.set(false);
        self.previewed.set(false);
    }

    /// Keeps a drag under way to its own row, as in full screen, where no
    /// tab leaves its window: it may still be carried along the row, and
    /// the press it began with still ends as its click.
    pub(super) fn stay_in_row(&self) {
        if let Some(mut drag) = self.drag.get() {
            drag.pulled = false;
            drag.out = false;
            self.drag.set(Some(drag));
        }
    }

    /// Where a tab let go at `at` (window coordinates) goes among `count`
    /// tabs: the gap nearest the pointer, if it is over the row (with a
    /// little room above and below), or `None` to put it last.
    pub fn drop_index(&self, at: Point, count: usize, active: usize) -> Option<usize> {
        let bounds = self.bounds.get()?;
        if count == 0
            || at.y < bounds.y - INSET
            || at.y > bounds.y + bounds.height + INSET
            || at.x < bounds.x
            || at.x > bounds.x + bounds.width
        {
            return None;
        }
        let geometry = Geometry::new(bounds.width, count, active.min(count - 1), self);
        let along = at.x - bounds.x - INSET + geometry.scroll + geometry.pill / 2.0;
        Some(((along / (geometry.pill + GAP)).floor().max(0.0) as usize).min(count))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    None,
    Dirty,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Pill {
    pub doc: DocId,
    pub name: String,
    pub folder: Option<String>,
    pub closing: bool,
    pub badge: Badge,
    /// Where its page is in Split View, when the tab's place cannot say.
    pub page: Option<(SplitOrientation, Pane)>,
}

impl Pill {
    pub(super) fn full_name(&self) -> String {
        match &self.folder {
            Some(folder) => format!("{} — {folder}", self.name),
            None => self.name.clone(),
        }
    }
}

/// Add a short folder hint only where the window actually has namesakes.
/// Group borrowed paths once instead of scanning every tab for every title.
pub fn distinguish<'a>(
    pills: &mut [Pill],
    paths: impl Iterator<Item = Option<&'a std::path::Path>>,
) {
    if pills.len() < 2 {
        return;
    }
    let mut files: Vec<_> = paths
        .enumerate()
        .filter_map(|(index, path)| {
            let path = path?;
            Some((path.file_name()?, index, path))
        })
        .collect();
    files.sort_unstable_by_key(|item| item.0);
    for group in files
        .chunk_by(|a, b| a.0 == b.0)
        .filter(|items| items.len() > 1)
    {
        for &(_, index, file) in group {
            pills[index].folder =
                bar::open_menu::distinguishing_folder(file, group.iter().map(|item| item.2));
        }
    }
}
