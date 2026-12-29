use super::*;

pub struct Tab {
    pub id: DocId,
    pub content: Content,
    pub notice: Option<String>,
    pub assistant: Option<assistant::Panel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Reading,
    Viewer,
    Single,
}

impl Kind {
    pub fn of(content: &Content) -> Self {
        match content {
            Content::Document(Document { pdf: Some(pdf), .. }) if !pdf.is_image_mode() => {
                Self::Reading
            }
            Content::Document(Document {
                images: Some(_), ..
            })
            | Content::Document(Document {
                markdown: Some(_), ..
            }) => Self::Viewer,
            // A restored inactive tab has a verified kind, but no viewer yet.
            Content::Document(Document {
                kind: Ok(Some(FileKind::Pdf)),
                pdf: None,
                ..
            }) => Self::Reading,
            Content::Document(Document {
                kind: Ok(Some(FileKind::Markdown | FileKind::Image(_) | FileKind::Svg)),
                pdf: None,
                ..
            }) => Self::Viewer,
            _ => Self::Single,
        }
    }
}

/// Only the front layer takes Tab. The reader may still have a
/// focused field under a dialog so it resumes in the same place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyboardLayer {
    Reader,
    Held,
    MarkdownPrompt,
    Settings,
    Share,
    Combine,
    Prompt,
}

/// What a window's own right-click menu was opened on.
#[derive(Debug, Clone)]
pub(super) enum WindowMenuTarget {
    Start(start::Target),
    /// The ▾ beside Start's Open Both (Open 3, …) button.
    StartSeveral,
    Tab(DocId),
    /// Paste, with files copied in Finder.
    Files(paste_files::Menu),
}

/// The commands of a Start file's or a tab's right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowPick {
    Open,
    /// Opens the files picked on Start together, in this way.
    OpenSeveral(settings::OpenSeveral),
    Reveal,
    Remove,
    Trash,
    CloseTab,
    CloseOtherTabs,
    /// What Paste does with files copied in Finder.
    Paste,
    NewWindow,
    AddPages,
    Combine,
}

/// A Start file's or a tab's open right-click menu, at a window point.
#[derive(Debug, Clone)]
pub struct WindowMenu {
    pub(super) at: iced::Point,
    pub(super) target: WindowMenuTarget,
}

pub struct Window {
    pub(super) tab_scope: iced::widget::Id,
    /// The open right-click menu over a Start file or a tab.
    pub menu: Option<WindowMenu>,
    /// Escape just closed that menu, so the Escape that follows is spent.
    pub(super) menu_escaped: bool,
    // A live window always has at least one tab, and active indexes it.
    pub tabs: Vec<Tab>,
    pub(super) active: usize,
    pub comparison_state: Option<paired::ComparisonState>,
    pub companion_bounds: std::cell::Cell<iced::Rectangle>,
    /// Which page of a pair a zoom means.
    pub(super) pointed: ui::reading::split::Pointed,
    pub(super) previous_pdf: Option<DocId>,
    pub kind: Kind,
    pub fullscreen: bool,
    /// The native surface pointer, used to match drag events to windows.
    pub surface: Option<usize>,
    pub(super) last_edited: Option<(usize, bool)>,
    pub(super) last_dnd_blocked: Option<(usize, bool)>,
    pub drag_hover: bool,
    pub drag_accepted: bool,
    // Local files and outgoing pages use explicit cards. Text and
    // markup stamps retain their own destinations.
    pub(super) file_hover: Option<(DocId, iced::Point, usize)>,
    pub(super) drag_rails: bool,
    pub file_split: Option<paired::Hold>,
    pub strip: tabs::Strip,
    pub(super) closing_native: bool,
    pub(super) confirmed_photo_closes: Vec<DocId>,
    pub(super) device_scale: f32,
    pub(super) pointer_inside: bool,
    /// The keys this window last heard were held, as for ⌘-click and ⇧-click
    /// on the Start screen's files. A window left behind by a
    /// shortcut can hear of a key the one in front has not.
    pub(super) modifiers: Modifiers,
    pub native_open: bool,
    pub focus_on_open: bool,
    pub settings_open: bool,
    pub share_customizer_open: bool,
    pub size: Size,
    /// Where the window sits on the screen, once known (only window
    /// geometry: a document opened from Start takes Start's place).
    pub position: Option<iced::Point>,
    /// Last ordinary frame before the display expanded into a full-screen space.
    pub(super) windowed_frame: Option<(Size, Option<iced::Point>)>,
    /// The window took its frame from the Start window it replaced, so it
    /// is not shrunk to fit the monitor afterwards.
    pub kept_frame: bool,
    /// The height of the system title bar over the window's content.
    pub title_bar: f32,
}

