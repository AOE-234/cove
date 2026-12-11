//! Full screen through the real app view: a window, title bar strip and
//! all, laid out headless with the widget state kept from frame to frame
//! as iced keeps it, goes into full screen (the title bar's strip gone,
//! the window larger) and back. The scrolled document stays where it was,
//! as the strip carries the eligible PDF scroller across. Everything else
//! starts afresh, as in an earlier installed build, whose view these
//! tests can also show (see [`title_strip`]) to compare against: a press,
//! a drag or a focused field from before the change does nothing after it.

use super::*;
use std::cell::Cell;

thread_local! {
    /// Whether this test's windows show the title bar as the installed
    /// build did.
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// The window's title bar strip as the app shows it, or, while
/// [`INSTALLED`] is set, word for word as the earlier build showed it: the strip
/// only while there is a title bar, and the body alone in full screen.
pub(super) fn title_strip<'a>(
    height: f32,
    integrated: bool,
    double_click: Message,
    keep: Option<u64>,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    if !INSTALLED.get() {
        return ui::window_title_strip(height, integrated, double_click, keep, body);
    }
    if height > 0.0 {
        iced::widget::column![
            iced::widget::mouse_area(
                container(space())
                    .width(Fill)
                    .height(if integrated { 0. } else { height })
                    .style(style::chrome)
            )
            .on_double_click(double_click),
            body
        ]
        .into()
    } else {
        body
    }
}
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::{Rectangle, Vector, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::pdf::layout::ViewMode;
use prev::pdf::viewer::PdfMessage;
use prev_pdf::geometry::{Point, Rect, Size as PageSize};

/// The height of the macOS title bar the window leaves room for.
const TITLE_BAR: f32 = 28.0;
const WINDOW: Size = Size::new(900.0, 700.0);
const FULL_SCREEN: Size = Size::new(1512.0, 982.0);

/// Every scrollable in the window: its bounds, its content's bounds and
/// how far it is scrolled.
#[derive(Default)]
struct Scrollers(Vec<(Rectangle, Rectangle, Vector)>);

impl Operation for Scrollers {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.0.push((bounds, content_bounds, translation));
    }
}

/// prev with one document window, as the app shows it.
struct App {
    _dir: tempfile::TempDir,
    prev: Prev,
    id: window::Id,
    renderer: iced::Renderer,
    cache: Option<Cache>,
    size: Size,
    pending: Vec<Box<dyn Operation>>,
    pointer: mouse::Cursor,
    /// While `Some`, what tasks give later (pages and tiles rendered, and
    /// the like) is held here instead of dropped, for [`frames`] to hand
    /// on when it chooses.
    held: Option<Held>,
    /// What held tasks have given and is not yet handed to prev.
    ready: Vec<Message>,
}

/// Tasks run as iced's runtime runs them, on an executor that wakes them,
/// what they give collected until asked for.
struct Held {
    pool: iced::futures::executor::LocalPool,
    sender: iced::futures::channel::mpsc::UnboundedSender<iced_runtime::Action<Message>>,
    receiver: iced::futures::channel::mpsc::UnboundedReceiver<iced_runtime::Action<Message>>,
}

impl Held {
    fn new() -> Self {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        Self {
            pool: iced::futures::executor::LocalPool::new(),
            sender,
            receiver,
        }
    }
}

/// Loads the app's interface and reading fonts once for the whole test binary
/// so parallel tests never mutate the global `font_system()` mid-frame.
pub(super) fn load_test_fonts() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for font in ui::font::files().into_iter().chain(ui::reading::fonts()) {
            system.load_font(font);
        }
    });
}

impl App {
    /// Opens `name`, written by `write` into a new folder, as prev opens a
    /// file, in a window with a title bar.
    fn open(name: &str, write: impl FnOnce(&Path)) -> Self {
        Self::open_with(name, write, Self::load)
    }

    // The geometry and command tests only need the decoded PDF. Other
    // tests also wait for background work such as loading links.
    fn open_pdf(name: &str, write: impl FnOnce(&Path)) -> Self {
        Self::open_with(name, write, |app, opening| {
            use iced::futures::{StreamExt, executor::block_on};
            let mut stream = iced_runtime::task::into_stream(opening).unwrap();
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(
                    message @ Message::Pdf(_, pdf_window::Message::Opened(_)),
                ) = action
                {
                    app.deliver(vec![message]);
                    return;
                }
            }
            panic!("PDF did not open");
        })
    }

    fn open_with(name: &str, write: impl FnOnce(&Path), load: fn(&mut App, Task<Message>)) -> Self {
        load_test_fonts();
        super::save_tests::isolate_stores();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        write(&path);
        // Find would also read the pictures of sample pages that hold
        // little text (most here hold only a page number) with the Mac's
        // text recognition, and a check that waits for Find to settle would
        // wait for that too, for seconds on a busy Mac. These checks are
        // about the window, not that reading (tested on its own), so Live
        // Text is off for every file they open.
        let settings = Settings {
            live_text_ocr: false,
            ..Settings::default()
        };
        let mut prev = Prev::with_settings(settings, None, None, None);
        let kind = filetype::detect_path(&path).unwrap();
        let opening = match kind {
            Some(FileKind::Image(format)) => prev.open_images(vec![(path, Source::Raster(format))]),
            Some(FileKind::Svg) => prev.open_images(vec![(path, Source::Svg)]),
            _ => prev.open_document(path),
        };
        let id = *prev.windows.keys().next().expect("a window");
        prev.windows.get_mut(&id).unwrap().title_bar = TITLE_BAR;
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut app = Self {
            _dir: dir,
            prev,
            id,
            renderer,
            cache: None,
            size: WINDOW,
            pending: Vec::new(),
            pointer: mouse::Cursor::Unavailable,
            held: None,
            ready: Vec::new(),
        };
        // The file loads: what opening gives is handed to prev as it comes,
        // until nothing more has come for a while. Watching the file for
        // changes goes on for ever, so the tasks are not waited out.
        load(&mut app, opening);
        app.settle(vec![]);
        app
    }

    fn load(&mut self, opening: Task<Message>) {
        self.load_until(opening, "the file never loaded", |_| true);
    }

    /// As [`App::load`], but also not before `done` holds, failing with
    /// `never` if it does not within the time allowed. A quiet spell alone
    /// is not enough when the first thing a task gives is a timer of its
    /// own, such as Markup's "Preparing photo…" notice: on a busy Mac the
    /// work it waits on can take longer than the quiet spell after it.
    fn load_until(&mut self, opening: Task<Message>, never: &str, done: impl Fn(&App) -> bool) {
        use iced::futures::{FutureExt, StreamExt};
        use std::time::{Duration, Instant};
        let mut streams: Vec<_> = iced_runtime::task::into_stream(opening)
            .into_iter()
            .collect();
        let started = Instant::now();
        // Nothing comes until the file is read.
        let quiet_limit = if std::env::var_os("CI").is_some() {
            Duration::from_millis(600)
        } else {
            Duration::from_millis(200)
        };
        let mut last = None::<Instant>;
        while last.is_none_or(|last| last.elapsed() < quiet_limit) || !done(self) {
            assert!(started.elapsed() < Duration::from_secs(30), "{never}");
            let mut outputs = Vec::new();
            for stream in &mut streams {
                while let Some(Some(action)) = stream.next().now_or_never() {
                    match action {
                        iced_runtime::Action::Widget(operation) => self.pending.push(operation),
                        iced_runtime::Action::Output(message) => outputs.push(message),
                        _ => {}
                    }
                }
            }
            if outputs.is_empty() {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            last = Some(Instant::now());
            for message in outputs {
                let task = self.prev.update(message);
                streams.extend(iced_runtime::task::into_stream(task));
            }
        }
    }

    /// Keeps the widget operations `task` asks for, of what it gives at
    /// once; renders and timers may take a while, or for ever.
    fn absorb(&mut self, task: Task<Message>) {
        use iced::futures::{FutureExt, StreamExt};
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(Some(action)) = stream.next().now_or_never() {
            match action {
                iced_runtime::Action::Widget(operation) => self.pending.push(operation),
                iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    handle,
                    sender,
                )) if self.held.is_some() => {
                    use iced::advanced::Renderer as _;
                    self.renderer.allocate_image(&handle, move |allocation| {
                        let _ = sender.send(allocation);
                    });
                }
                iced_runtime::Action::Output(message) if self.held.is_some() => {
                    self.ready.push(message);
                }
                _ => {}
            }
        }
        // The rest runs on, as iced's runtime runs it.
        if let Some(held) = &mut self.held {
            use iced::futures::task::LocalSpawnExt;
            let sender = held.sender.clone();
            held.pool
                .spawner()
                .spawn_local(stream.for_each(move |action| {
                    let _ = sender.unbounded_send(action);
                    std::future::ready(())
                }))
                .unwrap();
        }
    }

    /// One pass of the runtime: the app's view of the window built at its
    /// size with the kept state, the operations waiting run on it, then
    /// `events`.
    fn pass(&mut self, events: &[Event]) -> Vec<Message> {
        self.pass_with_clipboard(events, &mut clipboard::Null)
    }

    fn pass_with_clipboard(
        &mut self,
        events: &[Event],
        clipboard: &mut dyn iced::advanced::Clipboard,
    ) -> Vec<Message> {
        let Self {
            prev,
            id,
            renderer,
            cache,
            size,
            pending,
            pointer,
            ..
        } = self;
        let mut ui = UserInterface::build(
            prev.view(*id),
            *size,
            cache.take().unwrap_or_default(),
            renderer,
        );
        for mut operation in pending.drain(..) {
            loop {
                ui.operate(renderer, operation.as_mut());
                match operation.finish() {
                    Outcome::Chain(next) => operation = next,
                    _ => break,
                }
            }
        }
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            *pointer,
            renderer,
            clipboard,
            &mut messages,
        );
        *cache = Some(ui.into_cache());
        messages
    }

    fn deliver(&mut self, messages: Vec<Message>) {
        for message in messages {
            let task = self.prev.update(message);
            self.absorb(task);
        }
    }

    /// Delivers `events`, then redraws, handing on what each pass gives,
    /// until nothing more happens.
    fn settle(&mut self, mut events: Vec<Event>) {
        events.push(Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now(),
        )));
        for _ in 0..10 {
            let messages = self.pass(&events);
            if messages.is_empty() && self.pending.is_empty() {
                return;
            }
            self.deliver(messages);
            events = vec![Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ))];
        }
        panic!("the window kept changing");
    }

    /// The window's title bar `height` and `size`, as the app sees them on
    /// entering or leaving full screen, or on a resize.
    fn frame(&mut self, height: f32, size: Size, fullscreen: bool) {
        let window = self.prev.windows.get_mut(&self.id).unwrap();
        window.title_bar = height;
        window.size = size;
        window.show_fullscreen(fullscreen);
        self.size = size;
        self.settle(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    // Recreate the exact page viewport for fixtures whose scroll offsets
    // put a particular printed page or subpixel sliver at an edge.
    fn original_canvas(size: Size, fullscreen: bool) -> Size {
        let old_chrome = if fullscreen { 56. } else { TITLE_BAR + 56. };
        let reading_bar = prev::title_bar_macos::PDF_BAR_HEIGHT;
        Size::new(size.width, size.height - old_chrome + reading_bar)
    }

    fn original_window_canvas(&mut self) {
        self.frame(TITLE_BAR, Self::original_canvas(WINDOW, false), false);
    }

    fn full_screen(&mut self, on: bool) {
        if on {
            self.frame(0.0, FULL_SCREEN, true);
        } else {
            self.frame(TITLE_BAR, WINDOW, false);
        }
    }

    /// The document's scroller, the one with the most content, and how far
    /// it is scrolled.
    fn scroller(&mut self) -> (Rectangle, Rectangle, Vector) {
        self.scrollers()
            .into_iter()
            .max_by(|a, b| a.1.area().total_cmp(&b.1.area()))
            .expect("a scroller")
    }

    /// Every scroller in the window, in the order of the widget tree.
    fn scrollers(&mut self) -> Vec<(Rectangle, Rectangle, Vector)> {
        let mut ui = UserInterface::build(
            self.prev.view(self.id),
            self.size,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut scrollers = Scrollers::default();
        ui.operate(&self.renderer, &mut scrollers);
        self.cache = Some(ui.into_cache());
        scrollers.0
    }

    fn offset(&mut self) -> Vector {
        self.scroller().2
    }

    fn doc(&self) -> DocId {
        self.prev.doc(self.id)
    }

    fn pdf(&self) -> &PdfWindow {
        match &self.prev.windows[&self.id].active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf,
            _ => panic!("a PDF window"),
        }
    }

    /// The place at the top-left corner of the PDF's view, as drawn: a
    /// page and a point on it in page points.
    fn place(&mut self) -> (usize, Point) {
        let offset = self.offset();
        self.pdf()
            .viewer()
            .expect("an open PDF")
            .layout
            .hit_nearest(offset.x, offset.y)
            .expect("a page")
    }

    fn tell_pdf(&mut self, message: PdfMessage) {
        let message = Message::Pdf(self.doc(), pdf_window::Message::Viewer(message));
        self.deliver(vec![message]);
        self.settle(vec![]);
    }

    /// The wheel or trackpad over the middle of the window.
    fn wheel(&mut self, dy: f32) {
        self.pointer = mouse::Cursor::Available(iced::Point::new(
            self.size.width / 2.0,
            self.size.height / 2.0,
        ));
        self.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        })]);
        self.pointer = mouse::Cursor::Unavailable;
    }
}

