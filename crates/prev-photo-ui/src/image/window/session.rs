use super::*;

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

    pub fn restore_session_view(&mut self, zoom: f32, x: f32, y: f32) -> Task<Message> {
        self.fit = Fit::Zoom(zoom.clamp(view::MIN_ZOOM, view::MAX_ZOOM));
        self.view.0 = x;
        self.view.1 = y;
        Task::batch([self.return_to(x, y), self.schedule()])
    }

    /// Adds another file from the same open request without moving any index
    /// already held by a decoder, editor or save task.
    pub fn add_photo(&mut self, position: usize, path: PathBuf, source: Source) -> Task<Message> {
        self.order.insert(position, self.items.len());
        self.items.push(Item::new(path, source));
        if self.items.len() == 2 {
            self.sidebar = true;
        }
        self.load_next()
    }

    /// Has the filmstrip accepted a thumbnail for this item?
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
            (None, None) => Pixels::Raster(shown.current_frame()?),
        };
        let (width, height) = match &pixels {
            Pixels::Raster(frame) => (frame.width, frame.height),
            Pixels::Edits(_, size) => *size,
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
        match &self.items.get(self.current)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub(super) fn shown_mut(&mut self, index: usize) -> Option<&mut Shown> {
        match &mut self.items.get_mut(index)?.state {
            ItemState::Loaded(shown) => Some(shown),
            _ => None,
        }
    }

    pub fn placement(&self) -> Option<Placement> {
        let item = self.items.get(self.current)?;
        let (width, height) = item
            .size
            .or_else(|| self.last_shown.as_ref().map(|(_, size)| *size))?;
        let image = (width as f32, height as f32);
        let viewport = (self.view.2, self.view.3);
        let zoom_view = if self.fit == Fit::Fit {
            ((viewport.0 - 48.).max(1.), (viewport.1 - 48.).max(1.))
        } else {
            viewport
        };
        let zoom = if matches!(item.source, Source::Svg) && self.fit == Fit::Fit {
            let window_fit = (zoom_view.0 / image.0.max(1.0)).min(zoom_view.1 / image.1.max(1.0));
            let long_side = image.0.max(image.1);
            let target = if long_side <= 128.0 {
                let integer_fit = window_fit.floor().max(1.0);
                (256.0 / long_side).floor().min(integer_fit).max(1.0)
            } else {
                window_fit
            };
            target.clamp(view::MIN_ZOOM, view::MAX_ZOOM)
        } else {
            view::resolve_zoom(self.fit, image, zoom_view)
        };
        Some(view::place(image, zoom, viewport))
    }
}