impl Window {
    pub fn new(tab: Tab, size: Size) -> Self {
        Self {
            tab_scope: iced::widget::Id::unique(),
            menu: None,
            kind: Kind::of(&tab.content),
            tabs: vec![tab],
            active: 0,
            comparison_state: None,
            companion_bounds: Default::default(),
            pointed: Default::default(),
            previous_pdf: None,
            fullscreen: false,
            surface: None,
            last_edited: None,
            last_dnd_blocked: None,
            drag_hover: false,
            drag_accepted: false,
            file_hover: None,
            drag_rails: false,
            file_split: None,
            strip: tabs::Strip::default(),
            closing_native: false,
            confirmed_photo_closes: Vec::new(),
            device_scale: 1.0,
            pointer_inside: true,
            modifiers: Modifiers::empty(),
            native_open: false,
            focus_on_open: false,
            settings_open: false,
            share_customizer_open: false,
            menu_escaped: false,
            size,
            position: None,
            windowed_frame: None,
            kept_frame: false,
            title_bar: 0.0,
        }
    }

    pub fn active_tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub(super) fn active_markdown(&self) -> Option<&MarkdownWindow> {
        match &self.active_tab().content {
            Content::Document(doc) => doc.markdown.as_deref(),
            _ => None,
        }
    }

    pub fn active_tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub(super) fn clear_file_drag(&mut self) {
        self.drag_hover = false;
        self.drag_accepted = false;
        self.file_hover = None;
        self.drag_rails = false;
        self.file_split = None;
        if let Some(paired::ComparisonState::Choosing(choice)) = &mut self.comparison_state {
            choice.hovering = false;
        }
        // Switching tabs or opening Settings during the drag can hide the
        // receiving PDF. It must not keep a card or insertion line on return.
        for tab in &mut self.tabs {
            if let Content::Document(Document { pdf: Some(pdf), .. }) = &mut tab.content {
                pdf.drag_over(None);
            }
        }
    }

    // The same measured canvas places and hit-tests centre cards and
    // split targets, including when a sidebar takes part of the window.
    fn below_toolbar(&self) -> iced::Rectangle {
        let top = self
            .strip
            .bounds
            .get()
            .map_or(self.title_bar, |r| r.y + r.height)
            .max(54.);
        iced::Rectangle {
            x: 0.,
            y: top,
            width: self.size.width,
            height: (self.size.height - top).max(0.),
        }
    }

    pub(super) fn card_area(&self) -> iced::Rectangle {
        self.document_area().unwrap_or_else(|| self.below_toolbar())
    }

    pub fn document_area(&self) -> Option<iced::Rectangle> {
        let Content::Document(d) = &self.active_tab().content else {
            return None;
        };
        d.drop_area()?.intersection(&self.below_toolbar())
    }

    pub fn card_bounds(&self) -> iced::Rectangle {
        let area = self.card_area();
        pdf_window::join_card_bounds(area.size()) + iced::Vector::new(area.x, area.y)
    }

    /// Every document window can host tabs of any supported format.
    pub(super) fn accepts_tabs(&self) -> bool {
        self.kind != Kind::Single
            && self
                .tabs
                .get(self.active)
                .is_some_and(|tab| matches!(tab.content, Content::Document(_)))
    }

    pub fn integrated_reading_bar(&self) -> bool {
        self.accepts_tabs() || matches!(self.active_tab().content, Content::Start(_))
    }