/// A PDF of five pages of 600 × 800 points.
fn five_pages(path: &Path) {
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut document = prev_pdf::PictureDocument::new();
    for _ in 0..5 {
        document
            .add(
                &pixel,
                PageSize::new(600.0, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

use super::save_tests::fixture as pdf_fixtures;

mod frames;
mod laser;

impl App {
    fn shortcut(&mut self, action: Action) {
        let task = self.prev.shortcut(self.doc(), action);
        self.absorb(task);
        self.settle(vec![]);
    }

    /// Where `at` in the window falls in the PDF's view, in its pixels.
    fn in_view(&mut self, at: iced::Point) -> (f32, f32) {
        let (bounds, _, offset) = self.scroller();
        (at.x - bounds.x + offset.x, at.y - bounds.y + offset.y)
    }

    /// The pointer doing `event` where it is; what the window says of it,
    /// once handed to prev and settled.
    fn mouse(&mut self, event: mouse::Event) -> Vec<Message> {
        let messages = self.pass(&[Event::Mouse(event)]);
        self.deliver(messages.clone());
        self.settle(vec![]);
        messages
    }

    /// The start window lists `files` as its recent files.
    fn recent(&mut self, files: &[PathBuf]) {
        let files = files
            .iter()
            .map(|path| (path.clone(), std::fs::metadata(path).unwrap()))
            .collect();
        let task = self.prev.set_recent_files(files);
        self.absorb(task);
        self.settle(vec![]);
    }
}

/// What `messages` are, by the names of their kinds, without the numbers
/// that differ from one run to the next, such as window ids.
fn kinds(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .map(|message| {
            format!("{message:?}")
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.starts_with(char::is_uppercase))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// A key typed, as macOS gives it.
fn typed(character: &str) -> Event {
    let key = Key::Character(character.into());
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Digit3),
        modifiers: Modifiers::empty(),
        location: keyboard::Location::Standard,
        text: Some(character.into()),
        repeat: false,
    })
}

/// A recent file pressed in the start window's list, held while the
/// window goes into full screen and the list is read again in another
/// order, opens nothing when let go, as in the installed build: it does
/// not open the file now in the row under the pointer. Without the change
/// the same press and release open the file pressed, in both builds.
#[test]
fn a_recent_file_pressed_before_full_screen_opens_nothing_after() {
    let mut seen = Vec::new();
    for installed in [true, false] {
        INSTALLED.set(installed);
        for change in [false, true] {
            let mut app = App::open("seed.md", |path| std::fs::write(path, "seed").unwrap());
            let files = ["student A.md", "student B.md"].map(|name| app._dir.path().join(name));
            std::fs::write(&files[0], "Alpha").unwrap();
            std::fs::write(&files[1], "Bravo wrote this one").unwrap();
            app.prev
                .windows
                .get_mut(&app.id)
                .unwrap()
                .active_tab_mut()
                .content = Content::Start(start::Start::default());
            app.prev.settings.start_view = prev_store::settings::StartView::List;
            app.recent(&files);
            let list = app.scroller().0;
            let at = iced::Point::new(list.x + list.width - 50.0, list.y + 12.0);
            app.pointer = mouse::Cursor::Available(at);
            app.mouse(mouse::Event::CursorMoved { position: at });
            let pressed = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
            if change {
                app.full_screen(true);
                app.recent(&[files[1].clone(), files[0].clone()]);
                let list = app.scroller().0;
                assert!(
                    list.contains(at) && at.y < list.y + 56.0,
                    "over the first row"
                );
            }
            let released = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))]);
            let opened = released
                .iter()
                .filter_map(|message| match message {
                    Message::StartOpen(origin, path) => Some((*origin, path)),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if change {
                assert!(opened.is_empty(), "installed {installed}: {released:?}");
            } else {
                assert_eq!(opened, [(app.id, &files[0])], "installed {installed}");
            }
            seen.push((kinds(&pressed), kinds(&released)));
        }
    }
    assert_eq!(seen[2..], seen[..2]);
}

/// A press on blank space in a PDF, held while the window goes into full
/// screen, which puts a link under the pointer, follows no link when let
/// go, as in the installed build.
#[test]
fn a_press_on_a_pdf_before_full_screen_follows_no_link_after() {
    use iced::futures::executor::block_on;
    let mut seen = Vec::new();
    for installed in [true, false] {
        INSTALLED.set(installed);
        let mut app = App::open("links.pdf", |path| {
            std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
        });
        let links = block_on(app.pdf().viewer().unwrap().handle.links(0))
            .unwrap()
            .unwrap();
        app.tell_pdf(PdfMessage::LinksReady(0, links));
        app.shortcut(Action::ActualSize);
        app.tell_pdf(PdfMessage::GoTo {
            page: 0,
            point: None,
        });
        let at = iced::Point::new(500.6667, 170.66667);
        let link = |app: &mut App| {
            let (x, y) = app.in_view(at);
            app.pdf().viewer().unwrap().link_at(x, y)
        };
        assert!(link(&mut app).is_none(), "blank where pressed");
        app.pointer = mouse::Cursor::Available(at);
        app.mouse(mouse::Event::CursorMoved { position: at });
        let pressed = app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        app.shortcut(Action::ToggleFullscreen);
        app.full_screen(true);
        assert!(
            matches!(
                link(&mut app),
                Some(prev_pdf::engine::LinkTarget::Page { index: 1, .. })
            ),
            "a link under the pointer now"
        );
        let page = app.pdf().viewer().unwrap().current;
        let released = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let now = app.pdf().viewer().unwrap().current;
        assert_eq!(now, page, "installed {installed}: {released:?}");
        seen.push((kinds(&pressed), kinds(&released), page));
    }
    assert_eq!(seen[1], seen[0]);
}

/// `case`, a selection or a Command-drag started before full screen, or
/// the Go To Page field given the keyboard before it, does nothing after
/// it, as in the installed build: no drag, no move and no typing reaches
/// the PDF (letting go of a Command-drag still ends it, in both).
/// Without the change each does what it does, in both.
fn does_nothing_after_full_screen(case: &str) {
    let mut seen = Vec::new();
    for installed in [true, false] {
        INSTALLED.set(installed);
        for change in [false, true] {
            let mut app = App::open("pages.pdf", five_pages);
            let got = if case == "go to page" {
                // As wide as full screen, so the toolbar is the same
                // in both.
                app.frame(TITLE_BAR, FULL_SCREEN, false);
                app.shortcut(Action::GoToPage);
                if change {
                    app.full_screen(true);
                }
                app.pass(&[typed("3")])
            } else {
                let at = iced::Point::new(450.0, 350.0);
                app.pointer = mouse::Cursor::Available(at);
                if case == "pan" {
                    app.settle(vec![Event::Keyboard(keyboard::Event::ModifiersChanged(
                        Modifiers::LOGO,
                    ))]);
                }
                app.mouse(mouse::Event::CursorMoved { position: at });
                app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
                if change {
                    app.full_screen(true);
                }
                let to = iced::Point::new(450.0, 200.0);
                app.pointer = mouse::Cursor::Available(to);
                let mut got = app.mouse(mouse::Event::CursorMoved { position: to });
                got.extend(app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left)));
                got
            };
            let got = kinds(&got);
            // A drag, a Command-drag or typing in the field.
            let acted = got.iter().any(|kind| {
                kind.split(' ')
                    .any(|word| ["Drag", "Pan", "Release", "PageInputChanged"].contains(&word))
            });
            let what = format!("{case}, installed {installed}, full screen {change}: {got:?}");
            assert_eq!(acted, !change, "{what}");
            seen.push(got);
        }
    }
    assert_eq!(seen[2..], seen[..2], "{case}");
}

#[test]
fn a_selection_started_before_full_screen_does_nothing_after() {
    does_nothing_after_full_screen("selection");
}

#[test]
fn a_command_drag_started_before_full_screen_does_nothing_after() {
    does_nothing_after_full_screen("pan");
}

#[test]
fn the_go_to_page_field_loses_the_keyboard_in_full_screen() {
    does_nothing_after_full_screen("go to page");
}

/// Scrolls every scroller in a window down and right, each by its own
/// amount: `first` for the first in the widget tree, then `step` more for
/// each next one, so that no two are scrolled alike.
struct ScrollEach {
    first: f32,
    step: f32,
    seen: usize,
}

impl ScrollEach {
    fn new(first: f32, step: f32) -> Self {
        Self {
            first,
            step,
            seen: 0,
        }
    }
}

impl Operation for ScrollEach {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _id: Option<&iced::widget::Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        let offset = self.first + self.step * self.seen as f32;
        self.seen += 1;
        state.scroll_to(iced::widget::scrollable::AbsoluteOffset {
            x: Some(offset),
            y: Some(offset),
        });
    }
}

/// How far each scroller in the window is scrolled, in the widget tree's
/// order.
fn offsets(scrollers: &[(Rectangle, Rectangle, Vector)]) -> Vec<Vector> {
    scrollers.iter().map(|scroller| scroller.2).collect()
}

/// A Markdown file with four code blocks too wide for the window, which
/// scroll sideways inside the page.
fn essay_with_code(path: &Path) {
    let code = format!("```\n{}\n```\n\n", "wide_code_line();".repeat(40));
    let text: String = (1..=200)
        .map(|line| {
            format!(
                "Line {line} of a long essay.\n\n{}",
                if line % 50 == 1 { &code } else { "" }
            )
        })
        .collect();
    std::fs::write(path, text).unwrap();
}

/// A start window listing 40 recent files, all of them.
fn start_with_forty(app: &mut App) {
    let files: Vec<_> = (1..=40)
        .map(|n| {
            let path = app._dir.path().join(format!("student {n}.md"));
            std::fs::write(&path, "work").unwrap();
            path
        })
        .collect();
    app.prev
        .windows
        .get_mut(&app.id)
        .unwrap()
        .active_tab_mut()
        .content = Content::Start(start::Start::default());
    app.prev.settings.start_view = prev_store::settings::StartView::List;
    app.recent(&files);
}

/// A PDF of twelve pages of 800 points high, each a point wider than the
/// one before, so a page can be told by its width once saved and opened
/// again.
fn twelve_pages(path: &Path) {
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut document = prev_pdf::PictureDocument::new();
    for index in 0..12 {
        document
            .add(
                &pixel,
                PageSize::new(600.0 + index as f32, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

impl App {
    /// The PDF's pages, by width and height, as prev has them.
    fn page_sizes(&self) -> Vec<(u32, u32)> {
        let viewer = self.pdf().viewer().unwrap();
        viewer
            .info
            .page_sizes
            .iter()
            .map(|size| (size.width as u32, size.height as u32))
            .collect()
    }

    /// The pages in the PDF's scroller as it is drawn, and whether every
    /// page a page command acts on is among them.
    fn shown(&mut self) -> (Vec<usize>, bool) {
        let (bounds, _, offset) = self.scroller();
        let viewer = self.pdf().viewer().unwrap();
        let view = prev::pdf::layout::Area {
            x: offset.x,
            y: offset.y,
            width: bounds.width,
            height: bounds.height,
        };
        let mut pages = viewer.layout.visible_pages(&view);
        pages.sort_unstable();
        let targets = viewer
            .target_pages()
            .iter()
            .all(|page| pages.contains(page));
        (pages, targets)
    }

    fn mode(&mut self, mode: ViewMode) {
        let message = Message::Pdf(
            self.doc(),
            pdf_window::Message::ModeSelected(pdf_window::ModeChoice(mode)),
        );
        self.deliver(vec![message]);
        self.settle(vec![]);
    }

    /// The wheel moves the PDF down by `points` page points.
    fn wheel_points(&mut self, points: f32) {
        let zoom = self.pdf().viewer().unwrap().layout.zoom;
        self.wheel(-points * prev::pdf::layout::points_to_pixels(zoom));
    }

    fn page_action(&mut self, action: pdf_window::PageAction) {
        let message = Message::Pdf(self.doc(), pdf_window::Message::PageAction(action));
        let task = self.prev.update(message);
        self.load(task);
        self.settle(vec![]);
    }

    /// The PDF as prev would save it now, opened again on its own: its
    /// pages by width and height. When prev's own autosave has already
    /// written the change (the command's work took longer than its delay),
    /// there is nothing left to save and the window's file is that PDF.
    fn saved_and_reopened(&mut self) -> Self {
        let saved = self._dir.path().join("saved.pdf");
        let to = saved.clone();
        let save = self
            .pdf()
            .viewer()
            .unwrap()
            .handle
            .save(Box::new(move |bytes| {
                std::fs::write(to, bytes).map_err(|error| error.to_string())
            }));
        iced::futures::executor::block_on(save).unwrap().unwrap();
        let saved = if saved.exists() {
            saved
        } else {
            self.pdf().path().to_path_buf()
        };
        App::open_pdf("reopened.pdf", |path| {
            std::fs::copy(&saved, path).unwrap();
        })
    }
}

/// Wheel to sheets 5 and 6 in Two Pages, then enter or leave full screen.
/// Each command must affect a sheet in the displayed spread, including on disk.
#[test]
fn two_pages_targets_visible_paper_across_full_screen() {
    use pdf_window::PageAction;
    for phase in ["into full screen", "out of full screen"] {
        for action in ["rotate", "delete"] {
            let mut seen = Vec::new();
            for installed in [true, false] {
                INSTALLED.set(installed);
                let mut app = App::open("spread.pdf", twelve_pages);
                let leaving = phase == "out of full screen";
                if leaving {
                    app.full_screen(true);
                }
                app.mode(ViewMode::TwoPages);
                app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::ActualSize));
                app.tell_pdf(PdfMessage::GoTo {
                    page: 0,
                    point: None,
                });
                app.wheel_points(800.0 * 2.0 + 60.0);
                let (shown, on_screen) = app.shown();
                let what = format!("{phase}, {action}, installed {installed}");
                assert!(
                    shown.contains(&4) && !shown.contains(&0),
                    "{what}: {shown:?}"
                );
                assert!(on_screen, "{what}: target not in {shown:?}");
                assert_eq!(app.pdf().viewer().unwrap().current, 4);
                app.full_screen(!leaving);
                let offsets = offsets(&app.scrollers());
                let (shown, on_screen) = app.shown();
                assert!(on_screen, "{what}: target not in {shown:?}");
                let target = app.pdf().viewer().unwrap().target_pages();
                assert_eq!(target, [0], "{what}");
                let mut wanted = app.page_sizes();
                if action == "rotate" {
                    wanted[0] = (wanted[0].1, wanted[0].0);
                    app.page_action(PageAction::RotateRight);
                } else {
                    wanted.remove(0);
                    app.page_action(PageAction::Delete);
                }
                assert_eq!(app.page_sizes(), wanted, "{what}");
                assert_eq!(
                    app.saved_and_reopened().page_sizes(),
                    wanted,
                    "{what}: saved"
                );
                seen.push((offsets, shown, wanted));
            }
            assert_eq!(seen[1], seen[0], "{phase}, {action}");
        }
    }
}

/// The reviewer's other case: code block A scrolled sideways, then the
/// file rewritten with blocks A and B swapped and read again, and the
/// window going into full screen, in either order or in the same frame.
/// B, now first, is at its left edge, as in the installed build, and so
/// is A: no code block's place is carried.
#[test]
fn code_blocks_swapped_on_disk_start_at_their_edge_after_full_screen() {
    let block = |label: &str, n| {
        format!(
            "# {label}\n\n```\n{label}: {}\n```\n\n",
            "0123456789".repeat(n)
        )
    };
    let (a, b) = (block("A", 100), block("B", 34));
    for order in ["full screen first", "read again first", "both at once"] {
        let mut seen = Vec::new();
        for installed in [true, false] {
            INSTALLED.set(installed);
            let file = |path: &Path| std::fs::write(path, format!("{a}{b}")).unwrap();
            let mut app = App::open("student.md", file);
            let blocks = |app: &mut App| {
                app.scrollers()
                    .into_iter()
                    .filter(|(bounds, content, _)| content.width > bounds.width + 50.0)
                    .map(|(_, content, offset)| (content.width, offset.x))
                    .collect::<Vec<_>>()
            };
            let wide = app
                .scrollers()
                .into_iter()
                .find(|scroller| scroller.1.width > 5000.0)
                .unwrap()
                .0;
            app.pointer = mouse::Cursor::Available(iced::Point::new(wide.x + 50.0, wide.y + 5.0));
            app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: -480.0, y: 0.0 },
            })]);
            let before = blocks(&mut app);
            assert_eq!(before.len(), 2);
            assert!(before[0].0 > before[1].0, "A is the wider");
            assert_eq!((before[0].1, before[1].1), (480.0, 0.0));
            if order == "full screen first" {
                app.full_screen(true);
            }
            std::fs::write(app._dir.path().join("student.md"), format!("{b}{a}")).unwrap();
            let read = app
                .prev
                .update(Message::Markdown(app.doc(), markdown::Message::FileChanged));
            app.load(read);
            if order == "read again first" {
                app.settle(vec![]);
            }
            if order != "full screen first" {
                app.full_screen(true);
            }
            let after = blocks(&mut app);
            assert_eq!(after.len(), 2);
            assert_eq!(after[0].0, before[1].0, "B first now");
            assert_eq!(
                after[0].1, 0.0,
                "{order}, installed {installed}: B at {after:?}"
            );
            assert_eq!(
                after[1].1, 0.0,
                "{order}, installed {installed}: A at {after:?}"
            );
            seen.push(after);
        }
        assert_eq!(seen[1], seen[0], "{order}");
    }
}

