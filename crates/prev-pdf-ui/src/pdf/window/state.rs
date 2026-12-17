use super::*;

impl PdfWindow {
    /// When the reading place may be kept as the title bar appears or goes
    /// (going into full screen or out of it), what is shown, to be kept
    /// only if the same was shown the frame before; `None` when the window
    /// is to start afresh at the top, as the installed build always did.
    ///
    /// Kept only in the one case where, after the viewer's own resize (it
    /// keeps the point at the top-left corner of its last recorded view on
    /// the page nearest it, `hit_nearest`), a page is certainly in view and
    /// the page counter, which Continuous takes from the pages in view, is
    /// one of them. All of these, read from the viewer as it is:
    ///
    /// - a document open, not in a slideshow, no zoom still being centred,
    ///   and a view recorded;
    /// - Continuous;
    /// - no page picked in the sidebar;
    /// - every page laid out, all of the same width (half a pixel);
    /// - the view not scrolled sideways (half a pixel);
    /// - the view's top at least a pixel short of the furthest the pages
    ///   can be scrolled at its height, so that the scroller cannot hold a
    ///   larger offset than the one shown;
    /// - the view's top at least a pixel above the bottom of the page the
    ///   resize keeps its place on.
    ///
    /// What is shown is the open document (a new one, read again from
    /// disk, is another), its latest edit, and its pages and their sizes
    /// and labels.
    pub fn place_to_keep(&self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        if self.in_slideshow() {
            return None;
        }
        let viewer = self.viewer()?;
        if !viewer.can_keep_place() {
            return None;
        }
        let mut shown = std::hash::DefaultHasher::new();
        // A document opened or read again is a new viewer, made while the
        // one before still exists, so at another address.
        (viewer as *const PdfViewer as usize).hash(&mut shown);
        self.save_generation.hash(&mut shown);
        for size in &viewer.info.page_sizes {
            (size.width.to_bits(), size.height.to_bits()).hash(&mut shown);
        }
        viewer.info.page_labels.hash(&mut shown);
        Some(shown.finish())
    }

    /// The notice the window shows: a passing one, or else the one that
    /// stays until dismissed.
    pub fn shown_notice(&self) -> Option<&str> {
        self.notice.as_deref().or(self.lasting_notice.as_deref())
    }

    /// A window for marking up an image, from `path`, a PDF made of it
    /// with `prev_pdf::image_document`. It shows one page fitted to the
    /// view with the markup bar, and never writes the file.
    pub fn set_live_text_enabled(&mut self, enabled: bool) -> Task<Message> {
        self.live_text_enabled = enabled;
        Task::batch([
            self.viewer_mut().map_or_else(Task::none, |v| {
                v.set_live_text_enabled(enabled).map(Message::Viewer)
            }),
            self.split_viewer.as_mut().map_or_else(Task::none, |s| {
                s.set_live_text_enabled(enabled).map(Message::SplitViewer)
            }),
        ])
    }

    pub fn set_selection_pill_enabled(&mut self, enabled: bool) {
        self.selection_pill_enabled = enabled;
    }

    pub fn dismiss_selection_pill(&mut self) {
        self.pill_dismissed = true;
    }

    pub(super) fn selection_pill_visible(&self) -> bool {
        if !self.selection_pill_enabled
            || self.pill_dismissed
            || self.image_mode
            || self.canvas_drop_hover.is_some()
            || self.page_commands_wait()
            || self.rename_in_progress()
            || self.menu.is_some()
            || self.overflow.is_some()
        {
            return false;
        }
        let Some(viewer) = self.viewer() else {
            return false;
        };
        viewer.selection_made_by_mouse()
            && !viewer.is_dragging_selection()
            && viewer.edit.tool == super::super::markup::Tool::Select
            && viewer.edit.text.is_none()
            && viewer.edit.field.is_none()
            && viewer.selection_pill_geometry().is_some()
    }