    /// Tells every tab which keys are down, hidden ones too: the shortcut
    /// that hides a tab is let go of over the next one.
    pub(super) fn set_modifiers(&mut self, modifiers: Modifiers) {
        self.modifiers = modifiers;
        for tab in &mut self.tabs {
            tab.set_modifiers(modifiers);
        }
    }

    /// The button came up, or the window went behind, where neither page saw.
    pub(super) fn interrupt_hand_drags(&self) {
        for tab in &self.tabs {
            if let Content::Document(document) = &tab.content
                && let Some(viewer) = document.pdf.as_ref().and_then(|pdf| pdf.viewer())
            {
                viewer.interrupt_hand_drag();
            }
        }
    }

    pub fn show_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        for tab in &mut self.tabs {
            tab.set_fullscreen(fullscreen);
        }
    }
}

impl Tab {
    pub(super) fn pdf_mut(&mut self) -> Option<&mut PdfWindow> {
        let Content::Document(document) = &mut self.content else {
            return None;
        };
        document.pdf.as_deref_mut()
    }

    pub(super) fn set_fullscreen(&mut self, fullscreen: bool) {
        if let Content::Document(document) = &mut self.content {
            document.set_fullscreen(fullscreen);
        }
    }

    pub(super) fn set_pointer_inside(&mut self, inside: bool) {
        if let Content::Document(document) = &mut self.content {
            document.set_pointer_inside(inside);
        }
    }

    pub(super) fn set_modifiers(&mut self, modifiers: Modifiers) {
        if let Content::Document(document) = &mut self.content {
            document.set_modifiers(modifiers);
        }
    }

    pub(super) fn enter(&mut self, fullscreen: bool, pointer_inside: bool, modifiers: Modifiers) {
        self.set_fullscreen(fullscreen);
        self.set_pointer_inside(pointer_inside);
        self.set_modifiers(modifiers);
        self.set_pdf_active(true);
    }