/// A PDF of twelve pages all 600 × 800 points.
fn even_pages(path: &Path) {
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut document = prev_pdf::PictureDocument::new();
    for _ in 0..12 {
        document
            .add(
                &pixel,
                PageSize::new(600.0, 800.0),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

/// The guarantee after a change: some page overlaps the view as drawn,
/// and the page counter, which Next and Previous and Rotate, Delete, Copy
/// and Export with no pages picked act on, is one of them.
fn counter_in_view(app: &mut App) -> bool {
    let (shown, targets) = app.shown();
    !shown.is_empty() && targets && app.pdf().viewer().unwrap().selected_pages.is_empty()
}

/// The owner's case: a PDF of pages all alike, in Continuous, read partway
/// down, goes into full screen or out of it with the green button. At
/// fit width, fit page, actual size and 300%, from partway down a page
/// and from just above a page, in the gap between two, the line at the
/// top stays there, and the page counter is a page in view. The installed
/// build went back to the start of the document.
#[test]
fn the_owners_pdf_keeps_its_place_into_full_screen_and_out() {
    use prev::pdf::viewer::Zoom;
    for zoom in [
        Zoom::FitWidth,
        Zoom::FitPage,
        Zoom::ActualSize,
        Zoom::To(3.0),
    ] {
        for into in [true, false] {
            for at in ["partway down page 3", "in the gap just above page 3"] {
                let what = format!("{zoom:?}, into full screen {into}, {at}");
                let mut app = App::open("lesson.pdf", even_pages);
                if !into {
                    app.full_screen(true);
                }
                app.tell_pdf(PdfMessage::Zoom(zoom));
                app.tell_pdf(PdfMessage::GoTo {
                    page: 2,
                    point: Some(Point::new(0.0, 300.0)),
                });
                // At 300% the page is wider than the window, and going to
                // a page shows its middle; the reader is at its left edge.
                let x = app.pdf().viewer().unwrap().view.x;
                if x != 0.0 {
                    app.tell_pdf(PdfMessage::ScrollBy { dx: -x, dy: 0.0 });
                }
                if at != "partway down page 3" {
                    let viewer = app.pdf().viewer().unwrap();
                    let top = viewer.layout.page_area(2).unwrap().y;
                    let dy = top - 3.0 - viewer.view.y;
                    app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy });
                }
                let place = app.place();
                let offset = app.offset();
                assert!(offset.y > 100.0, "{what}: {offset:?}");
                app.full_screen(into);
                let shown = app.place();
                assert!(counter_in_view(&mut app), "{what}: counter not in view");
                assert_eq!(shown.0, place.0, "{what}: {place:?} became {shown:?}");
                assert!(
                    (shown.1.y - place.1.y).abs() <= 1.0,
                    "{what}: {place:?} became {shown:?}"
                );
            }
        }
    }
}

/// How far every scroller is scrolled and the page counter (0 outside a
/// PDF), after going into full screen and after coming back.
fn into_full_screen_and_back(app: &mut App) -> Vec<(Vec<Vector>, usize)> {
    let mut seen = Vec::new();
    for on in [true, false] {
        app.full_screen(on);
        let counter = match &app.prev.windows[&app.id].active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.viewer().unwrap().current,
            _ => 0,
        };
        seen.push((offsets(&app.scrollers()), counter));
    }
    seen
}

/// `case` set up, then into full screen and back, as [`into_full_screen_and_back`].
fn afresh(case: &str, installed: bool) -> Vec<(Vec<Vector>, usize)> {
    use prev::pdf::viewer::Zoom;
    INSTALLED.set(installed);
    let picture = |path: &Path| {
        image::RgbaImage::from_pixel(3000, 4000, image::Rgba([200, 120, 40, 255]))
            .save(path)
            .unwrap()
    };
    let mut app = match case {
        "markdown" => App::open("essay.md", essay_with_code),
        "image" | "image being marked up" => App::open("scan.png", picture),
        "start window" => App::open("seed.md", |path| std::fs::write(path, "seed").unwrap()),
        _ => App::open("lesson.pdf", even_pages),
    };
    let go = |app: &mut App, page: usize, x: f32| {
        app.tell_pdf(PdfMessage::GoTo {
            page,
            point: Some(Point::new(x, 300.0)),
        });
    };
    match case {
        "slideshow" => {
            go(&mut app, 4, 0.0);
            app.shortcut(Action::Slideshow);
            assert!(app.pdf().in_slideshow());
        }
        "two pages" => {
            app.mode(ViewMode::TwoPages);
            go(&mut app, 4, 0.0);
        }
        "single page" => {
            app.mode(ViewMode::SinglePage);
            go(&mut app, 4, 0.0);
        }
        "a page picked in the sidebar" => {
            app.shortcut(Action::Thumbnails);
            app.deliver(vec![
                Message::Pdf(app.doc(), pdf_window::Message::ThumbnailPressed(4)),
                Message::Pdf(app.doc(), pdf_window::Message::ThumbnailsReleased),
            ]);
            app.settle(vec![]);
            assert_eq!(app.pdf().viewer().unwrap().target_pages(), [4]);
        }
        "the bottom of the document" => {
            go(&mut app, 11, 0.0);
            app.tell_pdf(PdfMessage::ScrollBy {
                dx: 0.0,
                dy: 5000.0,
            });
        }
        "markdown" | "image" => {
            if case == "image" {
                app.deliver(vec![Message::Image(
                    app.doc(),
                    image_window::Message::ZoomTo(1.0),
                )]);
                app.settle(vec![]);
            }
            app.wheel(-900.0);
        }
        "image being marked up" => {
            let task = app.prev.update(Message::Image(
                app.doc(),
                image_window::Message::ToggleMarkup,
            ));
            // Until the page made of the photo is open in the markup.
            app.load_until(
                task,
                "image being marked up: the markup never opened",
                |app| match &app.prev.windows[&app.id].active_tab().content {
                    Content::Document(Document {
                        images: Some(images),
                        ..
                    }) => images
                        .agent_markup()
                        .is_some_and(|(_, viewer, _)| viewer.is_some()),
                    _ => false,
                },
            );
            app.settle(vec![]);
            let zoom = pdf_window::Message::Viewer(PdfMessage::Zoom(Zoom::To(2.0)));
            app.deliver(vec![Message::Image(
                app.doc(),
                image_window::Message::Markup(0, zoom),
            )]);
            app.settle(vec![]);
            let (bounds, content, _) = app.scroller();
            assert!(
                content.width > bounds.width && content.height > bounds.height,
                "image being marked up: at 200% the markup is not larger than the window \
                 ({content:?} in {bounds:?})"
            );
            app.wheel(-620.0);
        }
        "start window" => {
            start_with_forty(&mut app);
            app.pending.push(Box::new(ScrollEach::new(30.0, 0.0)));
            app.settle(vec![]);
        }
        _ => panic!("{case}"),
    }
    let before = offsets(&app.scrollers());
    assert!(
        case == "slideshow" || before.iter().any(|offset| *offset != Vector::ZERO),
        "{case}: not scrolled"
    );
    into_full_screen_and_back(&mut app)
}

/// Everywhere a place is not kept, going into full screen and back
/// leaves every scroller and the page counter exactly where the installed
/// build leaves them: Two Pages, Single Page, a page picked in the
/// sidebar, the bottom of the document, an image, an image being marked
/// up, Markdown and the start window. (Pages scrolled sideways at 300%
/// and pages of different widths keep their place now: see
/// `zoomed_and_mixed_width_pdfs_keep_their_place`.)
#[test]
fn everything_else_starts_afresh_exactly_as_installed() {
    for case in [
        "slideshow",
        "two pages",
        "single page",
        "a page picked in the sidebar",
        "the bottom of the document",
        "image",
        "image being marked up",
        "markdown",
        "start window",
    ] {
        let installed = afresh(case, true);
        let now = afresh(case, false);
        assert_eq!(now, installed, "{case}");
    }
}

/// Scrolled sideways at 300%, and pages of different widths at 300%
/// (the reviewer's packet), which the installed build sent back to page 1:
/// into full screen and back, the line at the top of the view stays on
/// the page read, at the same place on it, and the page counter is a page
/// in view.
#[test]
fn zoomed_and_mixed_width_pdfs_keep_their_place() {
    for case in [
        "scrolled sideways at 300%",
        "pages of different widths at 300%",
    ] {
        INSTALLED.set(false);
        let mut app = match case {
            "pages of different widths at 300%" => App::open("packet.pdf", twelve_pages),
            _ => App::open("lesson.pdf", even_pages),
        };
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(3.0)));
        app.tell_pdf(PdfMessage::GoTo {
            page: 4,
            point: Some(Point::new(120.0, 300.0)),
        });
        assert!(app.offset().x > 0.0, "{case}: not scrolled sideways");
        let place = app.place();
        assert_eq!(place.0, 4, "{case}");
        for on in [true, false] {
            app.full_screen(on);
            let shown = app.place();
            assert_eq!(shown.0, place.0, "{case}, full screen {on}: {shown:?}");
            assert!(
                (shown.1.y - place.1.y).abs() <= 1.0,
                "{case}, full screen {on}: {place:?} became {shown:?}"
            );
            assert!(counter_in_view(&mut app), "{case}, full screen {on}");
        }
    }
}