    pub(super) fn selection_pill_overlay<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Option<Element<'a, Message>> {
        use crate::ui::selection_pill::{self, PillAction, PillGlyph, PlacementInput};
        if !self.selection_pill_visible() {
            return None;
        }
        let geom = viewer.selection_pill_geometry()?;
        let hl = self.markup_tools.highlight_color;
        let hl_color = iced::Color::from_rgb8(hl[0], hl[1], hl[2]);
        let actions = vec![
            PillAction {
                glyph: PillGlyph::HighlightDot(hl_color),
                tip: "Highlight".to_owned(),
                on_press: Message::PillHighlight,
            },
            PillAction {
                glyph: if self.pill_copied {
                    PillGlyph::CopiedCheck
                } else {
                    PillGlyph::Icon(Icon::ContentCopy)
                },
                tip: "Copy ⌘C".to_owned(),
                on_press: Message::PillCopy,
            },
            PillAction {
                glyph: PillGlyph::Icon(Icon::StickyNote),
                tip: "Add Note".to_owned(),
                on_press: Message::PillNote {
                    page: geom.page,
                    point: geom.note_anchor,
                },
            },
            PillAction {
                glyph: PillGlyph::Icon(Icon::Search),
                tip: "Look Up ⌃⌘D".to_owned(),
                on_press: Message::PillLookUp,
            },
        ];