    pub(super) fn set_pdf_active(&mut self, active: bool) {
        if let Some(pdf) = self.pdf_mut() {
            pdf.set_tab_active(active);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Tab,
    Window(window::Id),
    Quit,
}

pub struct CloseWait {
    pub ticket: u64,
    pub scope: Scope,
}

pub enum Content {
    Start(start::Start),
    Document(Document),
}

impl Content {
    pub fn title(&self) -> String {
        match self {
            Self::Document(document) => {
                let path = document.shown_path();
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            Self::Start(_) => "Cove".to_owned(),
        }
    }
}

pub struct Document {
    pub path: PathBuf,
    pub kind: Result<Option<FileKind>, String>,
    pub pdf: Option<Box<PdfWindow>>,
    pub images: Option<Box<ImageWindow>>,
    pub markdown: Option<Box<MarkdownWindow>>,
    pub markdown_outputs: usize,
    /// The note beside this one that its open text size box is for.
    pub size_beside: Option<DocId>,
}

macro_rules! on_reader {
    ($doc:expr, $var:ident => $body:expr) => {{
        if let Some($var) = $doc.pdf.as_deref() {
            Some($body)
        } else if let Some($var) = $doc.images.as_deref() {
            Some($body)
        } else if let Some($var) = $doc.markdown.as_deref() {
            Some($body)
        } else {
            None
        }
    }};
    (mut $doc:expr, $var:ident => $body:expr) => {{
        if let Some($var) = $doc.pdf.as_deref_mut() {
            $body;
        }
        if let Some($var) = $doc.images.as_deref_mut() {
            $body;
        }
        if let Some($var) = $doc.markdown.as_deref_mut() {
            $body;
        }
    }};
}
pub(super) use on_reader;

impl Document {
    /// The file at `path` before a reader is opened for it.
    pub fn new(path: PathBuf, kind: Result<Option<FileKind>, String>) -> Self {
        Self {
            path,
            kind,
            pdf: None,
            images: None,
            markdown: None,
            markdown_outputs: 0,
            size_beside: None,
        }
    }

    /// Why its file is not all its window shows, and what to do about it.
    pub fn file_gap(&self) -> Option<String> {
        if let Some(images) = self.images.as_deref() {
            return images.file_gap().map(image_window::Gap::text);
        }
        self.pdf
            .as_deref()
            .map_or_else(|| self.markdown.as_deref()?.file_gap(), PdfWindow::file_gap)
    }

    pub fn folder(&self) -> Option<&ui::reading::folder::Folder> {
        on_reader!(self, r => &r.folder)
    }

    pub(super) fn folder_mut(&mut self) -> Option<&mut ui::reading::folder::Folder> {
        if let Some(r) = self.pdf.as_deref_mut() {
            return Some(&mut r.folder);
        }
        if let Some(r) = self.images.as_deref_mut() {
            return Some(&mut r.folder);
        }
        self.markdown.as_deref_mut().map(|r| &mut r.folder)
    }

    pub(super) fn folder_blocked(&self) -> bool {
        self.pdf
            .as_ref()
            .is_some_and(|p| p.rename_in_progress() || p.waiting_rename_target().is_some())
            || self.images.as_ref().is_some_and(|i| i.folder_blocked())
            || self.markdown.as_ref().is_some_and(|m| m.folder_blocked())
    }

    /// A title or a probed format is not permission to act on a path.
    fn file_available(&self) -> bool {
        self.pdf.is_some()
            || self.markdown.is_some()
            || self
                .images
                .as_ref()
                .is_some_and(|images| images.current_file_available())
    }

    pub fn shown_path(&self) -> &Path {
        if let Some(images) = &self.images {
            images.current_path()
        } else if let Some(markdown) = &self.markdown {
            markdown.path()
        } else {
            &self.path
        }
    }

    pub(super) fn drop_area(&self) -> Option<iced::Rectangle> {
        on_reader!(self, r => r.drop_area())
    }

    pub(super) fn set_fullscreen(&mut self, fullscreen: bool) {
        on_reader!(mut self, r => r.set_fullscreen(fullscreen));
    }

    fn set_modifiers(&mut self, modifiers: Modifiers) {
        on_reader!(mut self, r => r.set_modifiers(modifiers));
    }

    pub(super) fn set_pointer_inside(&mut self, inside: bool) {
        on_reader!(mut self, r => r.set_pointer_inside(inside));
    }

    pub(super) fn set_recent_files(&mut self, entries: Vec<(String, PathBuf)>) {
        on_reader!(mut self, r => r.set_recent_files(entries.clone()));
    }

    pub(super) fn set_laser_prefs(
        &mut self,
        color: [u8; 3],
        tail: bool,
        gravity: bool,
        duration: settings::LaserTrailDuration,
        size: settings::LaserSize,
    ) {
        on_reader!(mut self, r => r.set_laser_prefs(color, tail, gravity, duration, size));
    }

    pub(super) fn set_split_orientation_pref(&mut self, orientation: settings::SplitOrientation) {
        on_reader!(mut self, r => if !r.split_view_active() {
            r.set_split_orientation_pref(orientation);
        });
    }

    pub(super) fn split_orientation(&self) -> Option<settings::SplitOrientation> {
        on_reader!(self, r => r.split_orientation())
    }

    pub(super) fn apply_reading_control(&mut self, control: ReadingControl) {
        if let Some(reading) = self.reading_mut() {
            let _ = reading.update(control);
        }
        if let Some(images) = &mut self.images {
            images.sync_reading();
        }
    }

    pub(super) fn reading_mut(&mut self) -> Option<&mut prev::ui::reading::controls::Reading> {
        if let Some(pdf) = &mut self.pdf {
            Some(&mut pdf.reading)
        } else if let Some(md) = &mut self.markdown {
            Some(&mut md.reading)
        } else {
            self.images.as_mut().map(|images| &mut images.reading)
        }
    }

    pub(super) fn set_color_prefs(&mut self, prefs: pdf_window::ColorPrefs) {
        if let Some(pdf) = &mut self.pdf {
            pdf.set_color_prefs(prefs.clone());
        }
        if let Some(images) = &mut self.images {
            images.set_color_prefs(prefs);
        }
    }

    pub(super) fn set_markup_tools(&mut self, tools: settings::MarkupTools) {
        if let Some(pdf) = &mut self.pdf {
            pdf.set_markup_tools(tools);
        }
        if let Some(images) = &mut self.images {
            images.set_markup_tools(tools);
        }
    }

    pub(super) fn set_selection_pill_enabled(&mut self, enabled: bool) {
        if let Some(pdf) = &mut self.pdf {
            pdf.set_selection_pill_enabled(enabled);
        }
        if let Some(md) = &mut self.markdown {
            md.set_selection_pill_enabled(enabled);
        }
    }

    pub(super) fn has_side_panel(&self) -> bool {
        on_reader!(self, r => r.has_side_panel()).unwrap_or(false)
    }

    pub(super) fn set_assistant_shown(&mut self, shown: bool) {
        on_reader!(mut self, r => r.set_assistant_shown(shown));
    }

    /// Refresh the menu without checking the file on every event. Sharing
    /// itself still checks the file's identity with share_status.
    pub(super) fn held_share_status(&self) -> prev::share_macos::ShareStatus {
        if let Some(images) = &self.images {
            images.held_share_status()
        } else if let Some(markdown) = &self.markdown {
            markdown.held_share_status()
        } else {
            self.share_status()
        }
    }

    pub(super) fn share_status(&self) -> prev::share_macos::ShareStatus {
        on_reader!(self, r => r.share_status()).unwrap_or_default()
    }

    pub(super) fn dismiss_notice(&mut self, notice: &str) {
        on_reader!(mut self, r => r.dismiss_notice(notice));
    }

    pub(super) fn tab_strip_visible(&self) -> bool {
        on_reader!(self, r => r.tab_strip_visible()).unwrap_or(false)
    }

    pub(super) fn search_drop_down_open(&self) -> bool {
        self.pdf
            .as_ref()
            .is_some_and(|pdf| pdf.search_drop_down_open())
            || self
                .markdown
                .as_ref()
                .is_some_and(|md| md.search_drop_down_open())
    }

    pub(super) fn blocks_shortcut_input(&self) -> bool {
        on_reader!(self, r => r.blocks_shortcut_input()).unwrap_or(false)
    }

    pub(super) fn wants_frames(&self, now: std::time::Instant) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|md| md.find_focusing(now))
    }
}

impl Prev {
    pub(super) fn for_each_doc_mut(&mut self, mut f: impl FnMut(&mut Document)) {
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content {
                f(document);
            }
        }
    }