/// A PDF whose pages are of `sizes`, in points.
fn pages_of(path: &Path, sizes: &[(f32, f32)]) {
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut document = prev_pdf::PictureDocument::new();
    for &(width, height) in sizes {
        document
            .add(
                &pixel,
                PageSize::new(width, height),
                Rect::new(0.0, 0.0, 1.0, 1.0),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

/// The reviewer's packet: six pages of six sizes.
fn six_sizes(path: &Path) {
    pages_of(
        path,
        &[
            (600.0, 800.0),
            (800.0, 600.0),
            (1000.0, 400.0),
            (400.0, 1000.0),
            (620.0, 810.0),
            (610.0, 790.0),
        ],
    );
}

/// The reviewer's other packet: very wide pages around a very narrow one.
fn wide_and_narrow(path: &Path) {
    pages_of(
        path,
        &[
            (1800.0, 800.0),
            (180.0, 1300.0),
            (1500.0, 800.0),
            (1000.0, 1000.0),
        ],
    );
}

impl App {
    /// The pages Copy puts on the clipboard, opened as a PDF of their own.
    fn copied(&mut self) -> Self {
        use iced::futures::StreamExt;
        let copy = Message::Pdf(
            self.doc(),
            pdf_window::Message::PageAction(pdf_window::PageAction::Copy),
        );
        let task = self.prev.update(copy);
        let mut stream = iced_runtime::task::into_stream(task).expect("copying");
        let bytes = iced::futures::executor::block_on(async {
            while let Some(action) = stream.next().await {
                if let iced_runtime::Action::Output(Message::Pdf(
                    _,
                    pdf_window::Message::PagesCopied(_, Ok(bytes)),
                )) = action
                {
                    return bytes;
                }
            }
            panic!("nothing copied")
        });
        App::open_pdf("copied.pdf", |path| std::fs::write(path, bytes).unwrap())
    }

    /// The pages Export with "selected pages only" writes, opened again.
    fn exported(&mut self) -> Self {
        use pdf_window::{ExportMessage, Message as Pdf};
        self.deliver(vec![
            Message::Pdf(self.doc(), Pdf::PageAction(pdf_window::PageAction::Export)),
            Message::Pdf(self.doc(), Pdf::Export(ExportMessage::SelectedOnly(true))),
        ]);
        let to = self._dir.path().join("exported.pdf");
        let target = Pdf::Export(ExportMessage::Target(Ok(Some(to.clone()))));
        let task = self.prev.update(Message::Pdf(self.doc(), target));
        self.load(task);
        App::open_pdf("exported again.pdf", |path| {
            std::fs::copy(&to, path).unwrap();
        })
    }
}

/// The reviewer's findings, on what is written: in the six-size packet at
/// 300%, read partway down, going into full screen or out of it keeps the
/// place read (the installed build went back to page 1); the
/// wide-and-narrow packet at actual size, whose narrow page lies far off
/// to the side, starts afresh at page 1 as the installed build did. Either
/// way Rotate, Delete, Copy and Export (selected pages only) act on the
/// page the counter names, which is in view, and write exactly what that
/// command writes for that page.
#[test]
fn page_commands_on_mixed_widths_act_on_the_page_kept_in_view() {
    use prev::pdf::viewer::Zoom;
    for packet in ["six sizes at 300%", "wide and narrow at actual size"] {
        for into in [true, false] {
            for action in ["rotate", "delete", "copy", "export"] {
                let what = format!("{packet}, into full screen {into}, {action}");
                {
                    let six = packet == "six sizes at 300%";
                    let mut app = if six {
                        App::open("packet.pdf", six_sizes)
                    } else {
                        App::open("mixed-width.pdf", wide_and_narrow)
                    };
                    if !into {
                        app.full_screen(true);
                    }
                    if six {
                        app.tell_pdf(PdfMessage::Zoom(Zoom::To(3.0)));
                        app.tell_pdf(PdfMessage::GoTo {
                            page: 4,
                            point: Some(Point::new(0.0, 300.0)),
                        });
                    } else {
                        app.tell_pdf(PdfMessage::Zoom(Zoom::ActualSize));
                        app.tell_pdf(PdfMessage::GoTo {
                            page: 1,
                            point: Some(Point::new(1.0, 100.0)),
                        });
                        let viewer = app.pdf().viewer().unwrap();
                        let dy = viewer.layout.page_area(1).unwrap().y + 240.0 - viewer.view.y;
                        app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy });
                    }
                    let before = offsets(&app.scrollers());
                    assert!(before.iter().any(|offset| offset.y > 100.0), "{what}");
                    let place = app.place();
                    let read = app.pdf().viewer().unwrap().target_pages();
                    assert_eq!(read, [if six { 4 } else { 1 }], "{what}");
                    // The wide-and-narrow packet's 180-point page lies far
                    // off to the side of the view, so its place may not be
                    // kept and it starts afresh at the top, as installed.
                    let kept = app.pdf().place_to_keep().is_some();
                    assert_eq!(kept, six, "{what}");
                    app.full_screen(into);
                    assert!(counter_in_view(&mut app), "{what}: counter not in view");
                    if kept {
                        let shown = app.place();
                        assert_eq!(shown.0, place.0, "{what}: {place:?} became {shown:?}");
                        assert!((shown.1.y - place.1.y).abs() <= 1.0, "{what}");
                        assert_eq!(app.pdf().viewer().unwrap().target_pages(), read, "{what}");
                    } else {
                        assert_eq!(app.offset().y, 0.0, "{what}: not at the top");
                        assert_eq!(app.pdf().viewer().unwrap().target_pages(), [0], "{what}");
                    }
                    let target = app.pdf().viewer().unwrap().target_pages().to_vec();
                    let mut wanted = app.page_sizes();
                    let written = match action {
                        "rotate" => {
                            let page = &mut wanted[target[0]];
                            *page = (page.1, page.0);
                            app.page_action(pdf_window::PageAction::RotateRight);
                            app.saved_and_reopened().page_sizes()
                        }
                        "delete" => {
                            wanted.remove(target[0]);
                            app.page_action(pdf_window::PageAction::Delete);
                            app.saved_and_reopened().page_sizes()
                        }
                        "copy" => {
                            wanted = target.iter().map(|page| wanted[*page]).collect();
                            app.copied().page_sizes()
                        }
                        _ => {
                            wanted = target.iter().map(|page| wanted[*page]).collect();
                            app.exported().page_sizes()
                        }
                    };
                    assert_eq!(written, wanted, "{what}");
                }
            }
        }
    }
}

/// The start window, full screen, scrolled down its list of 44 files, then
/// filtered (or its list refreshed in another order, or scrolled 55 of its
/// 56 points), and out of full screen: Return opens the same file as in
/// the installed build, with the list where the installed build has it.
#[test]
fn the_start_window_after_full_screen_opens_what_the_installed_build_opens() {
    for case in ["filtered", "refreshed in another order", "55 points down"] {
        let mut seen = Vec::new();
        for installed in [true, false] {
            INSTALLED.set(installed);
            let mut app = App::open("seed.md", |path| std::fs::write(path, "seed").unwrap());
            app.prev
                .windows
                .get_mut(&app.id)
                .unwrap()
                .active_tab_mut()
                .content = Content::Start(start::Start::default());
            app.prev.settings.start_view = prev_store::settings::StartView::List;
            app.full_screen(true);
            let mut paths: Vec<_> = (0..44)
                .map(|i| app._dir.path().join(format!("student-{i:02}.md")))
                .collect();
            for path in &paths {
                std::fs::write(path, path.file_stem().unwrap().to_string_lossy().as_bytes())
                    .unwrap();
            }
            app.recent(&paths);
            let tall = app.scroller().0.height;
            let n = ((tall + 1.0) / 57.0).ceil() as usize;
            for (i, path) in paths.iter_mut().enumerate().take(n) {
                let renamed = path.with_file_name(format!("quiz-{i:02}.md"));
                std::fs::rename(&*path, &renamed).unwrap();
                *path = renamed;
            }
            app.recent(&paths);
            if case == "55 points down" {
                app.wheel(-55.0);
            } else {
                for _ in 0..8 {
                    app.wheel(-50.0);
                }
            }
            let down = app.offset().y;
            assert!(down > 0.0, "{case}");
            match case {
                "filtered" => {
                    app.deliver(vec![Message::StartQuery(app.id, "quiz".into())]);
                    app.settle(vec![]);
                }
                "refreshed in another order" => {
                    let mut again = paths[..n].to_vec();
                    again.reverse();
                    app.recent(&again);
                }
                _ => {}
            }
            app.full_screen(false);
            let after = offsets(&app.scrollers());
            let focus = app.prev.focus_start(app.id, true);
            app.absorb(focus);
            app.settle(vec![]);
            let key = Key::Named(keyboard::key::Named::Enter);
            let messages = app.pass(&[Event::Keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
                location: keyboard::Location::Standard,
                repeat: false,
                text: Some("\r".into()),
                modifiers: Modifiers::empty(),
            })]);
            let opened = messages
                .iter()
                .find_map(|message| match message {
                    Message::StartOpenSelected(_, _, _, start::Target { path, .. }) => {
                        Some(path.file_name().unwrap().to_owned())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{case}: Return opened nothing"));
            assert_eq!(app.offset().y, 0.0, "{case}, installed {installed}");
            seen.push((down, after, opened));
        }
        assert_eq!(seen[1], seen[0], "{case}");
    }
}

/// An image scrolled down to a green band, then replaced on disk by one
/// with the band elsewhere and read again (as Revert does), before going
/// into full screen, settled before it, or after it: the window is
/// scrolled, and shows the band, exactly as in the installed build.
#[test]
fn an_image_read_again_shows_what_the_installed_build_shows_after_full_screen() {
    fn write(path: &Path, band: u32) {
        image::RgbaImage::from_fn(540, 2600, |_, y| {
            if (band..band + 75).contains(&y) {
                image::Rgba([13, 235, 69, 255])
            } else {
                image::Rgba([66, 48, 46, 255])
            }
        })
        .save(path)
        .unwrap();
    }
    fn green(app: &mut App) -> usize {
        let mut ui = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        ui.draw(
            &mut app.renderer,
            &iced::Theme::Light,
            &iced::advanced::renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        let size = Size::new(app.size.width as u32, app.size.height as u32);
        let pixels = app.renderer.screenshot(size, 1.0, iced::Color::WHITE);
        app.cache = Some(ui.into_cache());
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|[red, green, blue, _]| *green > 190 && *red < 105 && *blue < 105)
            .count()
    }
    for order in ["in the same frame", "read again first", "full screen first"] {
        let mut seen = Vec::new();
        for installed in [true, false] {
            INSTALLED.set(installed);
            let mut app = App::open("scan.png", |path| write(path, 1510));
            let path = app._dir.path().join("scan.png");
            let actual = image_window::Message::ZoomTo(1.0);
            app.deliver(vec![Message::Image(app.doc(), actual)]);
            app.settle(vec![]);
            app.wheel(-350.0);
            assert!(green(&mut app) > 1000, "{order}: the band not in view");
            if order == "full screen first" {
                app.full_screen(true);
            }
            write(&path, 130);
            let reverted = image_window::Message::Reverted(Ok(()));
            let task = app.prev.update(Message::Image(app.doc(), reverted));
            app.load(task);
            if order == "read again first" {
                app.settle(vec![]);
            }
            if order == "full screen first" {
                app.settle(vec![]);
            } else {
                app.full_screen(true);
            }
            seen.push((offsets(&app.scrollers()), green(&mut app)));
        }
        assert_eq!(seen[1], seen[0], "{order}");
    }
}

/// A PDF read far down, then made shorter (pages deleted, or zoomed out)
/// so the place the scroller last had is past the end of what is shown
/// now, then into full screen or out of it: the window is either scrolled
/// exactly as in the installed build or shows pages, and the page counter,
/// which page commands act on, is one of them.
#[test]
fn a_pdf_made_shorter_keeps_its_counter_in_view_after_full_screen() {
    use prev::pdf::viewer::Zoom;
    for (shorter, page, zoom) in [
        ("pages deleted near the end", 10, 0.0),
        ("pages deleted partway", 5, 0.0),
        ("zoomed right out", 10, 0.25),
        ("zoomed out partway", 6, 0.5),
    ] {
        for into in [true, false] {
            let what = format!("{shorter}, into full screen {into}");
            let mut seen = Vec::new();
            for installed in [true, false] {
                INSTALLED.set(installed);
                let mut app = App::open("lesson.pdf", even_pages);
                if !into {
                    app.full_screen(true);
                }
                app.tell_pdf(PdfMessage::GoTo {
                    page,
                    point: Some(Point::new(0.0, 300.0)),
                });
                if shorter.starts_with("pages deleted") {
                    for _ in 0..4 {
                        app.page_action(pdf_window::PageAction::Delete);
                    }
                    assert_eq!(app.page_sizes().len(), 8, "{what}");
                } else {
                    app.tell_pdf(PdfMessage::Zoom(Zoom::To(zoom)));
                }
                let (bounds, content, offset) = app.scroller();
                assert!(
                    offset.y <= (content.height - bounds.height).max(0.0) + 0.5,
                    "{what}: {offset:?} past the end"
                );
                app.full_screen(into);
                let (bounds, content, offset) = app.scroller();
                assert!(
                    offset.y <= (content.height - bounds.height).max(0.0) + 0.5,
                    "{what}, installed {installed}: {offset:?} past the end"
                );
                let counter = app.pdf().viewer().unwrap().current;
                let in_view = counter_in_view(&mut app);
                seen.push((offsets(&app.scrollers()), counter, in_view));
            }
            eprintln!(
                "SHORTER {what}: same as installed {}, {seen:?}",
                seen[0] == seen[1]
            );
            let kept = KEEP_PLACE
                && !matches!(
                    (shorter, into),
                    ("pages deleted near the end", _) | ("zoomed right out", false)
                );
            assert!(
                if kept {
                    seen[0] != seen[1] && seen[1].2
                } else {
                    seen[0] == seen[1]
                },
                "{what}, place kept {kept}: {seen:?}"
            );
        }
    }
}

/// The owner's case with the page sidebar open and scrolled by hand: going
/// into full screen or out of it, the pages keep their place, and the
/// sidebar, and every other scroller in the window, starts afresh, exactly
/// where the installed build has it. Only the pages' place is carried.
#[test]
fn only_the_pages_keep_their_place_with_the_sidebar_open() {
    for into in [true, false] {
        let mut seen = Vec::new();
        for installed in [true, false] {
            INSTALLED.set(installed);
            let what = format!("into full screen {into}, installed {installed}");
            let mut app = App::open("lesson.pdf", even_pages);
            if !into {
                app.full_screen(true);
            }
            app.shortcut(Action::Thumbnails);
            app.tell_pdf(PdfMessage::GoTo {
                page: 6,
                point: Some(Point::new(0.0, 300.0)),
            });
            let pages = |scrollers: &[(Rectangle, Rectangle, Vector)]| {
                (0..scrollers.len())
                    .max_by(|a, b| scrollers[*a].1.area().total_cmp(&scrollers[*b].1.area()))
                    .unwrap()
            };
            let scrollers = app.scrollers();
            let (index, sidebar) = scrollers
                .iter()
                .enumerate()
                .filter(|(i, scroller)| {
                    *i != pages(&scrollers) && scroller.1.height > scroller.0.height + 400.0
                })
                .min_by(|a, b| a.1.0.x.total_cmp(&b.1.0.x))
                .map(|(i, scroller)| (i, scroller.0))
                .expect("the page sidebar");
            let before_sidebar = scrollers[index].2.y;
            app.pointer = mouse::Cursor::Available(iced::Point::new(
                sidebar.x + sidebar.width / 2.0,
                sidebar.y + sidebar.height / 2.0,
            ));
            app.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -250.0 },
            })]);
            app.pointer = mouse::Cursor::Unavailable;
            let before = app.scrollers();
            assert!(
                (before[index].2.y - before_sidebar).abs() > 100.0,
                "{what}: the sidebar not scrolled: {before:?}"
            );
            assert!(before[pages(&before)].2.y > 100.0, "{what}");
            let place = app.place();
            app.full_screen(into);
            let after = app.scrollers();
            let main = pages(&after);
            assert_eq!(main, pages(&before), "{what}");
            assert_eq!(after.len(), before.len(), "{what}");
            let shown = app.place();
            eprintln!(
                "SIDEBAR {what}: before {before:?} after {after:?} place {place:?} now {shown:?}"
            );
            let others: Vec<_> = after
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != main)
                .map(|(_, scroller)| scroller.2)
                .collect();
            if installed {
                seen.push(others);
            } else {
                assert_eq!(
                    others, seen[0],
                    "{what}: a scroller other than the pages kept"
                );
                assert_eq!(shown.0, place.0, "{what}: {place:?} became {shown:?}");
                assert!((shown.1.y - place.1.y).abs() <= 1.0, "{what}");
                assert!(counter_in_view(&mut app), "{what}: counter not in view");
            }
        }
    }
}

/// The title strip can change before or after the window size, with or
/// without a sidebar. Each phase gets a chance to settle.
#[test]
fn reading_place_across_title_and_size_events() {
    use prev::pdf::viewer::Zoom;
    for zoom in [
        Zoom::FitWidth,
        Zoom::FitPage,
        Zoom::ActualSize,
        Zoom::To(3.0),
    ] {
        for into in [true, false] {
            for at in ["partway down page 3", "in the gap just above page 3"] {
                for sidebar in [false, true] {
                    let what =
                        format!("{zoom:?}, into full screen {into}, {at}, sidebar {sidebar}");
                    for order in ["together", "strip first", "size first"] {
                        let mut app = App::open_pdf("lesson.pdf", even_pages);
                        if !into {
                            app.full_screen(true);
                        }
                        if sidebar {
                            app.shortcut(Action::Thumbnails);
                        }
                        app.tell_pdf(PdfMessage::Zoom(zoom));
                        app.tell_pdf(PdfMessage::GoTo {
                            page: 2,
                            point: Some(Point::new(0.0, 300.0)),
                        });
                        let x = app.pdf().viewer().unwrap().view.x;
                        if x != 0.0 {
                            app.tell_pdf(PdfMessage::ScrollBy { dx: -x, dy: 0.0 });
                        }
                        if at != "partway down page 3" {
                            let viewer = app.pdf().viewer().unwrap();
                            let top = viewer.layout.page_area(2).unwrap().y;
                            let dy = top - 3.0 - viewer.view.y;
                            app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy });
                        }
                        assert!(app.offset().y > 100.0, "{what}");
                        let place = app.place();
                        let (strip, size) = if into {
                            (0.0, FULL_SCREEN)
                        } else {
                            (TITLE_BAR, WINDOW)
                        };
                        match order {
                            "strip first" => app.frame(strip, app.size, into),
                            "size first" => {
                                app.frame(if into { TITLE_BAR } else { 0.0 }, size, !into)
                            }
                            _ => {}
                        }
                        app.full_screen(into);
                        let shown = app.place();
                        assert_eq!(shown.0, place.0, "{what}, {order}: {place:?} -> {shown:?}");
                        assert!(
                            (shown.1.y - place.1.y).abs() <= 1.0,
                            "{what}, {order}: {place:?} -> {shown:?}"
                        );
                        assert!(counter_in_view(&mut app), "{what}, {order}");
                    }
                }
            }
        }
    }
}

/// Only the eligible PDF window may carry its scroll position.
#[test]
fn only_the_reading_pdf_may_keep_its_place() {
    let picture = |path: &Path| {
        image::RgbaImage::from_pixel(3000, 4000, image::Rgba([200, 120, 40, 255]))
            .save(path)
            .unwrap()
    };
    let mut owners = App::open("lesson.pdf", even_pages);
    owners.tell_pdf(PdfMessage::GoTo {
        page: 2,
        point: Some(Point::new(0.0, 300.0)),
    });
    let window = &owners.prev.windows[&owners.id];
    assert!(keep_scrolling(window).is_some(), "the owner's case");
    assert_eq!(may_keep(window), keep_scrolling(window));
    let mut marked = App::open("scan.png", picture);
    let task = marked.prev.update(Message::Image(
        marked.doc(),
        image_window::Message::ToggleMarkup,
    ));
    marked.load(task);
    marked.settle(vec![]);
    let mut start = App::open("seed.md", |path| std::fs::write(path, "seed").unwrap());
    start_with_forty(&mut start);
    for (kind, app) in [
        ("two pages", {
            let mut app = App::open("lesson.pdf", even_pages);
            app.mode(ViewMode::TwoPages);
            app
        }),
        ("single page", {
            let mut app = App::open("lesson.pdf", even_pages);
            app.mode(ViewMode::SinglePage);
            app
        }),
        ("image", App::open("scan.png", picture)),
        ("image being marked up", marked),
        ("markdown", App::open("essay.md", essay_with_code)),
        ("start window", start),
    ] {
        for window in app.prev.windows.values() {
            assert_eq!(may_keep(window), None, "{kind}");
        }
    }
}