        let placement = selection_pill::place(PlacementInput {
            first_line: geom.first_line,
            last_line: geom.last_line,
            viewport: geom.viewport,
            column_right: geom.column_right,
            margin_edge: geom.margin_edge,
            button_count: actions.len(),
            pointer: geom.pointer,
        });
        let right_click = Some(Message::ContextMenu {
            x: geom.context_doc.0,
            y: geom.context_doc.1,
        });
        Some(selection_pill::overlay(
            placement,
            actions,
            self.modifiers.shift(),
            right_click,
        ))
    }

    /// Shows the page at `zoom` with the point at `fraction` of its size in
    /// the middle, instead of fitting it, once the document is open.
    pub fn start_at(&mut self, zoom: f32, fraction: (f32, f32)) {
        self.start_view = Some((zoom, fraction));
    }

    /// The zoom and the point of the page in the middle of the view, as
    /// fractions of its size, unless the page is fitted to the view.
    pub fn zoomed_center(&self) -> Option<(f32, (f32, f32))> {
        self.viewer().and_then(PdfViewer::zoomed_center)
    }

    /// Whether the page has any annotations.
    pub fn has_annotations(&self) -> bool {
        self.viewer().is_some_and(|v| {
            v.markup
                .values()
                .any(|markup| !markup.annotations.is_empty())
        })
    }

    /// The sidebar tab shown, if the sidebar is open.
    pub fn sidebar(&self) -> Option<Sidebar> {
        self.sidebar
    }

    /// Shows the assistant button pressed, or not.
    pub fn set_assistant_shown(&mut self, shown: bool) {
        self.assistant_shown = shown;
        // One panel at a time on the right: the assistant takes the
        // inspector's place.
        if shown {
            self.inspector = None;
        }
    }

    pub fn reading_bar_layout(&self) -> &ReadingBarLayout {
        &self.reading_bar
    }

    pub fn set_reading_bar_layout(&mut self, layout: ReadingBarLayout) {
        self.more_tools.clear();
        self.reading_bar = layout;
    }

    pub fn full_screen_bar_layout(&self) -> &FullScreenBarLayout {
        &self.full_screen_bar
    }

    pub fn set_full_screen_bar_layout(&mut self, layout: FullScreenBarLayout) {
        self.more_tools.clear();
        self.full_screen_bar = layout;
    }

    pub fn is_customizing(&self) -> bool {
        self.customizing.is_some() || self.markup_customizing.is_some()
    }

    /// True while a modal sheet, dialog, popover, or toolbar customizer owns
    /// pointer interaction and the top bar must not initiate window moves.
    pub fn blocks_title_bar_drag(&self) -> bool {
        self.blocks_split_command(false)
    }

    /// A choice in the open Split View group may adjust its own panes.
    /// Every other sheet, prompt and menu still blocks the change.
    pub fn blocks_split_command(&self, from_split: bool) -> bool {
        if self.reading.split_options && !from_split {
            return true;
        }
        let customizing_or_tips = self.is_customizing() || self.tips;
        customizing_or_tips
            || self.unsaved_prompt
            || self.signature_dialog.is_some()
            || self.redact_confirm.is_some()
            || self.export_dialog.is_some()
            || self.laser.options_open
            || self.name_popover.is_some()
            || (self.overflow.is_some()
                && !(from_split
                    && self.reading.open_panel()
                        == Some(crate::ui::reading::controls::Panel::Split)))
            || self.search_dropdown_shown()
    }

    pub fn can_delete_pages(&self) -> bool {
        self.viewer()
            .is_some_and(|v| v.selected_pages.len().max(1) < v.page_count())
    }

    pub fn can_paste_pages(&self) -> bool {
        pages_ui::has_copied_pages()
    }

    pub fn can_apply_redactions(&self) -> bool {
        self.notes
            .iter()
            .flat_map(|(_, annotations)| annotations)
            .any(|a| a.kind == prev_pdf::annotation::Kind::Redact)
    }

    pub fn can_crop(&self) -> bool {
        !self.image_mode && self.viewer().is_some_and(|v| v.edit.area.is_some())
    }

    pub fn can_customize_toolbar(&self) -> bool {
        !self.image_mode && matches!(self.state, State::Ready(_)) && !self.rename_in_progress()
    }

    pub fn can_print(&self) -> bool {
        self.print_available()
    }

    pub fn has_document(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    pub fn cancel_customizing(&mut self) {
        self.customizing = None;
        self.markup_customizing = None;
    }

    pub fn set_markup_layout(&mut self, layout: prev_store::settings::MarkupBar) {
        self.markup_layout = layout;
    }

    pub fn tab_strip_visible(&self) -> bool {
        self.slideshow.is_none()
            && (!matches!(self.state, State::Ready(_))
                || !component::floating_bars_enabled()
                || self.bars_shown())
    }

    pub fn set_tab_active(&mut self, active: bool) {
        self.tab_active = active;
        if !active {
            self.laser.clear_trail();
            self.close_context_menu();
        }
        if let Some(viewer) = self.viewer_mut() {
            viewer.set_tab_active(active);
        }
        if let Some(split) = self.split_viewer.as_mut() {
            split.set_tab_active(active);
        }
    }

    pub fn laser_duration(&self) -> prev_store::settings::LaserTrailDuration {
        self.laser.duration
    }

    pub fn laser_size(&self) -> prev_store::settings::LaserSize {
        self.laser.size
    }

    pub fn laser_active(&self) -> bool {
        self.laser.active
    }

    pub fn laser_color(&self) -> [u8; 3] {
        self.laser.color
    }

    pub fn laser_tail(&self) -> bool {
        self.laser.tail
    }

    pub fn canvas_id(&self) -> Id {
        self.canvas_id.clone()
    }

    pub fn laser_trail_len(&self) -> usize {
        self.laser.trail_len()
    }

    pub fn set_laser_demo_trail(&mut self, points: Vec<iced::Point>) {
        if !self.image_mode {
            self.laser.set_demo_trail(points);
        }
    }

    pub fn set_laser_demo_dot(&mut self, pos: iced::Point, wake_points: Vec<iced::Point>) {
        if !self.image_mode {
            self.laser.set_demo_dot(pos, wake_points);
        }
    }

    /// Shows the full screen button as the window is.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        if self.fullscreen != fullscreen {
            self.cancel_customizing();
            self.search_focused = false;
        }
        self.fullscreen = fullscreen;
    }

    pub fn search_focused(&self) -> bool {
        self.search_focused
    }

    pub fn inspector_shown(&self) -> bool {
        self.inspector.is_some()
    }

    /// The document, once open.
    pub fn document(&self) -> Option<&DocumentHandle> {
        self.viewer().map(|v| &v.handle)
    }

    /// Counts changes to the document, to tell whether any came after a
    /// point in time.
    pub fn edits(&self) -> u64 {
        self.save_generation + self.viewer().map_or(0, PdfViewer::figure_edits)
    }

    /// Whether an edit has been queued on the document thread whose reply has
    /// not returned yet and which no completed save has covered yet.
    pub fn has_unsaved_in_flight_edits(&self) -> bool {
        self.viewer().is_some_and(|viewer| {
            viewer.has_edits_in_flight() && viewer.edits_sent() > self.edits_covered_by_save
        })
    }

    pub fn share_status(&self) -> crate::share_macos::ShareStatus {
        // Text being typed and unacknowledged edits queued on the document
        // thread both wait for a write before Share hands the file over.
        let typing =
            self.is_typing_pdf_edit() || self.viewer().is_some_and(PdfViewer::circle_edit_owed);
        let in_flight = self.has_unsaved_in_flight_edits();
        crate::share_macos::ShareStatus {
            edited: self.save_generation
                + u64::from(self.viewer().is_some_and(PdfViewer::figures_dirty))
                + u64::from(typing)
                + u64::from(in_flight)
                + self.pending_note_colors as u64,
            saved: self.saved_generation,
            draft: self.rename_in_progress() || self.has_sibling_draft(),
            stale: self.exported_unwritten,
        }
    }

    pub fn take_escape_handled(&mut self) -> bool {
        std::mem::take(&mut self.escape_handled)
    }

    pub fn cancel_bookmark_rename(&mut self) -> bool {
        self.editing_bookmark.take().is_some()
    }

    /// Whether a text field is editing a bookmark, note or form.
    pub fn is_typing(&self) -> bool {
        if self.markup_customizing.is_some() {
            return true;
        }
        self.editing_bookmark.is_some() || self.is_typing_pdf_edit()
    }

    pub fn editing_note(&self) -> bool {
        self.viewer()
            .and_then(|viewer| viewer.edit.text.as_ref())
            .is_some_and(|edit| edit.annotation.kind == prev_pdf::annotation::Kind::Note)
    }

    pub(crate) fn is_typing_pdf_edit(&self) -> bool {
        self.viewer()
            .is_some_and(|v| v.edit.text.is_some() || v.edit.field.is_some())
    }

    /// The file the window shows.
    pub fn restore_reading_place(&mut self, place: Option<prev_store::places::Place>) {
        self.restore_place = place;
    }

    /// The paper and layout this file starts with when it opens on its own,
    /// not as another view of an open file. The layout is used only when
    /// no remembered place, the file's or its folder's, says otherwise.
    pub fn set_fresh_defaults(&mut self, paper: PaperMode, layout: ViewMode) {
        self.fresh_paper = paper;
        self.fresh_layout = layout;
    }

    /// Snapshot without consuming the ordinary reading-place or sidebar change.
    pub fn session_place(&self) -> Option<prev_store::places::Place> {
        let Some(viewer) = self.viewer() else {
            return self.restore_place;
        };
        let mut place = viewer
            .place_to_restore
            .or_else(|| viewer.current_reading_place())?;
        place.sidebar = sidebar_to_saved(self.permanent_sidebar());
        Some(place)
    }

    /// The worker has opened the file, but its first reply is still pending.
    pub fn opening_stamp(&self) -> Option<prev_pdf::worker::FileStamp> {
        match &self.state {
            State::Opening(handle) => handle.last_stamp(),
            _ => None,
        }
    }

    pub fn take_reading_place_change(&mut self) -> Option<prev_store::places::Place> {
        let saved_sidebar = sidebar_to_saved(self.permanent_sidebar());
        let sidebar_dirty = self.sidebar_place == SidebarPlace::Dirty;
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        if sidebar_dirty {
            self.sidebar_place = SidebarPlace::Clean;
        }
        let mut place = viewer.take_reading_place_change().or_else(|| {
            sidebar_dirty
                .then(|| viewer.current_reading_place())
                .flatten()
        })?;
        place.sidebar = saved_sidebar;
        Some(place)
    }

    /// Fallback for closing a window before a pending sidebar resize frame
    /// arrives so the user's sidebar toggle is still remembered.
    pub fn take_pending_sidebar_place(&mut self) -> Option<prev_store::places::Place> {
        if self.sidebar_place == SidebarPlace::Clean {
            return None;
        }
        let saved_sidebar = sidebar_to_saved(self.permanent_sidebar());
        let viewer = self.viewer()?;
        let mut place = viewer.current_reading_place()?;
        self.sidebar_place = SidebarPlace::Clean;
        place.sidebar = saved_sidebar;
        Some(place)
    }

    /// Before its tab moves to another window: the document goes back to
    /// the place it shows now once it is laid out there.
    pub fn carry_place(&mut self) {
        // Clicking another pane's header can move the release to a different tab.
        self.release_laser_controls();
        if let Some(viewer) = self.viewer_mut() {
            viewer.carry_place();
        }
    }

    pub fn forget_reading_place(&mut self) {
        self.restore_place = None;
        self.sidebar_place = SidebarPlace::Clean;
        if let Some(viewer) = self.viewer_mut() {
            viewer.place_to_restore = None;
            viewer.take_reading_place_change();
        }
    }

    /// The file as Cove last opened, reloaded or wrote it.
    pub fn file_stamp(&self) -> Option<prev_pdf::worker::FileStamp> {
        self.last_known_stamp
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Notes, for File > Share, that a whole-document PDF export is being
    /// asked for: Share stays off for this window until it closes.
    pub fn note_whole_export(&mut self) {
        self.exported_unwritten = true;
    }

    /// Marks an export as running until the returned guard is dropped.
    pub fn start_export(&self) -> ExportGuard {
        self.exports_running
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ExportGuard(Arc::clone(&self.exports_running))
    }

    pub fn has_exports_running(&self) -> bool {
        self.exports_running
            .load(std::sync::atomic::Ordering::SeqCst)
            > 0
    }

    pub fn save_failed(&self) -> bool {
        self.save_failed
    }

    pub fn set_notice(&mut self, notice: String) {
        self.shell.set_notice(notice);
    }

    /// Remembers an earlier file path whose version history could not be
    /// relocated on rename, so a later redaction still erases its backups.
    pub fn note_unrelocated_version_path(&mut self, path: PathBuf) {
        if !self.unrelocated_version_paths.contains(&path) {
            self.unrelocated_version_paths.push(path);
        }
    }

    pub fn load_version_cleanup(
        &mut self,
        store: &prev_store::versions::VersionStore,
        document: &Path,
    ) -> std::io::Result<()> {
        for path in store.pending_cleanup(document)? {
            self.note_unrelocated_version_path(path);
        }
        Ok(())
    }

    pub fn unrelocated_version_paths(&self) -> &[PathBuf] {
        &self.unrelocated_version_paths
    }

    /// The zoom, in view pixels per page point.
    pub fn zoom(&self) -> Option<f32> {
        self.viewer().map(|v| v.layout.zoom)
    }

    pub fn undo_state(&self) -> prev_chrome::undo::UndoState {
        self.viewer().map(PdfViewer::undo_state).unwrap_or_default()
    }

    /// Zooms to `zoom` around the middle of the view.
    pub fn zoom_to(&mut self, zoom: f32) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.live_reload_pending.is_some() {
            return Task::none();
        }
        let factor = zoom / viewer.layout.zoom.max(1e-3);
        let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
        self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
    }

    /// Whether a ⋯ menu is open.
    pub fn overflow_shown(&self) -> bool {
        self.overflow.is_some()
    }

    pub fn dismiss_overflow(&mut self) {
        self.close_overflow();
    }

    // The overflow of a customized toolbar may include a marking tool
    // alongside reading groups. They share the column to the left.
    pub(super) fn close_overflow_tool(&mut self) {
        if self.markup_option_in_more {
            self.menu = None;
            self.markup_option_in_more = false;
            self.markup_option_anchor = None;
            self.color_picker = None;
        }
    }

    pub(super) fn close_overflow(&mut self) {
        self.markup_extras.close();
        self.overflow = None;
        self.color_picker = None;
        self.close_overflow_tool();
        self.close_page_tools();
    }

    // Laser and Add Note change the active tool, not the pinned Page
    // Tools flyout beside More. Standalone tool menus still yield.
    pub(super) fn close_tool_palette(&mut self) {
        if self.overflow != Some(Bar::Main) || self.menu != Some(Menu::Pages) {
            self.menu = None;
        }
        self.color_picker = None;
    }

    pub(super) fn close_page_tools(&mut self) {
        if self.menu == Some(Menu::Pages) {
            self.menu = None;
        }
        self.page_tools_pinned = false;
    }

    pub fn markup_bar_shown(&self) -> bool {
        self.markup_bar
    }

    /// What the reading bar's page field shows: the number being typed,
    /// or else the current page.
    pub fn page_field_text(&self) -> Option<String> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        Some(
            self.page_input
                .clone()
                .unwrap_or_else(|| viewer.page_label(viewer.current)),
        )
    }

    /// The canvas, markup bar and dialogs, for an image window to place.
    pub fn markup_parts(&self) -> Option<MarkupParts<'_>> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let full = || Element::from(space().width(Fill).height(Fill));
        let overlay = if self.signature_dialog.is_some() {
            self.signature_dialog_view(full())
        } else if let Some(notice) = &self.notice {
            component::snackbar_above_bar(full(), notice, Message::DismissNotice, self.markup_bar)
        } else {
            space().into()
        };
        Some(MarkupParts {
            canvas: self.canvas(viewer, None),
            bar: self.markup_bar.then(|| self.markup_toolbar(viewer)),
            overlay,
        })
    }

    pub fn title(&self) -> Option<String> {
        self.viewer().and_then(|v| v.info.title.clone())
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn set_pointer_inside(&mut self, inside: bool) {
        self.pointer_inside = inside;
        if !inside {
            self.note_drag = None;
            self.leave_thumbnail_rail();
        }
    }

    /// Whether floating toolbars show: while the pointer is over the
    /// window, or something opened from them is still open.
    pub(super) fn bars_shown(&self) -> bool {
        if self.customizing.is_some() || self.markup_customizing.is_some() {
            return true;
        }
        self.pointer_inside
            || self.reading.split_options
            || self.laser.active
            || self.laser.options_open
            || self.menu.is_some()
            || self.overflow.is_some()
            || self.export_dialog.is_some()
            || self.redact_confirm.is_some()
            || self.signature_dialog.is_some()
            || self.unsaved_prompt
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some() || self.laser.options_open || self.reading.split_options
    }

    /// Whether thumbnails are being pressed or dragged, so the app sends
    /// the button's release wherever it happens.
    pub fn wants_release(&self) -> bool {
        self.thumbnail_drag.is_some() || self.note_drag.is_some()
    }

    pub fn in_slideshow(&self) -> bool {
        self.slideshow.is_some()
    }

    /// Whether a benchmark or fading laser trail wants a message on every frame.
    pub fn wants_frames(&self) -> bool {
        self.bench.as_ref().is_some_and(Bench::is_driving) || self.laser.wants_frames()
    }

    pub fn bench_frame(&mut self, now: std::time::Instant) -> Task<Message> {
        self.laser.prune(now);
        let Some(step) = self.bench.as_mut().and_then(|bench| bench.frame(now)) else {
            return Task::none();
        };
        match step {
            Step::ScrollBy(dy) => self.viewer_update(PdfMessage::ScrollBy { dx: 0.0, dy }),
            Step::Zoom(factor) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                let anchor = (viewer.view.width / 2.0, viewer.view.height / 2.0);
                self.viewer_update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
            }
            Step::Finish => {
                if let (Some(bench), State::Ready(viewer)) = (&self.bench, &self.state) {
                    let latencies: Vec<_> = viewer.tile_latencies.iter().copied().collect();
                    eprintln!("{}", bench.report(&latencies));
                }
                self.effects.push(Effect::Quit);
                Task::none()
            }
        }
    }

    pub fn set_device_scale(&mut self, scale: f32) -> Task<Message> {
        self.device_scale = scale;
        let primary = self.viewer_update(PdfMessage::DeviceScale(scale));
        let split = self.split_viewer_update(PdfMessage::DeviceScale(scale));
        Task::batch([primary, split])
    }

    pub fn notice(&self) -> Option<&str> {
        self.shell.notice()
    }

    pub fn dismiss_notice(&mut self, text: &str) {
        self.shell.dismiss_notice(text);
    }

    pub fn markup_tools(&self) -> prev_store::settings::MarkupTools {
        self.markup_tools
    }

    pub fn set_markup_tools(&mut self, tools: prev_store::settings::MarkupTools) {
        self.markup_tools = tools;
        if let State::Ready(viewer) = &mut self.state {
            viewer.edit.set_tools(tools);
        }
    }

    pub fn set_color_prefs(&mut self, prefs: ColorPrefs) {
        self.color_prefs = prefs;
    }

    pub fn is_image_mode(&self) -> bool {
        self.image_mode
    }
}