    pub(super) fn for_each_pdf_mut(&mut self, mut f: impl FnMut(DocId, &mut PdfWindow)) {
        for tab in self
            .windows
            .values_mut()
            .flat_map(|window| &mut window.tabs)
        {
            if let Content::Document(document) = &mut tab.content
                && let Some(pdf) = document.pdf.as_deref_mut()
            {
                f(tab.id, pdf);
            }
        }
    }

    pub(super) fn save_settings_if_writable(&mut self) {
        if self.settings_unreadable {
            return;
        }
        // Only the message of an earlier failed save is out of date now.
        let said = (!self.settings_write.failed).then(|| self.settings_error.take());
        self.save_settings();
        if self.settings_error.is_none() {
            self.settings_error = said.flatten();
        }
    }

    pub(super) fn apply_shell_prefs<O>(
        &self,
        shell: &mut prev::ui::reading::shell::ReaderShell<O>,
    ) {
        shell.split_orientation = self.settings.split_orientation;
        shell.reading.speed = self.settings.scroll_speed;
        shell.reading.mode = self.settings.linked_scroll_mode;
        shell.set_laser_prefs(
            self.settings.laser_color,
            self.settings.laser_tail,
            self.settings.laser_gravity,
            self.settings.laser_trail_duration,
            self.settings.laser_size,
        );
        shell.recent_files = self.recent_menu_entries();
    }
}