/// The printed page number survives deletion, rotation, copying and export
/// even when two pages have exactly the same dimensions.
fn numbered_packet(path: &Path, sizes: &[(u32, u32)]) {
    let count = sizes.len();
    let kids: Vec<_> = (3..3 + count).map(|id| format!("{id} 0 R")).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Count {count} /Kids [{}] >>",
            kids.join(" ")
        )
        .into_bytes(),
    ];
    let font = 3 + 2 * count;
    for (i, (w, h)) in sizes.iter().enumerate() {
        let contents = 3 + count + i;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Resources << /Font << /F1 {font} 0 R >> >> /Contents {contents} 0 R >>").into_bytes());
    }
    for i in 1..=count {
        objects.push(pdf_fixtures::stream_object(
            "",
            format!("BT /F1 18 Tf 36 72 Td ({i}) Tj ET").as_bytes(),
        ));
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

fn printed_numbers(app: &App) -> Vec<usize> {
    let viewer = app.pdf().viewer().unwrap();
    (0..viewer.page_count())
        .map(|index| {
            let page = iced::futures::executor::block_on(viewer.handle.display(index))
                .unwrap()
                .unwrap();
            let text = page.text().unwrap();
            text.text(text.select_all().expect("printed number"))
                .trim()
                .parse()
                .unwrap()
        })
        .collect()
}

fn check_resize_commands(width: u32, sizes: &[(u32, u32)], page: usize) {
    use pdf_window::PageAction;
    for command in [
        "rotate",
        "delete",
        "copy",
        "export",
        "next",
        "previous",
        "resize only",
    ] {
        let mut app = App::open_pdf("numbered.pdf", |path| numbered_packet(path, sizes));
        app.frame(TITLE_BAR, Size::new(width as f32, 700.0), false);
        let viewer = app.pdf().viewer().unwrap();
        let y = match width {
            // 48.44% of the way down the page, where 2199 was before
            // the change that left Preview's scroll bar strip beside pages with the
            // sidebar closed, which fits them a little smaller.
            705 => {
                let area = viewer.layout.page_area(page).unwrap();
                (area.y + 0.4844 * area.height).round()
            }
            900 => (viewer.layout.page_area(page).unwrap().y
                + 1200.0 * prev::pdf::layout::points_to_pixels(viewer.layout.zoom))
            .round(),
            520 => viewer.layout.page_area(page).unwrap().y.round(),
            _ => unreachable!(),
        };
        app.wheel_to(y);
        let place = app.place();
        if command == "resize only" {
            // Keep the native buttons and give the canvas the same final dimensions.
            app.frame(TITLE_BAR, FULL_SCREEN, false);
        } else {
            app.full_screen(true);
        }
        let after = app.place();
        assert_eq!(after.0, place.0);
        assert!((after.1.y - place.1.y).abs() <= 1.0);
        assert_eq!(app.shown(), (vec![page], true), "{width} {command}");
        let viewer = app.pdf().viewer().unwrap();
        assert!(viewer.selected_pages.is_empty());
        assert_eq!(viewer.current, page);
        let mut numbers: Vec<_> = (1..=sizes.len()).collect();
        let mut expected_sizes = sizes.to_vec();
        let written = match command {
            "rotate" => {
                app.page_action(PageAction::RotateRight);
                expected_sizes[page] = (sizes[page].1, sizes[page].0);
                app.saved_and_reopened()
            }
            "delete" => {
                app.page_action(PageAction::Delete);
                numbers.remove(page);
                expected_sizes.remove(page);
                if width == 900 {
                    // Surviving pages 5 and 6 (originals 6 and 7) now
                    // occupy the old offset. Issue a second page command.
                    assert_eq!(app.shown(), (vec![4, 5], true));
                    assert_eq!(app.pdf().viewer().unwrap().current, 4);
                    assert_eq!(printed_numbers(&app.copied()), [6]);
                }
                app.saved_and_reopened()
            }
            "copy" | "export" => {
                numbers = vec![page + 1];
                expected_sizes = vec![sizes[page]];
                if command == "copy" {
                    app.copied()
                } else {
                    app.exported()
                }
            }
            "next" | "previous" => {
                let next = command == "next";
                let expected = if next { page + 1 } else { page - 1 };
                app.tell_pdf(if next {
                    PdfMessage::NextPage
                } else {
                    PdfMessage::PreviousPage
                });
                assert_eq!(app.pdf().viewer().unwrap().current, expected);
                assert!(app.shown().0.contains(&expected));
                // Check the printed identity on arrival, too.
                assert_eq!(printed_numbers(&app.copied()), [expected + 1]);
                continue;
            }
            _ => continue,
        };
        assert_eq!(printed_numbers(&written), numbers, "{width} {command}");
        assert_eq!(written.page_sizes(), expected_sizes, "{width} {command}");
    }
}

#[test]
fn reading_place_numbered_letter_commands() {
    check_resize_commands(705, &[(612, 792); 10], 2);
}

#[test]
fn reading_place_tall_then_short_page_commands() {
    check_resize_commands(
        900,
        &[1200, 1200, 1600, 200, 650, 600, 600].map(|h| (600, h)),
        2,
    );
}

#[test]
fn reading_place_narrow_window_commands() {
    check_resize_commands(
        520,
        &[1200, 600, 600, 600, 600, 540, 580, 600, 600, 600, 600, 600].map(|h| (600, h)),
        5,
    );
}

#[test]
fn reading_place_uses_the_horizontal_offset_actually_shown() {
    let mut app = App::open_pdf("lesson.pdf", even_pages);
    app.full_screen(true);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(1.5)));
    // Full screen can display the entire width. iced can still hold a
    // larger requested horizontal offset than the reader actually sees.
    app.pending.push(Box::new(ScrollEach::new(2300.0, 0.0)));
    app.settle(vec![]);
    let before = app.place();
    assert_eq!(app.offset(), Vector::new(0.0, 2300.0));
    app.full_screen(false);
    let after = app.place();
    assert_eq!(after.0, before.0);
    assert!((after.1.y - before.1.y).abs() <= 1.0);
    assert_eq!(app.offset().x, 0.0);
}

#[test]
fn reading_place_keeps_explicit_navigation_through_short_pages() {
    let mut app = App::open_pdf("short.pdf", |p| pages_of(p, &[(600.0, 25.0); 8]));
    // Several pages (including the requested one) fit on screen at once.
    // A scroll that hits the end must not undo the page the reader chose.
    app.tell_pdf(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    let offset = app.offset();
    for page in 2..5 {
        app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy: 100.0 });
        assert_eq!(app.offset(), offset);
        assert_eq!(app.pdf().viewer().unwrap().current, page);
        app.tell_pdf(PdfMessage::NextPage);
        assert_eq!(app.pdf().viewer().unwrap().current, page + 1);
    }
}

#[test]
fn reading_place_after_zoom_or_mode_change_at_the_end() {
    let mut app = App::open_pdf("lesson.pdf", |path| numbered_packet(path, &[(600, 800); 5]));
    app.tell_pdf(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.1)));
    assert!(app.shown().0.contains(&4));
    assert_eq!(printed_numbers(&app.copied()), [5]);
    app.mode(ViewMode::SinglePage);
    app.tell_pdf(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    app.mode(ViewMode::Continuous);
    assert!(app.shown().0.contains(&4));
    assert_eq!(printed_numbers(&app.copied()), [5]);
}

impl App {
    fn enter_page_number(&mut self, number: usize) {
        use pdf_window::Message as Pdf;
        self.shortcut(Action::GoToPage);
        self.deliver(vec![
            Message::Pdf(self.doc(), Pdf::PageInputChanged(number.to_string())),
            Message::Pdf(self.doc(), Pdf::PageInputSubmitted),
        ]);
        self.settle(vec![]);
    }

    fn wheel_to(&mut self, y: f32) {
        for _ in 0..200 {
            let remaining = y - self.offset().y;
            if remaining.abs() < 0.5 {
                return;
            }
            self.wheel(-remaining.clamp(-80.0, 80.0));
        }
        panic!("could not scroll to {y}");
    }
}

const TALL_FIRST: [(u32, u32); 3] = [(600, 1802), (600, 200), (600, 800)];
const TALL_THIRD: [(u32, u32); 7] = [
    (600, 1200),
    (600, 1200),
    (600, 1600),
    (600, 200),
    (600, 650),
    (600, 600),
    (600, 600),
];

fn sliver_transition(enter: bool, order: &str) -> App {
    let sizes: &[_] = if enter { &TALL_FIRST } else { &TALL_THIRD };
    let mut app = App::open_pdf("numbered.pdf", |path| numbered_packet(path, sizes));
    app.original_window_canvas();
    if enter {
        app.shortcut(Action::ActualSize);
        app.wheel_to(1489.0);
    } else {
        app.frame(0., App::original_canvas(FULL_SCREEN, true), true);
        let v = app.pdf().viewer().unwrap();
        // 1195 points down the 1600 point page: back in the window, a
        // sliver of the next page under the title strip's 28 points shows.
        // (1200 before pages were fitted a little smaller with the
        // sidebar closed, leaving Preview's scroll bar strip beside them.)
        app.wheel_to(
            (v.layout.page_area(2).unwrap().y
                + 1195.0 * prev::pdf::layout::points_to_pixels(v.layout.zoom))
            .round(),
        );
    }
    let before = app.place();
    let (strip, size) = if enter {
        (0.0, App::original_canvas(FULL_SCREEN, true))
    } else {
        (TITLE_BAR, App::original_canvas(WINDOW, false))
    };
    match order {
        "strip first" => app.frame(strip, app.size, enter),
        "size first" => app.frame(if enter { TITLE_BAR } else { 0.0 }, size, !enter),
        "together" => {}
        _ => unreachable!(),
    }
    app.frame(strip, size, enter);
    let after = app.place();
    assert_eq!(before.0, after.0);
    assert!((before.1.y - after.1.y).abs() <= 1.0);
    let (bounds, _, at) = app.scroller();
    let v = app.pdf().viewer().unwrap();
    let page = if enter { 0 } else { 2 };
    let sliver = at.y + bounds.height - v.layout.page_area(page + 1).unwrap().y;
    assert!(
        sliver > 0.0 && sliver < if enter { 1.0 } else { 28.0 },
        "{order}: {sliver}"
    );
    assert!(v.selected_pages.is_empty());
    app
}

fn check_sliver_commands(enter: bool, order: &str) {
    use pdf_window::PageAction;
    let sizes: &[_] = if enter { &TALL_FIRST } else { &TALL_THIRD };
    let page: usize = if enter { 1 } else { 3 };
    for command in [
        "copy",
        "export",
        "rotate",
        "delete",
        "delete twice",
        "next",
        "previous",
    ] {
        let mut app = sliver_transition(enter, order);
        let mut ids: Vec<_> = (1..=sizes.len()).collect();
        match command {
            "delete" | "delete twice" => {
                app.page_action(PageAction::Delete);
                ids.retain(|&n| n != page);
                if command == "delete twice" {
                    assert_eq!(printed_numbers(&app), ids);
                    app.page_action(PageAction::Delete);
                    ids.retain(|&n| n != if enter { 3 } else { 6 });
                }
                assert_eq!(
                    printed_numbers(&app.saved_and_reopened()),
                    ids,
                    "{order} {command}"
                );
            }
            "rotate" => {
                app.page_action(PageAction::RotateRight);
                let reopened = app.saved_and_reopened();
                assert_eq!(printed_numbers(&reopened), ids);
                let mut rotated = sizes.to_vec();
                rotated[page - 1] = (sizes[page - 1].1, sizes[page - 1].0);
                assert_eq!(reopened.page_sizes(), rotated);
            }
            "copy" => assert_eq!(printed_numbers(&app.copied()), [page]),
            "export" => assert_eq!(printed_numbers(&app.exported()), [page]),
            _ => {
                let arriving = if command == "next" {
                    app.shortcut(Action::NextPage);
                    page + 1
                } else {
                    app.shortcut(Action::PreviousPage);
                    page.saturating_sub(1).max(1)
                };
                assert_eq!(
                    printed_numbers(&app.copied()),
                    [arriving],
                    "{order} {command}"
                );
            }
        }
    }
}

#[test]
fn reading_place_sliver_on_entry() {
    for order in ["together", "strip first", "size first"] {
        check_sliver_commands(true, order);
    }
}

#[test]
fn reading_place_sliver_on_exit() {
    for order in ["together", "strip first", "size first"] {
        check_sliver_commands(false, order);
    }
}

#[test]
fn reading_place_scroll_past_a_sliver() {
    let mut app = sliver_transition(true, "together");
    app.wheel(-4.0);
    assert_eq!(app.offset().y, 1493.0);
    app.page_action(pdf_window::PageAction::Delete);
    assert_eq!(printed_numbers(&app.saved_and_reopened()), [2, 3]);
}

#[test]
fn reading_place_repeated_actual_size() {
    let mut app = App::open_pdf("short.pdf", |p| {
        numbered_packet(p, &[(600, 810), (600, 180), (600, 180)])
    });
    app.shortcut(Action::ActualSize);
    app.enter_page_number(3);
    let before = app.scroller();
    app.shortcut(Action::ActualSize);
    assert_eq!(app.scroller(), before);
    assert_eq!(printed_numbers(&app.copied()), [3]);
    app.shortcut(Action::PreviousPage);
    assert_eq!(printed_numbers(&app.copied()), [2]);
    app.enter_page_number(3);
    app.shortcut(Action::ActualSize);
    app.page_action(pdf_window::PageAction::Delete);
    assert_eq!(printed_numbers(&app.saved_and_reopened()), [1, 2]);
}

#[test]
fn reading_place_zoom_at_last_letter_page() {
    let mut app = App::open_pdf("letter.pdf", |p| numbered_packet(p, &[(612, 792); 10]));
    for action in [Action::ZoomIn, Action::ZoomOut] {
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.25)));
        app.enter_page_number(10);
        app.shortcut(action);
        assert_eq!(printed_numbers(&app.copied()), [10], "{action:?}");
    }
}

#[test]
fn reading_place_chosen_among_five_visible_pages() {
    for change in ["zoom out", "mode", "apply redactions", "undo"] {
        let mut app = App::open_pdf("small.pdf", |p| numbered_packet(p, &[(600, 800); 5]));
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.1)));
        if change == "undo" {
            app.page_action(pdf_window::PageAction::RotateRight);
        }
        app.enter_page_number(1);
        for _ in 1..5 {
            app.shortcut(Action::NextPage);
        }
        assert_eq!(app.shown(), ((0..5).collect(), true));
        match change {
            "zoom out" => app.shortcut(Action::ZoomOut),
            "mode" => {
                app.mode(ViewMode::SinglePage);
                app.mode(ViewMode::Continuous);
            }
            "apply redactions" => {
                let task = app.prev.update(Message::Pdf(
                    app.doc(),
                    pdf_window::Message::ApplyRedactions,
                ));
                app.load(task);
                app.settle(vec![]);
            }
            _ => {
                let task = app.prev.shortcut(app.doc(), Action::Undo);
                app.load(task);
                app.settle(vec![]);
                assert_eq!(app.page_sizes()[0], (600, 800));
            }
        }
        assert_eq!(printed_numbers(&app.copied()), [5], "{change}");
    }
}

#[test]
fn reading_place_visits_each_short_page_with_viewport_reports() {
    let mut app = App::open_pdf("short.pdf", |p| numbered_packet(p, &[(600, 85); 8]));
    app.shortcut(Action::ActualSize);
    app.enter_page_number(1);
    for (action, page) in (2..=8)
        .map(|p| (Action::NextPage, p))
        .chain((1..8).rev().map(|p| (Action::PreviousPage, p)))
    {
        app.shortcut(action);
        // Deliver the displayed viewport even at the clamped end, where
        // iced can suppress a repeat report of the same drawn rectangle.
        let (bounds, _, at) = app.scroller();
        app.tell_pdf(PdfMessage::ViewChanged(prev::pdf::layout::Area {
            x: at.x,
            y: at.y,
            width: bounds.width,
            height: bounds.height,
        }));
        assert_eq!(printed_numbers(&app.copied()), [page], "{action:?}");
    }
}

