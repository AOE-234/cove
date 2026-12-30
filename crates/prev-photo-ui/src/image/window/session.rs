use super::*;
use prev_store::places::{Place, SavedFit};

impl ImageWindow {
    /// Paths explicitly opened or visited by the user, excluding unvisited
    /// folder-discovered siblings so speculative neighbors stay out of
    /// already-open lookups and session restore, and pictures moved to Trash.
    pub fn opened_paths(&self) -> impl Iterator<Item = &Path> {
        self.items
            .iter()
            .filter(|item| {
                item.visited
                    && !(item.awaiting_restore && matches!(item.state, ItemState::Failed(_)))
            })
            .map(|item| item.path.as_path())
    }

    pub fn begin_session_restore(&mut self) {
        for item in &mut self.items {
            item.awaiting_restore = true;
        }
    }

    pub fn is_current_load(&self, index: usize, load: u64) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.load == load && matches!(item.state, ItemState::Loading))
    }

    pub fn current_file_available(&self) -> bool {
        !self.items[self.current].awaiting_restore
    }

    /// Only visited pictures with a known revision, in filmstrip order.
    pub fn session_files(&self) -> impl Iterator<Item = (&Path, prev_store::atomic::FileIdentity)> {
        self.order.iter().filter_map(|&index| {
            let item = &self.items[index];
            if !item.visited {
                return None;
            }
            Some((
                item.path.as_path(),
                item.known_revision.as_ref()?.snapshot()?,
            ))
        })
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn forget_reading_place(&mut self) {
        self.forgotten_view_size = Some((self.view.2, self.view.3));
    }

    pub fn changed_reading_place(&mut self, before: Option<Place>) -> Option<Place> {
        // A resize can clamp the scroll offset. After Clear Recents, wait for
        // new navigation before letting a layout change recreate the entry.
        if let Some(size) = &mut self.forgotten_view_size {
            let next = (self.view.2, self.view.3);
            if *size != next {
                *size = next;
                return None;
            }
        }
        let place = self.reading_place()?;
        if before? == place {
            return None;
        }
        self.forgotten_view_size = None;
        Some(place)
    }

    pub fn reading_place(&self) -> Option<Place> {
        let item = self.items.get(self.current)?;
        if item.awaiting_restore || item.size.is_none() || self.marked() {
            return None;
        }
        let (fit, zoom) = match self.fit {
            Fit::Fit => (SavedFit::Page, 1.),
            Fit::Width => (SavedFit::Width, 1.),
            Fit::Zoom(zoom) => (SavedFit::Fixed, zoom),
        };
        let (x, y) = self.scroll_place().unwrap_or_default();
        Some(Place {
            page: 0,
            x,
            y,
            zoom,
            fit: Some(fit),
            layout: Default::default(),
            sidebar: None,
            filmstrip: self.sidebar,
            sidebar_only: true,
        })
    }

    pub fn restore_filmstrip(&mut self, place: Place) {
        self.sidebar = place.filmstrip;
    }

    pub fn restore_reading_place(&mut self, place: Place) {
        self.restore_filmstrip(place);
        self.fit = match place.fit {
            Some(SavedFit::Width) => Fit::Width,
            Some(SavedFit::Fixed) => Fit::Zoom(place.zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM)),
            _ => Fit::Fit,
        };
        // The scroller takes its initial offset only once, when the first
        // decoded frame supplies real content bounds.
        self.view.0 = place.x;
        self.view.1 = place.y;
    }

    pub fn restore_session_view(&mut self, zoom: f32, x: f32, y: f32) -> Task<Message> {
        self.fit = Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        self.view.0 = x;
        self.view.1 = y;
        Task::batch([self.return_to(x, y), self.schedule()])
    }

    /// Adds another file from the same open request without moving any index
    /// already held by a decoder, editor or save task. `position` counts the
    /// photos of the request, some of which may be in the Trash by now.
    pub fn add_photo(&mut self, position: usize, path: PathBuf, source: Source) -> Task<Message> {
        let position = position.min(self.order.len());
        self.order.insert(position, self.items.len());
        self.items.push(Item::new(path, source));
        if self.items.len() == 2 {
            self.sidebar = true;
        }
        self.load_next()
    }

    /// Has the filmstrip accepted a thumbnail for this item?
    #[cfg(test)]
    pub fn has_thumbnail(&self, index: usize) -> bool {
        self.items
            .get(index)
            .is_some_and(|item| item.thumbnail.is_some())
    }

    pub(super) fn photo_position_of(&self, target: usize) -> Option<usize> {
        self.order.iter().position(|&index| index == target)
    }

    pub(super) fn photo_position(&self) -> usize {
        self.photo_position_of(self.current).unwrap()
    }

    pub(super) fn step_photo(&mut self, step: isize) -> Task<Message> {
        if step != 0 {
            self.travel_dir = step.signum();
        }
        // The last photo has gone to the Trash and the window is closing.
        if self.order.is_empty() {
            return Task::none();
        }
        let position = self
            .photo_position()
            .saturating_add_signed(step)
            .min(self.order.len() - 1);
        self.select(self.order[position])
    }

    /// The paths in the order the window shows them (its "1 of N" order),
    /// which after folder discovery is not the order of `Message::Select`'s
    /// item numbers: use `index_of` or `index_at` to get one of those.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.order
            .iter()
            .map(|&index| self.items[index].path.as_path())
    }

    /// The item number `Message::Select` takes for `path`, matched by its
    /// spelling first, then by the file it names. Only pictures still in
    /// the window count: one moved to Trash keeps its item but is gone.
    pub fn index_of(&self, path: &Path) -> Option<usize> {
        let live = || self.order.iter().copied();
        live()
            .find(|&index| self.items[index].path == path)
            .or_else(|| {
                let file = prev_store::paths::canonical(path);
                live().find(|&index| prev_store::paths::canonical(&self.items[index].path) == file)
            })
    }

    /// The item number `Message::Select` takes for the picture shown at
    /// `position` (0 is "1 of N").
    pub fn index_at(&self, position: usize) -> Option<usize> {
        self.order.get(position).copied()
    }

    /// The file at `path` as this window read or last wrote it, if it shows it.
    pub fn file_identity(&self, path: &Path) -> Option<prev_store::atomic::FileIdentity> {
        let mut shown = self.order.iter().map(|&index| &self.items[index]);
        shown
            .find(|item| item.path == path)?
            .known_revision
            .as_ref()?
            .snapshot()
    }

    /// The path of item number `index`, as `Message::Loaded` numbers items.
    pub fn item_path(&self, index: usize) -> Option<&Path> {
        self.items.get(index).map(|item| item.path.as_path())
    }

    /// The image shown, for agents: where it is in the window, its size,
    /// and its pixels as edited so far; `None` while it loads.
    pub fn shown_image(&self) -> Option<ShownImage> {
        let shown = self.shown()?;
        // Edits not yet drawn in full are drawn from the editor, so a
        // picture taken right after an edit shows it.
        let pending = shown
            .editor
            .as_ref()
            .filter(|editor| editor.generation != shown.kept_generation);
        let pixels = match (&shown.image.svg, pending) {
            (Some(svg), _) => Pixels::Svg(svg.clone()),
            (None, Some(editor)) => Pixels::Edits(
                Arc::new(std::sync::Mutex::new(Some(Box::new(editor.render_full())))),
                editor.output_size(),
            ),
            (None, None) => shown.current_pixels()?,
        };
        let (width, height) = match &pixels {
            Pixels::Raster(frame) => (frame.width, frame.height),
            Pixels::Edits(_, size) | Pixels::Opened(size, _) => *size,
            Pixels::Svg(_) => (shown.image.width, shown.image.height),
        };
        Some(ShownImage {
            index: self.photo_position_of(self.current)?,
            count: self.order.len(),
            width,
            height,
            frames: shown.image.frames.len().max(1),
            pixels,
        })
    }

    /// Shows the assistant button pressed, or not.
    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the place
        // of the inspector or Adjust Color.
        if shown {
            self.panel = None;
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
    }

    /// Whether the window shows a panel of its own on the right, which the
    /// app's assistant would otherwise share the side with.
    pub fn has_side_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// The panel shown beside the image, if any.
    pub fn panel(&self) -> Option<Panel> {
        self.panel
    }

    pub fn sidebar_shown(&self) -> bool {
        self.sidebar
    }

    pub fn current_path(&self) -> &Path {
        &self.items[self.current].path
    }

    pub fn set_device_scale(&mut self, scale: f32) -> Task<Message> {
        self.device_scale = scale;
        Task::batch([self.schedule(), self.markup_device_scale(scale)])
    }

    pub(super) fn shown(&self) -> Option<&Shown> {
        self.item_shown(self.current)
    }

    pub(super) fn shown_mut(&mut self, index: usize) -> Option<&mut Shown> {
        match &mut self.items.get_mut(index)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub fn placement(&self) -> Option<Placement> {
        // Like PDF and Markdown, the photo keeps clear of a Folder Bar at the bottom.
        self.place(self.fit, self.view, self.folder.clearance())
    }

    pub(super) fn split_placement(&self) -> Option<Placement> {
        let pane = self.split_pane.as_ref()?;
        self.place(pane.fit, pane.view, 0.)
    }

    fn place(&self, fit: Fit, view: (f32, f32, f32, f32), bottom: f32) -> Option<Placement> {
        let item = self.items.get(self.current)?;
        let (width, height) = item
            .size
            .or_else(|| self.last_shown.as_ref().map(|(_, size)| *size))?;
        Some(view::placement(
            (width as f32, height as f32),
            self.finer(),
            (view.2, view.3),
            fit,
            self.is_svg(),
            bottom,
        ))
    }

    /// How many pixels sharpening made of each of the photo's own, across.
    pub(super) fn finer(&self) -> f32 {
        let editor = self.shown().and_then(|shown| shown.editor.as_ref());
        editor.map_or(1, |e| e.stack.finer(e.source_size())) as f32
    }
}