impl Content {
    pub fn share_path(&self, covered: bool) -> Option<&Path> {
        match self {
            Self::Document(doc) if !covered && doc.file_available() => Some(doc.shown_path()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    FolderFiles(DocId, PathBuf, std::sync::Arc<[PathBuf]>),
    /// The pause before the next file is read ahead is over, or it is read.
    FolderAhead(u64, Option<Option<image_window::FittedPayload>>),
    FolderPicture(
        DocId,
        PathBuf,
        Option<(start::preview::Key, start::preview::Picture)>,
    ),
    PreferencesWritten(std::thread::ThreadId),
    #[cfg(feature = "public-updates")]
    Updates(updates::Event),
    RestoreSession(bool),
    SessionChecked(u64, Vec<Option<FileKind>>),
    ReadingPlaceDue(DocId, u64),
    FilesProbed(u64, Vec<tab_open::Probed>, bool),
    External(External),
    Strip(window::Id, tabs::StripMessage),
    Pair(window::Id, DocId, DocId, pdf_window::PaneAction),
    Choose(paired::Ticket, paired::Choice),
    /// The window a carried tab came from, drawn for its picture.
    DragPreviewShot(u64, window::Screenshot),
    /// That picture, shrunk and ready to show.
    DragPreviewReady(u64, Option<drag_preview::Thumbnail>),
    /// A picture that waited too long for its new window.
    DragPreviewExpired(u64),
    /// A window dragged toward another window's pages looks at the pointer
    /// again.
    WindowDropTick(u64),
    /// The window moved by its top bar, drawn for the picture that flies
    /// into the tab it becomes, and that picture ready.
    WindowDropShot(window::Id, u64, window::Screenshot),
    WindowDropPicture(window::Id, u64, Option<drag_preview::Thumbnail>),
    /// A frame for windows fading or gliding and pictures flying.
    MotionTick,
    /// The recent files a slow read found, and which read it was.
    RecentFilesRead(u64, Option<Vec<start::RecentFile>>),
    WindowOpened(window::Id),
    SurfaceKnown(window::Id, Option<usize>),
    TitleBarMeasured(window::Id, f32),
    /// The user double-clicked prev's strip under a transparent title bar.
    TitleBarDoubleClicked(window::Id),
    WindowClosed(window::Id),
    /// The window manager or a shortcut asked to close a window.
    CloseRequested(window::Id),
    Resized(window::Id, Size),
    /// Where a window now sits on the screen.
    Moved(window::Id, Option<iced::Point>),
    /// Whether a window is full screen, asked after it resizes: the window
    /// manager can change it with its own keys.
    ModeKnown(window::Id, window::Mode),
    /// The size of the monitor a new window opened on, if known.
    MonitorSize(window::Id, Option<Size>),
    /// The pointer moved, reported while a drag may leave its window.
    PointerMoved(window::Id, iced::Point),
    /// A file dropped through the windowing system rather than prev's own
    /// drag and drop.
    FileDropped(window::Id, PathBuf),
    /// A notice has shown for NOTICE_TIME.
    NoticeExpired(DocId, String),
    /// The target captured on release and its asynchronously decoded payload.
    DropDecodedTargeted(
        DocId,
        DropPlace,
        prev::drag::Action,
        prev::drag::Dropped,
        bool,
        pdf_window::DropTarget,
    ),
    PagesArrived(DocId, pdf_window::OutgoingPages, bool),
    ScaleFactor(window::Id, f32),
    Frame,
    StartView(window::Id, prev_store::settings::StartView),
    StartKind(window::Id, start::Kind),
    StartMove(window::Id, start::Move),
    StartQuery(window::Id, String),
    /// The filter field gained or lost keyboard focus.
    StartSearchFocus(window::Id, bool),
    /// The person clicked into Start's filter or pressed ⌘F for it.
    StartSearchEngaged(window::Id),
    StartClearFilter(window::Id),
    StartHover(window::Id, PathBuf, bool),
    /// The pointer itself moved over a recent file.
    StartPointed(window::Id, PathBuf),
    StartPress(window::Id, PathBuf),
    StartDrag(window::Id, Vec<(String, Vec<u8>)>),
    /// A ⌘-click or ⇧-click on a recent file picks it, as do
    /// its selection circle and, while files are picked, a plain click
    ///.
    StartPick(window::Id, PathBuf, start::Pick),
    /// A click on Start's empty space lets go of the files picked.
    StartLetGo(window::Id),
    StartScrolled(window::Id, f32),
    StartViewport(window::Id, f32),
    StartOpenSelected(window::Id, String, start::Kind, start::Target),
    StartClear(window::Id),
    StartBarPressed(window::Id),
    /// A right-click on a Start file, at a window point.
    StartContext(window::Id, start::Target, iced::Point),
    /// A command chosen from a window's Start or tab menu, or `None` when
    /// the menu closes without one.
    WindowMenu(window::Id, Option<WindowPick>),
    WindowMenuEscape(window::Id),
    /// Files copied in Finder were pasted, or could not be used after all.
    FilesPasted(paste_files::Found),
    PasteRefused(DocId, String),
    StartPreview(
        start::preview::Key,
        start::preview::Cancel,
        Option<start::preview::Picture>,
    ),
    /// Time to look again at the files of the rows the start windows show.
    StartRecheck,
    /// Periodic tick to check open PDFs for clean external on-disk replacements.
    /// Shared 600 ms file-watch ticker for open PDF, Photo, and SVG tabs.
    PdfWatchTick,
    /// Shared frame timer driving sidebar edge scrolling during a
    /// Finder/Desktop file drag over the PDF page thumbnails.
    ThumbDragScrollTick,
    /// What that look found: each file's key now, if it has one; for the
    /// list as it was at that generation, in those start windows.
    StartRechecked(
        u64,
        Vec<window::Id>,
        Vec<(PathBuf, Option<start::preview::Key>)>,
    ),
    /// Escape, which a text field takes for itself; the start window's
    /// full list still closes with it.
    EscapeCaptured(window::Id),
    StartArrowCaptured(window::Id, Key, Modifiers),
    Pdf(DocId, pdf_window::Message),
    Image(DocId, image_window::Message),
    Markdown(DocId, markdown::Message),
    MarkdownOutputFinished(DocId),
    SystemTheme(iced::theme::Mode),
    Key(window::Id, Key, Modifiers),
    Modifiers(window::Id, Modifiers),
    MouseReleased(window::Id),
    /// The pointer entered (`true`) or left a window.
    Pointer(window::Id, bool),
    CloseSettings(window::Id),
    PickShareApps,
    ShareAppsChosen(Vec<PathBuf>),
    RemoveShareApp(PathBuf),
    OpenShareCustomizer(window::Id),
    CloseShareCustomizer(window::Id),
    ToggleShareEntry(String, bool),
    MoveShareEntry(String, i8),
    ReorderShare(usize, usize),
    RestoreShareDefaults,
    AnimationsToggled(bool),
    /// The Settings switch for previews of recent files.
    RecentPreviewsToggled(bool),
    StorageDraft(Storage, String),
    StorageApply(Storage),
    /// A storage row's shown path was clicked: type into it.
    StorageEdit(Storage),
    MakeDefaultApp,
    DefaultAppDone(Result<(), default_app::Failure>),
    DefaultAppStatus(Option<default_app::Status>),
    StorageChoose(Storage),
    StorageChosen(Storage, Result<Option<PathBuf>, String>),
    AutoHideToolbarToggled(bool),
    Perform(window::Id, Action),
    DialogFinished(OpenFrom, DocId, Result<Vec<PathBuf>, String>),
    StartOpen(window::Id, PathBuf),
    /// Open Both (Open 3, …) or Return with several recent files picked:
    /// opens them together, the saved way when `None`.
    StartOpenSeveral(window::Id, Option<settings::OpenSeveral>),
    /// The ▾ beside Open Both, which opens the three ways at a window point.
    StartOpenChoices(window::Id, iced::Point),
    AppearanceSelected(Appearance),
    OpenInTabs(bool),
    OpenSeveralDefault(settings::OpenSeveral),
    WidthMargins(settings::WidthMargins),
    /// Settings ▸ Reading: the paper files start on.
    DefaultPaper(settings::DefaultPaper),
    /// Settings ▸ Reading: how a PDF read for the first time lays out its
    /// pages.
    PdfLayoutDefault(settings::PdfLayout),
    /// Settings ▸ Storage: show the folder Cove keeps its files in.
    ShowStorageInFinder,
    Combine(combine_ui::CombineMessage),
    LiveTextOcrToggled(bool),
    SelectionPillToggled(bool),
    /// Settings: ask before moving files to the Trash, or not.
    AskBeforeTrashToggled(bool),
    /// A language tag, or `system`.
    LanguageSelected(String),
    /// The input language's tag, or `system`.
    InputLanguageSelected(String),
    /// The keyboard layout changed direction.
    KeyboardDirection(Option<bool>),
    ColorChoiceSelected(settings::ColorChoice),
    CoveToneSelected(settings::CoveTone),
    OutsideControlToggled(bool),
    SettingsTab(settings_view::SettingsTab),
    ShortcutEdit(window::Id, shortcut_editor::Edit),
    /// Settings ▸ General, for new drags only.
    EdgeSplitDelay(settings::EdgeSplitDelay),
    EdgeWake(window::Id, u64),
    /// Settings ▸ Reading: Scroll Speed or Linked Scrolling for every document.
    ReadingDefault(ReadingControl),
    /// Settings ▸ General: show or tuck away the rarely needed options.
    MoreGeneralOptions(bool),
    /// Settings ▸ Reading: show or tuck away the rarely needed options.
    MoreReadingOptions(bool),
    ModelSettings(assistant::ModelMessage),
    ChooseReadingApp(DocId),
    AssistantModeSelected(settings::AssistantMode),
    ClearReadingApp,
    ReadingAppChosen(DocId, bool, Option<PathBuf>),
    ReadingAppOpened(DocId, Result<(), String>),
    /// Open or close a window's assistant panel.
    ToggleAssistant(DocId),
    Assistant(DocId, assistant::PanelMessage),
    /// The assistant's models, saved again by prev or another app.
    Models(Result<Vec<assistant::AssistantModel>, String>),
    /// A task finished with nothing to do.
    Nothing,
    /// Forget the agents allowed to control prev, so they are asked about
    /// again.
    ForgetAgents,
    /// The user allowed the agent asking to control prev, or not.
    AgentAnswered(bool),
    /// A new prompt's buttons now take clicks.
    AgentPromptReady,
    /// The user allowed the tool call waiting on a window, or not.
    RunAnswered(DocId, bool),
    /// Settings: ask before a tool of this kind runs, or not.
    AskBeforeToggled(tools::Kind, bool),
    /// A tool that waited on something answers.
    ToolAnswer(tools::Answer, Result<tools::Output, prev::control::Error>),
    /// A markup tool found the edits to make in a window, then answers.
    ToolMarkup(
        DocId,
        tools::Route,
        tools::Answer,
        Vec<prev::pdf::viewer::editing::AgentEdit>,
        tools::Output,
    ),
    AccentSlotClicked(usize, String),
    AccentPickerToggle,
    AccentPickerAction(ui::color_picker::Action),
    AccentEyedropperPicked(Option<[u8; 3]>),
    DismissNotice(DocId),
    AnimationsEnabled(Option<bool>),
    SystemAccent(Option<(u8, u8, u8)>),
    FinalSaveDone(DocId, pdf_window::Message),
    RetryDragCleanup,
    /// A window waiting to close has waited CLOSE_WAIT for its edits to be
    /// written.
    CloseWaitOver(DocId, u64),
    /// Check again once Iced has applied its current batch of input.
    SystemQuitReady(u64),
    /// Bounds a whole Quit, including final writes from already closed windows.
    SystemQuitWaitOver(u64),
    /// File > Share has waited CLOSE_WAIT for a window's edits.
    ShareWaitOver(DocId, u64),
    ShareDiskChecked(DocId, u64, u64, PathBuf, bool),
    /// Window `id` got the keyboard focus.
    WindowFocused(window::Id),
    WindowUnfocused(window::Id),
    /// Files chosen in an Open dialog shown with no window open.
    OpenChosen(Result<Vec<PathBuf>, String>),
}