#[test]
fn reading_place_short_page_before_a_tall_one() {
    for command in ["go to", "link", "back", "forward", "search"] {
        let mut app = App::open_pdf("mixed.pdf", |p| {
            numbered_packet(p, &[(600, 601), (600, 85), (600, 1802), (600, 800)])
        });
        app.frame(TITLE_BAR, Size::new(900.0, 982.0), false);
        app.shortcut(Action::ActualSize);
        match command {
            "go to" => app.enter_page_number(2),
            "link" => app.tell_pdf(PdfMessage::FollowLink(prev_pdf::engine::LinkTarget::Page {
                index: 1,
                point: None,
            })),
            "back" => {
                app.enter_page_number(2);
                app.enter_page_number(4);
                app.shortcut(Action::Back);
            }
            "forward" => {
                app.enter_page_number(2);
                app.shortcut(Action::Back);
                app.shortcut(Action::Forward);
            }
            _ => {
                app.enter_page_number(4);
                let task = app.prev.update(Message::Pdf(
                    app.doc(),
                    pdf_window::Message::Viewer(PdfMessage::SearchChanged("2".into())),
                ));
                app.load(task);
                app.settle(vec![]);
                assert!(
                    app.pdf()
                        .viewer()
                        .unwrap()
                        .page_matches(1)
                        .any(|(_, active)| active)
                );
            }
        }
        assert_eq!(printed_numbers(&app.copied()), [2], "{command}");
        app.wheel(-4.0);
        let expected = if matches!(command, "link" | "search") {
            2
        } else {
            3
        };
        assert_eq!(
            printed_numbers(&app.copied()),
            [expected],
            "{command} then wheel"
        );
    }
}

#[test]
fn reading_place_clamps_after_deleting_the_last_anchor() {
    let mut app = App::open_pdf("end.pdf", |p| {
        numbered_packet(p, &[(600, 600), (600, 600), (600, 1600)])
    });
    app.shortcut(Action::ActualSize);
    app.wheel(-30000.0);
    assert_eq!(app.place().0, 2);
    let before = app.offset().y;
    let task = app.prev.update(Message::Pdf(
        app.doc(),
        pdf_window::Message::PageAction(pdf_window::PageAction::Delete),
    ));
    app.load(task);
    let model_y = app.pdf().viewer().unwrap().view.y;
    app.settle(vec![]);
    let (bounds, content, at) = app.scroller();
    assert!(at.y < before);
    assert!(
        (model_y - at.y).abs() <= 0.5,
        "viewer before redraw {model_y}, drawn {}",
        at.y
    );
    assert_eq!(at.y, (content.height - bounds.height).round());
    assert!((app.pdf().viewer().unwrap().view.y - at.y).abs() <= 0.5);
    assert_eq!(printed_numbers(&app.copied()), [2]);
    assert_eq!(printed_numbers(&app.saved_and_reopened()), [1, 2]);
}

#[test]
fn reading_place_zoom_over_a_wheel_position() {
    let mut app = App::open_pdf("letters.pdf", |p| numbered_packet(p, &[(612, 792); 4]));
    app.shortcut(Action::ActualSize);
    app.original_window_canvas();
    app.wheel_to(774.0);
    assert_eq!(printed_numbers(&app.copied()), [2]);
    // Page 2 used to contain the centre. Zooming about the top leaves
    // less than eleven pixels of it at the bottom. No one chose page 2.
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::By {
        factor: 2.11,
        anchor: (450.0, 2.0),
    }));
    let (bounds, _, at) = app.scroller();
    let v = app.pdf().viewer().unwrap();
    let overlap = at.y + bounds.height - v.layout.page_area(1).unwrap().y;
    assert!((10.0..11.0).contains(&overlap));
    assert_eq!(printed_numbers(&app.copied()), [1]);
}

#[test]
fn reading_place_undo_renumbers_the_chosen_page() {
    let mut app = App::open_pdf("numbered.pdf", |p| numbered_packet(p, &[(600, 600); 5]));
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(0.1)));
    app.enter_page_number(1);
    app.page_action(pdf_window::PageAction::InsertBlank);
    app.enter_page_number(4);
    assert_eq!(printed_numbers(&app.copied()), [3]);
    let task = app.prev.shortcut(app.doc(), Action::Undo);
    app.load(task);
    app.settle(vec![]);
    assert_eq!(printed_numbers(&app), [1, 2, 3, 4, 5]);
    let (bounds, _, at) = app.scroller();
    app.tell_pdf(PdfMessage::ViewChanged(prev::pdf::layout::Area {
        x: at.x,
        y: at.y,
        width: bounds.width,
        height: bounds.height,
    }));
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

#[test]
fn reading_place_zoom_with_no_rounding_report() {
    let mut app = App::open_pdf("numbered.pdf", |p| {
        numbered_packet(p, &[(600, 1500), (600, 240), (600, 800)])
    });
    app.shortcut(Action::ActualSize);
    app.wheel_to(1664.0);
    assert_eq!(printed_numbers(&app.copied()), [1]);
    // Zoom about the lower edge of the viewport. Both offsets land
    // exactly on a pixel, so the canvas need not report a correction.
    let bounds = app.scroller().0;
    app.pointer = mouse::Cursor::Available(iced::Point::new(bounds.x + 450.0, bounds.y + 600.0));
    app.settle(vec![
        Event::Keyboard(keyboard::Event::ModifiersChanged(Modifiers::LOGO)),
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines {
                x: 0.0,
                y: 2.0_f32.log(1.1),
            },
        }),
    ]);
    assert_eq!(app.pdf().viewer().unwrap().layout.zoom, 2.0);
    // The page
    // fills the reading area, 900 less the two 4 pt margins and the scroll
    // bar's 8 pt track, 884 px, where the pointer 446 px in is over
    // 302.71 pt; at 2x that is 4 + 807.2 - 450 = 361.2, drawn at 361.
    assert_eq!(app.offset(), Vector::new(361.0, 3916.0));
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

#[test]
fn reading_place_clamped_page_down_keeps_the_choice_for_zoom() {
    let mut app = App::open_pdf("numbered.pdf", |p| {
        numbered_packet(p, &[(600, 812), (600, 180), (600, 180)])
    });
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(2);
    let before = app.offset();
    // Page Down at the bottom clamps to 986.667 while iced draws 987.
    // The same pixels are on screen, including the explicitly chosen 2.
    app.tell_pdf(PdfMessage::ScrollBy { dx: 0.0, dy: 616.0 });
    assert_eq!(before.y, 987.0);
    assert_eq!(app.offset(), before);
    app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::By {
        factor: 1.5,
        anchor: (450.0, 600.0),
    }));
    // The held point is 446/884 of the way across the page that
    // just fills the reading area (see the test above): 4 + 302.71 pt at
    // 1.5x, less the 450 px anchor, is 159.4, drawn at 159.
    assert_eq!(app.offset(), Vector::new(159.0, 1768.0));
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

fn choose_second_thumbnail(app: &mut App) {
    use pdf_window::Message as Pdf;
    app.shortcut(Action::Thumbnails);
    app.deliver(vec![
        Message::Pdf(app.doc(), Pdf::ThumbnailPressed(1)),
        Message::Pdf(app.doc(), Pdf::ThumbnailsReleased),
    ]);
    app.settle(vec![]);
}

fn press_key(app: &mut App, key: keyboard::key::Named) {
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(key),
        Modifiers::empty(),
    )]);
    app.settle(vec![]);
}

#[test]
fn keyboard_scrolling_releases_a_thumbnail_that_left_the_view() {
    let mut app = App::open_pdf("selected.pdf", |p| {
        numbered_packet(p, &[(600, 601), (600, 85), (600, 1802), (600, 800)])
    });
    app.shortcut(Action::ActualSize);
    choose_second_thumbnail(&mut app);
    assert_eq!(app.offset().y, 813.0);
    app.wheel(-4.0);
    assert_eq!(app.offset().y, 817.0);
    let check_selection = |app: &mut App| {
        let viewer = app.pdf().viewer().unwrap();
        assert_eq!(viewer.current, 1);
        assert_eq!(
            viewer.selected_pages.iter().copied().collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(printed_numbers(&app.copied()), [2]);
    };
    check_selection(&mut app);

    // The scroll itself must release the thumbnail even at an exact pixel offset.
    for _ in 0..4 {
        press_key(&mut app, keyboard::key::Named::ArrowDown);
    }
    assert_eq!(app.offset().y, 1009.0);
    assert_eq!(app.shown().0, [2]);
    assert!(app.pdf().viewer().unwrap().selected_pages.is_empty());
    assert_eq!(printed_numbers(&app.copied()), [3]);
    // A subsequent wheel report keeps sheet 3 current.
    app.wheel(-1.0);
    assert!(app.pdf().viewer().unwrap().selected_pages.is_empty());
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

const MIXED_HEIGHTS: [(u32, u32); 4] = [(600, 601), (600, 85), (600, 1802), (600, 800)];

fn actual_size_at_two(sizes: &[(u32, u32)]) -> App {
    let mut app = App::open_pdf("packet.pdf", |p| numbered_packet(p, sizes));
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(2);
    app
}

#[test]
fn round_three_exact_keyboard_scrolling() {
    use keyboard::key::Named::*;
    let mut app = actual_size_at_two(&[(600, 601), (600, 85), (600, 550), (600, 800), (600, 650)]);
    for _ in 0..4 {
        press_key(&mut app, ArrowDown);
    }
    assert_eq!(app.offset().y, 1005.0);
    assert_eq!(app.shown().0, [2]);
    app.page_action(pdf_window::PageAction::Delete);
    assert_eq!(printed_numbers(&app.saved_and_reopened()), [1, 2, 4, 5]);

    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.wheel(-4.0);
    for _ in 0..11 {
        press_key(&mut app, ArrowUp);
    }
    assert_eq!(app.offset().y, 289.0);
    assert_eq!(printed_numbers(&app.copied()), [1]);

    let mut app = actual_size_at_two(&[(800, 601), (800, 85), (800, 420), (800, 800), (800, 650)]);
    app.frame(
        TITLE_BAR,
        App::original_canvas(Size::new(900.0, 684.0), false),
        false,
    );
    let before = app.offset().y;
    press_key(&mut app, PageDown);
    assert_eq!(app.offset().y - before, 540.0);
    assert_eq!(printed_numbers(&app.copied()), [4]);
}

#[test]
fn round_three_edge_scroll() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    let mut app = actual_size_at_two(&[(800, 601), (800, 85), (800, 420), (800, 800), (800, 650)]);
    app.deliver(vec![Message::Pdf(
        app.doc(),
        pdf_window::Message::Edit(EditMessage::SetTool(Tool::Area)),
    )]);
    app.settle(vec![]);
    let top = app.offset().y;
    let height = app.scroller().0.height;
    app.tell_pdf(PdfMessage::Press {
        x: 80.0,
        y: top + 35.0,
        clicks: 1,
        link: None,
    });
    app.tell_pdf(PdfMessage::Drag {
        x: 180.0,
        y: top + height + 80.0,
    });
    for _ in 0..8 {
        app.tell_pdf(PdfMessage::EdgeScroll);
    }
    let end = app.offset().y;
    assert_eq!(end - top, 192.0);
    app.tell_pdf(PdfMessage::Release {
        x: 180.0,
        y: end + height + 80.0,
    });
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

#[test]
fn round_three_fit_page_resizes() {
    use prev::pdf::viewer::Zoom;
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.wheel(-4.0);
    app.tell_pdf(PdfMessage::Zoom(Zoom::FitPage));
    let zoom = app.pdf().viewer().unwrap().layout.zoom;
    assert!((0.24..0.25).contains(&zoom));
    for width in [901.0, 910.0, 900.0] {
        app.frame(
            TITLE_BAR,
            App::original_canvas(Size::new(width, 700.0), false),
            false,
        );
        assert_eq!(app.pdf().viewer().unwrap().layout.zoom, zoom);
        assert_eq!(printed_numbers(&app.copied()), [3]);
    }
}

#[test]
fn round_three_cosmetic_resize() {
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    for (width, height) in [(901.0, 700.0), (901.0, 701.0)] {
        app.frame(
            TITLE_BAR,
            App::original_canvas(Size::new(width, height), false),
            false,
        );
        assert_eq!(printed_numbers(&app.copied()), [2]);
    }
    app.shortcut(Action::Thumbnails);
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

fn find_text(app: &mut App, query: &str) {
    let msg = PdfMessage::SearchChanged(query.into());
    let task = app
        .prev
        .update(Message::Pdf(app.doc(), pdf_window::Message::Viewer(msg)));
    app.load(task);
    app.settle(vec![]);
}

#[test]
fn round_three_visible_search_and_wrap() {
    let mut app = actual_size_at_two(&[(600, 601), (600, 85), (600, 350), (600, 800), (600, 650)]);
    let before = app.offset();
    find_text(&mut app, "3");
    for action in [None, Some(Action::FindNext), Some(Action::FindPrevious)] {
        if let Some(action) = action {
            app.enter_page_number(2);
            app.shortcut(action);
        }
        assert_eq!(app.offset(), before);
        assert!(
            app.pdf()
                .viewer()
                .unwrap()
                .page_matches(2)
                .any(|(_, active)| active)
        );
        assert_eq!(printed_numbers(&app.copied()), [3]);
    }
}

#[test]
fn inserted_pages_highlight_the_result_and_target_only_the_landing_sheet() {
    let mut app = App::open_pdf("original.pdf", |p| numbered_packet(p, &[(612, 792); 3]));
    let path = app._dir.path().join("insert.pdf");
    numbered_packet(&path, &[(600, 900); 3]);
    let task = app.prev.update(Message::Pdf(
        app.doc(),
        pdf_window::Message::InsertChosen(Ok(vec![path])),
    ));
    app.load(task);
    app.settle(vec![]);
    let viewer = app.pdf().viewer().unwrap();
    assert_eq!(viewer.page_count(), 6);
    assert_eq!(viewer.target_pages(), [1]);
    assert!(app.shown().1);
    app.shortcut(Action::ActualSize);
    app.wheel(-20_000.0);
    assert_eq!(app.pdf().viewer().unwrap().target_pages(), [5]);
    app.page_action(pdf_window::PageAction::Delete);
    assert_eq!(printed_numbers(&app.saved_and_reopened()), [1, 1, 2, 3, 2]);
}

#[test]
fn round_three_search_clamped_to_top() {
    // The number on page 1 is near the top on this short sheet.
    let mut app = App::open_pdf("search.pdf", |p| {
        numbered_packet(
            p,
            &[(612, 85), (612, 792), (612, 792), (612, 792), (612, 792)],
        )
    });
    app.enter_page_number(5);
    find_text(&mut app, "1");
    assert_eq!(app.offset().y, 0.0);
    assert_eq!(printed_numbers(&app.copied()), [1]);
}

fn read_tool(app: &mut App, name: &str) -> serde_json::Value {
    let (tx, rx) = std::sync::mpsc::channel();
    let call = prev::control::Call::local(
        "tools/call",
        serde_json::json!({
            "name": name, "arguments": {"window": tools::number(app.id)}
        }),
        move |result| tx.send(result).unwrap(),
    );
    let task = app.prev.run_tool_for_user(call, "fixture reader".into());
    if name == "page_text" {
        app.load(task);
    } else {
        app.absorb(task);
    }
    app.settle(vec![]);
    rx.recv_timeout(std::time::Duration::from_secs(4))
        .unwrap()
        .unwrap()["structuredContent"]
        .clone()
}

#[test]
fn round_three_assistant_reads_counter() {
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    for selected in [false, true] {
        if selected {
            choose_second_thumbnail(&mut app);
        }
        assert_eq!(
            tools::view_note(&app.prev, app.doc()).as_deref(),
            Some("Page 2 of 4 is in view.")
        );
        assert_eq!(read_tool(&mut app, "current_view")["page"], 2);
        let page = read_tool(&mut app, "page_text");
        assert_eq!(page["page"], 2);
        assert_eq!(page["lines"][0]["text"], "2");
        assert_eq!(printed_numbers(&app.copied()), [2]);
    }
}

#[test]
fn round_three_zoom_drops_a_sliver() {
    use prev::pdf::viewer::Zoom;
    let packet = [(600, 800), (600, 85), (600, 300), (600, 800)];
    let mut app = actual_size_at_two(&packet);
    // Match the old zoom anchor, 16 logical points above the selected sheet.
    app.tell_pdf(PdfMessage::GoTo {
        page: 1,
        point: Some(Point::new(0.0, -12.0)),
    });
    app.tell_pdf(PdfMessage::Zoom(Zoom::To(1.77)));
    let remaining = |app: &mut App| {
        let y = app.offset().y;
        app.pdf()
            .viewer()
            .unwrap()
            .layout
            .page_area(1)
            .unwrap()
            .bottom()
            - y
    };
    assert!((0.0..1.0).contains(&remaining(&mut app)));
    assert_eq!(printed_numbers(&app.copied()), [3]);
    let mut app = actual_size_at_two(&packet);
    // Match the old zoom anchor, 16 logical points above the selected sheet.
    app.tell_pdf(PdfMessage::GoTo {
        page: 1,
        point: Some(Point::new(0.0, -12.0)),
    });
    for (overlap, expected) in [(88.0, 2), (36.0, 3)] {
        app.shortcut(Action::ZoomIn);
        assert!((remaining(&mut app) - overlap).abs() < 1.5);
        assert_eq!(printed_numbers(&app.copied()), [expected]);
    }
}

#[test]
fn round_three_deselection_settles_immediately() {
    use pdf_window::Message as Pdf;
    let mut app = App::open_pdf("packet.pdf", |p| numbered_packet(p, &TALL_FIRST));
    app.shortcut(Action::ActualSize);
    app.shortcut(Action::Thumbnails);
    app.deliver(vec![
        Message::Pdf(app.doc(), Pdf::ThumbnailPressed(2)),
        Message::Pdf(app.doc(), Pdf::ThumbnailsReleased),
    ]);
    app.settle(vec![]);
    assert_eq!(printed_numbers(&app.copied()), [3]);

    // One wheel report leaves all of the old selected page off screen.
    // The selected-mode ranking names page 2, a four-pixel sliver; this
    // clears the selection. In that same update page 1 must take over.
    let viewer = app.pdf().viewer().unwrap();
    let target = (viewer.layout.page_area(1).unwrap().y - viewer.view.height + 4.0).round();
    let distance = app.offset().y - target;
    app.wheel(distance);
    assert_eq!(app.offset().y, target);
    let viewer = app.pdf().viewer().unwrap();
    assert_eq!(viewer.layout.visible_pages(&viewer.view).first(), Some(&1));
    assert!(viewer.selected_pages.is_empty());
    assert_eq!(printed_numbers(&app.copied()), [1]);
}

#[test]
fn round_three_ordinary_zoom_out_past_a_sliver() {
    let mut app = App::open_pdf("tall.pdf", |p| {
        numbered_packet(p, &[(600, 1496), (600, 200), (600, 800)])
    });
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.wheel_to(1317.0);
    app.shortcut(Action::ZoomOut);
    let viewer = app.pdf().viewer().unwrap();
    let sliver = viewer.view.bottom() - viewer.layout.page_area(1).unwrap().y;
    assert!((0.0..1.0).contains(&sliver));
    assert_eq!(printed_numbers(&app.copied()), [1]);
}

#[test]
fn round_three_already_visible_point_is_a_destination() {
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    let before = app.offset();
    app.tell_pdf(PdfMessage::PointAt {
        page: 2,
        rect: Rect::new(50.0, 25.0, 65.0, 40.0),
        id: 1,
        seconds: 0.0,
    });
    assert_eq!(app.offset(), before);
    assert_eq!(printed_numbers(&app.copied()), [3]);
}

#[test]
fn round_three_offscreen_destinations_preserve_navigation_offsets() {
    let mut app = actual_size_at_two(&MIXED_HEIGHTS);
    app.tell_pdf(PdfMessage::Show {
        page: 1,
        point: Point::new(100.0, 600.0),
        fit: None,
    });
    assert_eq!(app.offset().y, 1305.0);
    assert_eq!(app.shown(), (vec![2], true));
    assert_eq!(printed_numbers(&app.copied()), [3]);

    let mut app = App::open_pdf("history.pdf", |p| {
        numbered_packet(p, &[(600, 810), (600, 180), (600, 180)])
    });
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(3);
    app.enter_page_number(1);
    app.frame(
        TITLE_BAR,
        App::original_canvas(Size::new(900.0, 380.0), false),
        false,
    );
    app.shortcut(Action::Back);
    assert_eq!(app.offset().y, 984.0);
    assert_eq!(app.shown(), (vec![0, 1], true));
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

#[test]
fn round_three_visible_mark_on_a_sliver() {
    let mut app = App::open_pdf("foot.pdf", |p| {
        numbered_packet(p, &[(600, 601), (600, 1802)])
    });
    app.shortcut(Action::ActualSize);
    let end = app
        .pdf()
        .viewer()
        .unwrap()
        .layout
        .page_area(0)
        .unwrap()
        .bottom();
    app.wheel_to((end - 116.0).round());
    let before = app.offset();
    // Both the printed "1" and this rectangle are near the foot of sheet 1.
    find_text(&mut app, "1");
    assert_eq!(app.offset(), before);
    assert!(
        app.pdf()
            .viewer()
            .unwrap()
            .page_matches(0)
            .any(|(_, active)| active)
    );
    assert_eq!(printed_numbers(&app.copied()), [1]);
    // Deliver a fractional wheel delta without a redraw. The destination
    // survives a 16-point nudge and releases as soon as the sheet is gone.
    app.pointer = mouse::Cursor::Available(iced::Point::new(450.0, 300.0));
    let wheel = |app: &mut App, dy| {
        let events = [Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        })];
        let messages = app.pass(&events);
        app.deliver(messages);
    };
    wheel(&mut app, -16.25);
    assert!((app.pdf().viewer().unwrap().view.y - before.y - 16.25).abs() < 0.01);
    assert_eq!(app.pdf().viewer().unwrap().target_pages(), [0]);
    wheel(&mut app, -160.0);
    assert_eq!(app.shown(), (vec![1], true));
    app.wheel_to(before.y);
    app.tell_pdf(PdfMessage::PointAt {
        page: 0,
        rect: Rect::new(40.0, 550.0, 60.0, 560.0),
        id: 2,
        seconds: 0.0,
    });
    assert_eq!(app.offset(), before);
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

#[test]
fn round_three_second_delete_after_removing_current() {
    let sizes = [(600, 600), (600, 1800), (600, 180), (600, 1000), (600, 600)];
    for offset in [234.0, 100.0] {
        let mut app = actual_size_at_two(&sizes);
        let start = app.pdf().viewer().unwrap().layout.page_area(1).unwrap().y;
        app.wheel_to((start + offset).round());
        assert_eq!(printed_numbers(&app.copied()), [2]);
        app.page_action(pdf_window::PageAction::Delete);
        let viewer = app.pdf().viewer().unwrap();
        let remaining = viewer.layout.page_area(1).unwrap().bottom() - viewer.view.y;
        assert!((remaining - (240.0 - offset)).abs() < 1.0);
        assert_eq!(printed_numbers(&app.copied()), [4]);
        app.page_action(pdf_window::PageAction::Delete);
        assert_eq!(printed_numbers(&app.saved_and_reopened()), [1, 3, 5]);
    }
}

#[test]
fn round_three_reading_line_at_document_ends_and_gap() {
    for (heights, bottom) in [([1800, 200], true), ([200, 1800], false)] {
        let mut app = App::open_pdf("ends.pdf", |p| {
            numbered_packet(p, &heights.map(|h| (600, h)))
        });
        app.shortcut(Action::ActualSize);
        app.wheel(-10000.0);
        if bottom {
            app.enter_page_number(2);
            app.wheel(1.0);
            assert_eq!(printed_numbers(&app.copied()), [2]);
        } else {
            app.wheel(10000.0);
            assert_eq!(printed_numbers(&app.copied()), [1]);
        }
    }
    let mut app = App::open_pdf("gap.pdf", |p| numbered_packet(p, &[(612, 792); 2]));
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.wheel_to(754.0);
    assert_eq!(printed_numbers(&app.copied()), [1]);
    app.wheel(-1.0);
    assert_eq!(printed_numbers(&app.copied()), [2]);
}

/// The reviewer's three input PDFs (a Letter packet, the same with one A4
/// sheet, and a mixed packet), from the folder in `PREV_REVIEW_INPUTS`:
/// read on page 6 at Fit Width and at 300%, into full screen and out in
/// each order, the page under the middle of the view is page 6 throughout,
/// and Copy then puts page 6 on the clipboard.
#[test]
#[ignore = "needs the reviewer's files; run by hand with PREV_REVIEW_INPUTS set"]
fn the_reviewers_inputs_keep_page_six_and_copy_it() {
    use prev::pdf::viewer::Zoom;
    let folder = PathBuf::from(std::env::var_os("PREV_REVIEW_INPUTS").expect("the folder"));
    let text = |app: &App, page: usize| {
        let viewer = app.pdf().viewer().unwrap();
        let display = iced::futures::executor::block_on(viewer.handle.display(page))
            .unwrap()
            .unwrap();
        let text = display.text().unwrap();
        text.select_all()
            .map(|all| text.text(all))
            .unwrap_or_default()
    };
    let middle = |app: &mut App| {
        let (bounds, _, offset) = app.scroller();
        app.pdf()
            .viewer()
            .unwrap()
            .layout
            .hit_nearest(
                offset.x + bounds.width / 2.0,
                offset.y + bounds.height / 2.0,
            )
            .unwrap()
            .0
    };
    for name in ["letter-input.pdf", "single-a4-input.pdf", "mixed-input.pdf"] {
        for zoom in [Zoom::FitWidth, Zoom::To(3.0)] {
            for order in ["together", "strip first", "size first"] {
                let what = format!("{name}, {zoom:?}, {order}");
                let source = folder.join(name);
                let mut app = App::open_pdf(name, |path| {
                    std::fs::copy(&source, path).unwrap();
                });
                app.tell_pdf(PdfMessage::Zoom(zoom));
                app.tell_pdf(PdfMessage::GoTo {
                    page: 5,
                    point: Some(Point::new(0.0, 200.0)),
                });
                assert_eq!(middle(&mut app), 5, "{what}: not reading page 6");
                let kept = app.pdf().place_to_keep().is_some();
                for into in [true, false] {
                    let (strip, size) = if into {
                        (0.0, FULL_SCREEN)
                    } else {
                        (TITLE_BAR, WINDOW)
                    };
                    match order {
                        "strip first" => app.frame(strip, app.size, into),
                        "size first" => app.frame(if into { TITLE_BAR } else { 0.0 }, size, !into),
                        _ => {}
                    }
                    app.full_screen(into);
                    assert_eq!(
                        middle(&mut app),
                        5,
                        "{what}, into {into}: kept {kept}, page {} in the middle",
                        middle(&mut app) + 1
                    );
                    assert_eq!(app.pdf().viewer().unwrap().target_pages(), [5], "{what}");
                }
                let want = text(&app, 5);
                let copied = app.copied();
                assert_eq!(copied.page_sizes().len(), 1, "{what}");
                assert_eq!(
                    copied.page_sizes()[0],
                    app.page_sizes()[5],
                    "{what}: Copy gave another page"
                );
                assert_eq!(text(&copied, 0), want, "{what}: Copy gave another page");
                eprintln!(
                    "CHECKED {what}: kept {kept}, text {:?}",
                    want.chars().take(40).collect::<String>()
                );
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod display_pacing {
    use super::*;
    use std::time::{Duration, Instant};
    use winit::dpi::PhysicalPosition;
    use winit::event::{DeviceId, MacScrollSample, MouseScrollDelta, TouchPhase, WindowEvent};
    use winit::platform::macos::pacing::{ScrollQueue, ordered_groups};

    fn wheel(x: f64, dy: f64, phase: TouchPhase) -> MacScrollSample {
        let device_id = DeviceId::dummy();
        let delta = MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, dy));
        MacScrollSample {
            received: Instant::now(),
            delta,
            magnification: None,
            touch_phase: 4,
            momentum_phase: 0,
            allows_command_zoom: true,
            events: vec![
                WindowEvent::CursorMoved {
                    device_id,
                    position: PhysicalPosition::new(x, 300.0),
                },
                WindowEvent::MouseWheel {
                    device_id,
                    delta,
                    phase,
                },
            ],
        }
    }

    #[test]
    fn phases_anchors_and_pinch_twins_keep_native_order() {
        let mut queue = ScrollQueue::default();
        let mut samples = vec![
            wheel(100.0, -1.0, TouchPhase::Started),
            wheel(100.0, 2.0, TouchPhase::Moved),
        ];
        samples[0].touch_phase = 1;
        samples[1].touch_phase = 0;
        samples[1].momentum_phase = 4;
        let mut pinch = wheel(240.0, 3.0, TouchPhase::Moved);
        pinch.magnification = Some(0.1);
        let held = winit::event::Modifiers::default();
        let command = winit::event::Modifiers::from(winit::keyboard::ModifiersState::SUPER);
        pinch.events.splice(
            1..1,
            [
                WindowEvent::PinchGesture {
                    device_id: DeviceId::dummy(),
                    delta: 0.1,
                    phase: TouchPhase::Moved,
                },
                WindowEvent::ModifiersChanged(command),
            ],
        );
        pinch.events.push(WindowEvent::ModifiersChanged(held));
        samples.push(pinch);
        samples.push(wheel(240.0, 0.0, TouchPhase::Ended));
        for sample in samples.clone() {
            queue.push(sample);
        }
        let pending = queue.drain();
        assert_eq!(pending, samples);
        assert!(queue.drain().is_empty());
        let groups = ordered_groups(pending);
        // Active finger touch (`samples[0]`), coasting momentum (`samples[1]`),
        // and the pinch/end group stay separated so momentum never inherits
        // Command-zoom permission while preserving exact native event order.
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].len(), 2);
        assert_eq!(groups[1].len(), 2);
        assert_eq!(groups[2].iter().filter(|input| !input.broadcast).count(), 2);
        let events: Vec<_> = groups.into_iter().flatten().map(|i| i.event).collect();
        assert_eq!(
            events,
            samples
                .into_iter()
                .flat_map(|s| s.events)
                .collect::<Vec<_>>()
        );
        let converted: Vec<_> = events
            .into_iter()
            .filter_map(|event| {
                iced_winit::conversion::window_event(
                    event,
                    1.0,
                    winit::keyboard::ModifiersState::empty(),
                )
            })
            .collect();
        // Three real wheel events and one converted pinch. Iced drops the native twin.
        assert_eq!(
            converted
                .iter()
                .filter(|e| matches!(e, Event::Mouse(mouse::Event::WheelScrolled { .. })))
                .count(),
            4
        );
    }

    #[test]
    fn idle_tail_stops_at_a_second_and_animation_extends_it() {
        let start = Instant::now();
        for hz in [60u32, 80, 120] {
            let mut queue = ScrollQueue::default();
            assert!(!queue.needs_tick(start));
            queue.arm(start);
            let active = (1..=hz * 3)
                .filter(|i| {
                    queue.needs_tick(start + Duration::from_secs_f64(*i as f64 / hz as f64))
                })
                .count();
            assert_eq!(active, (hz - 1) as usize);
            queue.arm(start + Duration::from_millis(800));
            assert!(queue.needs_tick(start + Duration::from_millis(1799)));
            assert!(!queue.needs_tick(start + Duration::from_millis(1800)));
            queue.push(wheel(100.0, 1.0, TouchPhase::Moved));
            assert!(queue.needs_tick(start + Duration::from_secs(4)));
            assert_eq!(queue.drain().len(), 1);
            queue.stop();
            assert!(!queue.needs_tick(start + Duration::from_secs(4)));
        }
    }

    fn gesture_sample(x: f64, y: f64, dy: f64, pinch: Option<f64>) -> MacScrollSample {
        let device_id = DeviceId::dummy();
        let delta = |v| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, v));
        let mut events = vec![WindowEvent::CursorMoved {
            device_id,
            position: PhysicalPosition::new(x, y),
        }];
        if let Some(mag) = pinch {
            events.push(WindowEvent::PinchGesture {
                device_id,
                delta: mag,
                phase: TouchPhase::Moved,
            });
            events.push(WindowEvent::ModifiersChanged(
                winit::keyboard::ModifiersState::SUPER.into(),
            ));
        }
        let motion = pinch.map_or(dy, |m| 3.0 * m.ln_1p() / 1.1_f64.ln());
        events.push(WindowEvent::MouseWheel {
            device_id,
            delta: delta(motion),
            phase: TouchPhase::Moved,
        });
        if pinch.is_some() {
            events.push(WindowEvent::ModifiersChanged(
                winit::keyboard::ModifiersState::empty().into(),
            ));
        }
        MacScrollSample {
            received: Instant::now(),
            delta: delta(dy),
            magnification: pinch,
            touch_phase: 4,
            momentum_phase: 0,
            allows_command_zoom: true,
            events,
        }
    }

    // Match the shell's per-anchor widget updates, first viewport pass, two
    // possible application updates and subsequent layout/viewport reports.
    // This adapter has no AppKit delivery, asynchronous subscriptions or surface.
    fn flush_motion(app: &mut App, samples: Vec<MacScrollSample>) {
        assert!(app.pending.is_empty());
        let redraw = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
        let mut messages = vec![];
        let mut ui = UserInterface::build(
            app.prev.view(app.id),
            app.size,
            app.cache.take().unwrap_or_default(),
            &mut app.renderer,
        );
        for group in ordered_groups(samples) {
            let allows_zoom = group.first().map_or(true, |e| e.allows_command_zoom);
            let is_pinch = group.iter().any(|e| e.is_pinch);
            let mut inputs = Vec::new();
            for event in group {
                if let Some(input) = iced_winit::conversion::window_event(
                    event.event,
                    1.0,
                    winit::keyboard::ModifiersState::empty(),
                ) {
                    if let Event::Mouse(mouse::Event::CursorMoved { position }) = &input {
                        app.pointer = mouse::Cursor::Available(*position);
                    }
                    inputs.push(input);
                }
            }
            winit::platform::pinch::set_wheel_zoom_allowed(allows_zoom);
            winit::platform::pinch::set_pinch_active(is_pinch);
            let _ = ui.update(
                &inputs,
                app.pointer,
                &mut app.renderer,
                &mut clipboard::Null,
                &mut messages,
            );
        }
        winit::platform::pinch::set_wheel_zoom_allowed(true);
        winit::platform::pinch::set_pinch_active(false);
        let _ = ui.update(
            std::slice::from_ref(&redraw),
            app.pointer,
            &mut app.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        app.cache = Some(ui.into_cache());
        for _ in 0..2 {
            if messages.is_empty() {
                return;
            }
            app.deliver(messages);
            messages = app.pass(std::slice::from_ref(&redraw));
        }
        assert!(
            messages.is_empty(),
            "motion exceeded the shell's two update passes"
        );
    }

    #[test]
    fn mixed_gestures_keep_each_native_step_in_order() {
        let open = || {
            let mut app = App::open_pdf("numbered.pdf", |p| numbered_packet(p, &[(600, 800); 8]));
            app.shortcut(Action::ActualSize);
            app.wheel_to(1100.0);
            assert_eq!(app.offset().y, 1100.0);
            assert_eq!(app.pdf().viewer().unwrap().current, 1);
            app
        };
        let wheel = gesture_sample(255., 281., -44., None);
        let pinch = gesture_sample(255., 281., 0., Some(0.05));
        let other = gesture_sample(555., 366., 0., Some(0.04));
        for (label, packets, expected_y, expected_zoom) in [
            (
                "wheel then pinch",
                vec![wheel.clone(), pinch.clone()],
                1212.,
                1.05,
            ),
            ("two pinches", vec![pinch.clone(), other], 1224., 1.092),
            ("pinch then wheel", vec![pinch, wheel], 1210., 1.05),
        ] {
            let mut batched = open();
            let mut separate = open();
            flush_motion(&mut batched, packets.clone());
            for packet in packets {
                flush_motion(&mut separate, vec![packet]);
            }
            let batched_offset = batched.offset();
            let separate_offset = separate.offset();
            eprintln!("{label}: batched {batched_offset:?}, separate {separate_offset:?}");
            assert_eq!(batched_offset, separate_offset, "{label}");
            assert_eq!(separate_offset.y, expected_y, "{label}");
            for app in [&batched, &separate] {
                let viewer = app.pdf().viewer().unwrap();
                assert!((viewer.view.x - separate_offset.x).abs() < 1.0);
                assert!((viewer.view.y - separate_offset.y).abs() < 1.0);
                assert_eq!(viewer.current, 1);
                assert_eq!(viewer.layout.visible_pages(&viewer.view), vec![1]);
                assert!((viewer.layout.zoom - expected_zoom).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn pending_scroll_reaches_the_window_before_delete_copy_or_a_typed_page() {
        for command in ["copy", "delete", "number"] {
            let mut app = App::open_pdf("numbered.pdf", |p| numbered_packet(p, &[(600, 800); 5]));
            app.shortcut(Action::ActualSize);
            let delta = app
                .pdf()
                .viewer()
                .unwrap()
                .layout
                .page_area(2)
                .unwrap()
                .y
                .round();
            let mut queue = ScrollQueue::default();
            queue.push(wheel(300.0, -f64::from(delta), TouchPhase::Moved));
            assert_eq!(app.pdf().viewer().unwrap().current, 0);
            // Exercise the production drain, cursor grouping and conversion, then
            // dispatch the viewport report through the real document widget tree.
            for group in ordered_groups(queue.drain()) {
                let mut inputs = Vec::new();
                for input in group {
                    if let Some(event) = iced_winit::conversion::window_event(
                        input.event,
                        1.0,
                        winit::keyboard::ModifiersState::empty(),
                    ) {
                        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
                            app.pointer = mouse::Cursor::Available(position);
                        }
                        inputs.push(event);
                    }
                }
                app.settle(inputs);
            }
            let (bounds, _, offset) = app.scroller();
            let viewer = app.pdf().viewer().unwrap();
            let area = viewer.view;
            let visible = viewer.layout.visible_pages(&area);
            assert!((area.y - offset.y).abs() < 1.0, "{command}: stale viewport");
            assert_eq!(viewer.current, 2, "{command} must start on page three");
            assert!(visible.contains(&viewer.current));
            eprintln!(
                "{command}: widget offset {offset:?}, size {:?}; reported viewport {area:?}, visible zero-based pages {visible:?}, command starts on page {}",
                bounds.size(),
                viewer.current + 1
            );
            let (reopened, expected) = match command {
                "copy" => (app.copied(), vec![3]),
                "delete" => {
                    app.page_action(pdf_window::PageAction::Delete);
                    (app.saved_and_reopened(), vec![1, 2, 4, 5])
                }
                _ => {
                    app.enter_page_number(5);
                    (app.copied(), vec![5])
                }
            };
            assert_eq!(printed_numbers(&reopened), expected);
            if let Some(binary) = std::env::var_os("PREV_TEST_PDFTOTEXT") {
                // Reopen the actual written fixture through a second PDF engine.
                let output = std::process::Command::new(binary)
                    .arg(reopened.pdf().path())
                    .arg("-")
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{command}: Poppler failed");
                let pages: Vec<usize> = std::str::from_utf8(&output.stdout)
                    .unwrap()
                    .split_whitespace()
                    .map(|word| word.parse().unwrap())
                    .collect();
                eprintln!("{command}: Poppler read page labels {pages:?}");
                assert_eq!(pages, expected);
            }
            assert!(queue.drain().is_empty());
        }
    }
}

/// Toggling the PDF sidebar in Fit Width changes the canvas width on the next
/// layout pass; the reading place persisted to `places.toml` must record the
/// post-resize zoom shown on screen rather than the stale pre-resize zoom.
#[test]
fn sidebar_toggle_saves_post_resize_fit_width_zoom() {
    let mut app = App::open("links.pdf", |path| {
        std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
    });
    app.prev.places = prev_store::places::Places::new(Some(app._dir.path().join("places.toml")));
    let path = app.pdf().path().to_path_buf();
    let doc = app.doc();
    app.settle(vec![]);

    let toggle = |app: &mut App, sidebar: Option<pdf_window::Sidebar>| {
        app.deliver(vec![Message::Pdf(
            doc,
            pdf_window::Message::ShowSidebar(sidebar),
        )]);
        app.settle(vec![]);
        app.settle(vec![]);
        let shown = app.pdf().viewer().unwrap().layout.zoom;
        app.prev.flush_place(doc, &path);
        let saved = app.prev.places.get(&path).expect("saved place");
        (shown, saved.zoom, saved.sidebar)
    };

    let (open_shown, open_saved, open_sidebar) =
        toggle(&mut app, Some(pdf_window::Sidebar::Thumbnails));
    assert_eq!(open_sidebar, Some(prev_store::places::SavedSidebar::Thumbnails));
    assert!(
        (open_shown - open_saved).abs() < 0.001,
        "opening sidebar saved stale zoom {open_saved:.4} instead of on-screen {open_shown:.4}"
    );

    let (switch_shown, switch_saved, switch_sidebar) =
        toggle(&mut app, Some(pdf_window::Sidebar::Bookmarks));
    assert_eq!(switch_sidebar, Some(prev_store::places::SavedSidebar::Bookmarks));
    assert!(
        (switch_shown - switch_saved).abs() < 0.001,
        "switching sidebar tab saved stale zoom {switch_saved:.4} instead of on-screen {switch_shown:.4}"
    );

    let (close_shown, close_saved, close_sidebar) = toggle(&mut app, None);
    assert_eq!(close_sidebar, None);
    assert!(
        (close_shown - close_saved).abs() < 0.001,
        "closing sidebar saved stale zoom {close_saved:.4} instead of on-screen {close_shown:.4}"
    );
    assert!(
        (close_shown - open_shown).abs() > 0.05,
        "test precondition: Fit Width zoom must actually change when toggling the sidebar ({open_shown:.4} vs {close_shown:.4})"
    );
}

/// Switching tabs while a window is unfocused (and later refocusing or staying
/// unfocused) must keep every stashed tab's widget focus state in sync with
/// the window so Force Click neither stays dead after refocusing nor leaks
/// through while unfocused.
#[cfg(target_os = "macos")]
#[test]
fn background_tab_switch_syncs_window_focus_for_force_click() {
    use iced::futures::executor::block_on;

    fn find_link(app: &mut App) -> iced::Point {
        for y in (100..760).step_by(3) {
            for x in (40..1100).step_by(6) {
                let p = iced::Point::new(x as f32, y as f32);
                let (vx, vy) = app.in_view(p);
                if app.pdf().viewer().unwrap().link_at(vx, vy).is_some() {
                    return p;
                }
            }
        }
        panic!("no link on screen");
    }

    fn try_force_peek(app: &mut App) -> bool {
        let force = mouse::Button::Other(winit::platform::force_click::BUTTON);
        app.tell_pdf(PdfMessage::GoTo {
            page: 0,
            point: None,
        });
        let at = find_link(app);
        app.pointer = mouse::Cursor::Available(at);
        app.mouse(mouse::Event::CursorMoved { position: at });
        let got = app.mouse(mouse::Event::ButtonPressed(force));
        app.mouse(mouse::Event::ButtonReleased(force));
        app.tell_pdf(PdfMessage::Unpeek);
        kinds(&got).iter().any(|k| k.contains("Peek"))
    }

    let mut app = App::open("links.pdf", |path| {
        std::fs::write(path, pdf_fixtures::navigation_fixture()).unwrap()
    });
    let first = app.doc();
    let links = block_on(app.pdf().viewer().unwrap().handle.links(0))
        .unwrap()
        .unwrap();
    app.tell_pdf(PdfMessage::LinksReady(0, links));
    app.shortcut(Action::ActualSize);
    assert!(try_force_peek(&mut app), "baseline Force Click must peek");

    // 1. Window loses focus -> second tab opens and activates in background ->
    //    window regains focus -> switching back to first tab must work immediately.
    app.settle(vec![Event::Window(iced::window::Event::Unfocused)]);
    let other = app._dir.path().join("other.pdf");
    std::fs::write(&other, pdf_fixtures::navigation_fixture()).unwrap();
    let (second, task) = app
        .prev
        .open_file_in(other, Ok(Some(FileKind::Pdf)), Some(app.id));
    app.absorb(task);
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(second),
    )]);
    app.settle(vec![]);
    assert_eq!(app.doc(), second);
    app.settle(vec![Event::Window(iced::window::Event::Focused)]);
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(first),
    )]);
    app.settle(vec![]);
    assert_eq!(app.doc(), first);
    assert!(
        try_force_peek(&mut app),
        "Force Click on first tab must work after refocusing while on another tab"
    );

    // 2. Reverse direction: switch to second tab while focused -> window loses
    //    focus -> switch back to first tab while still unfocused -> Force Click
    //    must stay blocked until Focused returns.
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(second),
    )]);
    app.settle(vec![]);
    app.settle(vec![Event::Window(iced::window::Event::Unfocused)]);
    app.deliver(vec![Message::Strip(
        app.id,
        tabs::StripMessage::Select(first),
    )]);
    app.settle(vec![]);
    assert!(
        !try_force_peek(&mut app),
        "Force Click on stashed tab must stay blocked while window is unfocused"
    );
    app.settle(vec![Event::Window(iced::window::Event::Focused)]);
    assert!(
        try_force_peek(&mut app),
        "Force Click must resume once window regains focus"
    );
}

/// Taken by every test that writes the shared bookmark file, so their saves
/// (load, change, save) never interleave and drop each other's bookmarks.
static BOOKMARK_FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn bookmark_file_lock() -> std::sync::MutexGuard<'static, ()> {
    BOOKMARK_FILE.lock().unwrap_or_else(|poison| poison.into_inner())
}

mod reading_bar_tests;

mod wishlist_tests;
