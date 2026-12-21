// Full screen through the real app view: a window, title bar strip and
// all, laid out headless with widget state kept from frame to frame.

use super::*;
pub use crate::fixture as pdf_fixtures;
use iced::advanced::clipboard;
use iced::advanced::renderer::Headless;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::keyboard::{self, Key, Modifiers};
use iced::{Event, Rectangle, Size, Vector, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::pdf::layout::ViewMode;
use prev::pdf::viewer::PdfMessage;
use prev::ui;
use prev_pdf::geometry::{Point, Rect, Size as PageSize};

pub const TITLE_BAR: f32 = 28.0;
pub const WINDOW: Size = Size::new(900.0, 700.0);
pub const FULL_SCREEN: Size = Size::new(1512.0, 982.0);
pub const TALL_FIRST: [(u32, u32); 3] = [(600, 1802), (600, 200), (600, 800)];
pub const TALL_THIRD: [(u32, u32); 7] = [
    (600, 1200),
    (600, 1200),
    (600, 1600),
    (600, 200),
    (600, 650),
    (600, 600),
    (600, 600),
];
pub const MIXED_HEIGHTS: [(u32, u32); 4] = [(600, 601), (600, 85), (600, 1802), (600, 800)];

#[derive(Default)]
pub struct Scrollers(pub Vec<(Rectangle, Rectangle, Vector)>);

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

pub use AppHarness as App;

pub struct AppHarness {
    pub _dir: tempfile::TempDir,
    pub prev: Prev,
    pub id: window::Id,
    pub renderer: iced::Renderer,
    pub cache: Option<Cache>,
    pub size: Size,
    pub pending: Vec<Box<dyn Operation>>,
    pub pointer: mouse::Cursor,
    pub held: Option<Held>,
    pub ready: Vec<Message>,
}

pub struct Held {
    pub pool: iced::futures::executor::LocalPool,
    pub sender:
        std::rc::Rc<iced::futures::channel::mpsc::UnboundedSender<iced_runtime::Action<Message>>>,
    pub receiver: iced::futures::channel::mpsc::UnboundedReceiver<iced_runtime::Action<Message>>,
}

impl Default for Held {
    fn default() -> Self {
        Self::new()
    }
}

impl Held {
    pub fn new() -> Self {
        let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
        Self {
            pool: iced::futures::executor::LocalPool::new(),
            sender: std::rc::Rc::new(sender),
            receiver,
        }
    }
}

impl AppHarness {
    pub fn from_window(dir: tempfile::TempDir, prev: Prev, id: window::Id, size: Size) -> Self {
        let renderer = iced::futures::executor::block_on(iced::Renderer::new(
            ui::font::TEXT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        Self {
            _dir: dir,
            prev,
            id,
            renderer,
            cache: None,
            size,
            pending: Vec::new(),
            pointer: mouse::Cursor::Unavailable,
            held: None,
            ready: Vec::new(),
        }
    }

    pub fn open(name: &str, write: impl FnOnce(&Path)) -> Self {
        Self::open_with(name, write, Self::load)
    }

    pub fn open_pdf(name: &str, write: impl FnOnce(&Path)) -> Self {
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

    pub fn open_with(
        name: &str,
        write: impl FnOnce(&Path),
        load: fn(&mut App, Task<Message>),
    ) -> Self {
        let dir = test_folder();
        let path = dir.path().join(name);
        write(&path);
        Self::open_in_dir(dir, path, load)
    }

    pub fn open_existing(path: PathBuf, load: fn(&mut App, Task<Message>)) -> Self {
        Self::open_in_dir(test_folder(), path, load)
    }

    fn open_in_dir(
        dir: tempfile::TempDir,
        path: PathBuf,
        load: fn(&mut App, Task<Message>),
    ) -> Self {
        load_test_fonts();
        super::save::isolate_stores();
        let settings = Settings {
            live_text_ocr: false,
            animations: false,
            ..Settings::default()
        };
        let mut prev = Prev::with_settings(settings, None, None);
        let opening = match filetype::detect_path(&path).unwrap() {
            Some(FileKind::Image(fmt)) => prev.open_images(vec![(path, Source::Raster(fmt))]),
            Some(FileKind::Svg) => prev.open_images(vec![(path, Source::Svg)]),
            _ => prev.open_document(path),
        };
        let id = *prev.windows.keys().next().expect("a window");
        prev.windows.get_mut(&id).unwrap().title_bar = TITLE_BAR;
        let mut app = Self::from_window(dir, prev, id, WINDOW);
        load(&mut app, opening);
        app.settle(vec![]);
        app
    }

    pub fn send(&mut self, message: Message) {
        self.deliver(vec![message]);
        self.settle(vec![]);
    }

    pub fn send_pdf(&mut self, message: pdf_window::Message) {
        self.send(Message::Pdf(self.doc(), message));
    }

    pub fn send_pdf_batch(&mut self, messages: Vec<pdf_window::Message>) {
        let doc = self.doc();
        self.deliver(messages.into_iter().map(|m| Message::Pdf(doc, m)).collect());
        self.settle(vec![]);
    }

    pub fn send_image(&mut self, message: image_window::Message) {
        self.send(Message::Image(self.doc(), message));
    }

    pub fn send_markdown(&mut self, message: prev::markdown::Message) {
        self.send(Message::Markdown(self.doc(), message));
    }

    pub fn tell_pdf(&mut self, message: PdfMessage) {
        self.send_pdf(pdf_window::Message::Viewer(message));
    }

    pub fn mode(&mut self, mode: ViewMode) {
        self.send_pdf(pdf_window::Message::ModeSelected(pdf_window::ModeChoice(
            mode,
        )));
    }

    pub fn drain(&mut self) {
        let ready = std::mem::take(&mut self.ready);
        self.deliver(ready);
    }

    pub fn load(&mut self, opening: Task<Message>) {
        self.wait_for_load(opening, "the file never loaded", &|_| true);
    }

    fn wait_for_load(&mut self, opening: Task<Message>, never: &str, done: &dyn Fn(&App) -> bool) {
        use iced::futures::{FutureExt, StreamExt};
        use std::time::{Duration, Instant};

        let mut streams: Vec<_> = iced_runtime::task::into_stream(opening)
            .into_iter()
            .collect();
        let started = Instant::now();
        let quiet_limit = Duration::from_millis(if std::env::var_os("CI").is_some() {
            600
        } else {
            200
        });
        let mut last = None::<Instant>;
        while !(done(self)
            && (streams.is_empty() || last.is_some_and(|l| l.elapsed() >= quiet_limit)))
        {
            assert!(started.elapsed() < Duration::from_secs(30), "{never}");
            let mut outputs = Vec::new();
            streams.retain_mut(|stream| {
                loop {
                    match stream.next().now_or_never() {
                        Some(Some(iced_runtime::Action::Widget(op))) => self.pending.push(op),
                        Some(Some(iced_runtime::Action::Output(msg))) => outputs.push(msg),
                        Some(Some(_)) => {}
                        Some(None) => return false,
                        None => return true,
                    }
                }
            });
            if outputs.is_empty() {
                if done(self) && streams.is_empty() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            last = Some(Instant::now());
            for message in outputs {
                let task = prev::with_autosave_delay(Duration::from_millis(15), || {
                    self.prev.update(message)
                });
                streams.extend(iced_runtime::task::into_stream(task));
            }
        }
    }

    pub fn absorb(&mut self, task: Task<Message>) {
        use iced::futures::{FutureExt, StreamExt};
        let Some(mut stream) = iced_runtime::task::into_stream(task) else {
            return;
        };
        while let Some(Some(action)) = stream.next().now_or_never() {
            match action {
                iced_runtime::Action::Widget(op) => self.pending.push(op),
                iced_runtime::Action::Image(iced_runtime::image::Action::Allocate(
                    handle,
                    sender,
                )) if self.held.is_some() => {
                    use iced::advanced::Renderer as _;
                    self.renderer.allocate_image(&handle, move |alloc| {
                        let _ = sender.send(alloc);
                    });
                }
                iced_runtime::Action::Output(msg) if self.held.is_some() => self.ready.push(msg),
                _ => {}
            }
        }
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

    pub fn pass(&mut self, events: &[Event]) -> Vec<Message> {
        self.pass_with_clipboard(events, &mut clipboard::Null)
    }

    pub fn pass_with_clipboard(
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
        iced_winit::input::note_button_events(events);
        let _ = ui.update(events, *pointer, renderer, clipboard, &mut messages);
        *cache = Some(ui.into_cache());
        messages
    }

    pub fn deliver(&mut self, messages: Vec<Message>) {
        for message in messages {
            let task = self.prev.update(message);
            self.absorb(task);
        }
    }

    pub fn settle(&mut self, mut events: Vec<Event>) {
        for _ in 0..10 {
            events.push(Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            )));
            let messages = self.pass(&events);
            if messages.is_empty() && self.pending.is_empty() {
                return;
            }
            self.deliver(messages);
            events.clear();
        }
        panic!("the window kept changing");
    }

    pub fn frame(&mut self, height: f32, size: Size, fullscreen: bool) {
        let window = self.prev.windows.get_mut(&self.id).unwrap();
        window.title_bar = height;
        window.size = size;
        window.show_fullscreen(fullscreen);
        self.size = size;
        self.settle(vec![Event::Window(iced::window::Event::Resized(size))]);
    }

    fn original_canvas(size: Size, fullscreen: bool) -> Size {
        let old_chrome = if fullscreen { 56. } else { TITLE_BAR + 56. };
        Size::new(
            size.width,
            size.height - old_chrome + prev::title_bar_macos::PDF_BAR_HEIGHT,
        )
    }

    pub fn original_window_canvas(&mut self) {
        self.frame(TITLE_BAR, Self::original_canvas(WINDOW, false), false);
    }

    pub fn resize_canvas(&mut self, width: f32, height: f32) {
        self.frame(
            TITLE_BAR,
            Self::original_canvas(Size::new(width, height), false),
            false,
        );
    }

    pub fn full_screen(&mut self, on: bool) {
        if on {
            self.frame(0.0, FULL_SCREEN, true);
        } else {
            self.frame(TITLE_BAR, WINDOW, false);
        }
    }

    pub fn scrollers(&mut self) -> Vec<(Rectangle, Rectangle, Vector)> {
        let mut scrollers = Scrollers::default();
        self.operate(&mut scrollers);
        scrollers.0
    }

    pub fn scroller(&mut self) -> (Rectangle, Rectangle, Vector) {
        self.scrollers()
            .into_iter()
            .max_by(|a, b| a.1.area().total_cmp(&b.1.area()))
            .expect("a scroller")
    }

    pub fn offset(&mut self) -> Vector {
        self.scroller().2
    }

    pub fn doc(&self) -> DocId {
        self.prev.doc(self.id)
    }

    pub fn viewer(&self) -> &prev::pdf::viewer::PdfViewer {
        self.pdf().viewer().unwrap()
    }

    pub fn window(&self) -> &Window {
        &self.prev.windows[&self.id]
    }

    pub fn window_mut(&mut self) -> &mut Window {
        self.prev.windows.get_mut(&self.id).unwrap()
    }

    pub fn hold(&mut self, opening: Task<Message>) {
        self.held = Some(Held::new());
        self.absorb(opening);
    }

    pub fn pdf(&self) -> &PdfWindow {
        match &self.prev.windows[&self.id].active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf,
            _ => panic!("a PDF window"),
        }
    }

    pub fn place(&mut self) -> (usize, Point) {
        let offset = self.offset();
        self.viewer()
            .layout
            .hit_nearest(offset.x, offset.y)
            .expect("a page")
    }

    pub fn wheel(&mut self, dy: f32) {
        self.pointer = mouse::Cursor::Available(iced::Point::new(
            self.size.width / 2.0,
            self.size.height / 2.0,
        ));
        self.settle(vec![Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
        })]);
        self.pointer = mouse::Cursor::Unavailable;
    }

    pub fn wheel_points(&mut self, points: f32) {
        let zoom = self.viewer().layout.zoom;
        self.wheel(-points * prev::pdf::layout::points_to_pixels(zoom));
    }

    pub fn wheel_to(&mut self, y: f32) {
        for _ in 0..200 {
            let remaining = y - self.offset().y;
            if remaining.abs() < 0.5 {
                return;
            }
            self.wheel(-remaining.clamp(-80.0, 80.0));
        }
        panic!("could not scroll to {y}");
    }

    pub fn shortcut(&mut self, action: Action) {
        let task = self.prev.shortcut(self.doc(), action);
        self.absorb(task);
        self.settle(vec![]);
    }

    pub fn in_view(&mut self, at: iced::Point) -> (f32, f32) {
        let (bounds, _, offset) = self.scroller();
        (at.x - bounds.x + offset.x, at.y - bounds.y + offset.y)
    }

    pub fn mouse(&mut self, event: mouse::Event) -> Vec<Message> {
        let messages = self.pass(&[Event::Mouse(event)]);
        self.deliver(messages.clone());
        self.settle(vec![]);
        messages
    }

    pub fn mouse_click(&mut self, point: iced::Point) -> Vec<Message> {
        self.pointer = mouse::Cursor::Available(point);
        let mut sent = self.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: point })]);
        sent.extend(self.pass(&[
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]));
        sent
    }

    pub fn recent(&mut self, files: &[PathBuf]) {
        let files = files
            .iter()
            .map(|p| (p.clone(), std::fs::metadata(p).unwrap()))
            .collect();
        let task = self.prev.set_recent_files(files);
        self.absorb(task);
        self.settle(vec![]);
    }

    pub fn page_sizes(&self) -> Vec<(u32, u32)> {
        self.viewer()
            .info
            .page_sizes
            .iter()
            .map(|s| (s.width as u32, s.height as u32))
            .collect()
    }

    pub fn shown(&mut self) -> (Vec<usize>, bool) {
        let (bounds, _, offset) = self.scroller();
        let viewer = self.viewer();
        let view = prev::pdf::layout::Area {
            x: offset.x,
            y: offset.y,
            width: bounds.width,
            height: bounds.height,
        };
        let mut pages = viewer.layout.visible_pages(&view);
        pages.sort_unstable();
        let targets = viewer.target_pages().iter().all(|p| pages.contains(p));
        (pages, targets)
    }

    pub fn page_action(&mut self, action: pdf_window::PageAction) {
        let msg = Message::Pdf(self.doc(), pdf_window::Message::PageAction(action));
        let task = prev::with_autosave_delay(std::time::Duration::from_millis(15), || {
            self.prev.update(msg)
        });
        self.load(task);
        self.settle(vec![]);
    }

    pub fn saved_and_reopened(&mut self) -> Self {
        let saved = self._dir.path().join("saved.pdf");
        let to = saved.clone();
        let save = self.viewer().handle.save(Box::new(move |bytes| {
            std::fs::write(to, bytes).map_err(|e| e.to_string())
        }));
        iced::futures::executor::block_on(save).unwrap().unwrap();
        let src = if saved.exists() {
            saved
        } else {
            self.pdf().path().to_path_buf()
        };
        App::open_pdf("reopened.pdf", |path| {
            std::fs::copy(&src, path).unwrap();
        })
    }

    pub fn copied(&mut self) -> Self {
        use iced::futures::StreamExt;
        let task = self.prev.update(Message::Pdf(
            self.doc(),
            pdf_window::Message::PageAction(pdf_window::PageAction::Copy),
        ));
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

    pub fn exported(&mut self) -> Self {
        use pdf_window::{ExportMessage, Message as Pdf};
        self.send_pdf_batch(vec![
            Pdf::PageAction(pdf_window::PageAction::Export),
            Pdf::Export(ExportMessage::SelectedOnly(true)),
        ]);
        let to = self._dir.path().join("exported.pdf");
        let task = self.prev.update(Message::Pdf(
            self.doc(),
            Pdf::Export(ExportMessage::Target(Ok(Some(to.clone())))),
        ));
        // The export writes on another thread; a quiet moment is not the end.
        self.wait_for_load(task, "the export never finished", &|app| {
            !app.pdf().has_exports_running()
        });
        App::open_pdf("exported again.pdf", |path| {
            std::fs::copy(&to, path).unwrap();
        })
    }

    pub fn transition_preserving_place(&mut self, enter: bool, size: Size, order: &str) {
        let before = self.place();
        let strip = if enter { 0.0 } else { TITLE_BAR };
        match order {
            "strip first" => self.frame(strip, self.size, enter),
            "size first" => self.frame(if enter { TITLE_BAR } else { 0.0 }, size, !enter),
            "together" => {}
            _ => unreachable!(),
        }
        self.frame(strip, size, enter);
        let after = self.place();
        assert_eq!(before.0, after.0, "{order}, entering: {enter}");
        assert!(
            (before.1.y - after.1.y).abs() <= 1.0,
            "{order}: {before:?} -> {after:?}"
        );
    }

    pub fn report_viewport(&mut self) {
        let (bounds, _, at) = self.scroller();
        self.tell_pdf(PdfMessage::ViewChanged(prev::pdf::layout::Area {
            x: at.x,
            y: at.y,
            width: bounds.width,
            height: bounds.height,
        }));
    }

    pub fn assert_active_match(&self, page: usize) {
        assert!(self.viewer().page_matches(page).any(|(_, active)| active));
    }

    pub fn enter_page_number(&mut self, number: usize) {
        use pdf_window::Message as Pdf;
        self.shortcut(Action::GoToPage);
        self.send_pdf_batch(vec![
            Pdf::PageInputChanged(number.to_string()),
            Pdf::PageInputSubmitted,
        ]);
    }
}

pub fn kinds(messages: &[Message]) -> Vec<String> {
    messages
        .iter()
        .map(|m| {
            format!("{m:?}")
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.starts_with(char::is_uppercase))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

pub fn typed(character: &str) -> Event {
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

pub fn does_nothing_after_full_screen(case: &str) {
    for change in [false, true] {
        let mut app = App::open("pages.pdf", five_pages);
        let got = if case == "go to page" {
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
        let acted = got.iter().any(|k| {
            k.split(' ')
                .any(|w| ["Drag", "UserViewChanged", "Release", "PageInputChanged"].contains(&w))
        });
        let what = format!("{case}, full screen {change}: {got:?}");
        assert_eq!(acted, !change, "{what}");
        let expected: &[&str] = match (case, change) {
            ("pan", true) => &["Pdf DocId Viewer Panning"],
            (_, true) => &[],
            ("pan", false) => &[
                "Pdf DocId Viewer UserViewChanged Area",
                "Pdf DocId Viewer Panning",
            ],
            ("selection", false) => &["Pdf DocId Viewer Drag", "Pdf DocId Viewer Release"],
            ("go to page", false) => &["Pdf DocId PageInputChanged"],
            _ => unreachable!(),
        };
        assert_eq!(got, expected, "{what}");
    }
}

pub struct ScrollEach {
    first: f32,
    step: f32,
    seen: usize,
}

impl ScrollEach {
    pub fn new(first: f32, step: f32) -> Self {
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

pub fn offsets(scrollers: &[(Rectangle, Rectangle, Vector)]) -> Vec<Vector> {
    scrollers.iter().map(|s| s.2).collect()
}

pub fn essay_with_code(path: &Path) {
    let code = format!("```\n{}\n```\n\n", "wide_code_line();".repeat(40));
    let text: String = (1..=200)
        .map(|n| {
            format!(
                "Line {n} of a long essay.\n\n{}",
                if n % 50 == 1 { &code } else { "" }
            )
        })
        .collect();
    std::fs::write(path, text).unwrap();
}

pub fn start_with_forty(app: &mut App) {
    let files: Vec<_> = (1..=40)
        .map(|n| {
            let path = app._dir.path().join(format!("student {n}.md"));
            std::fs::write(&path, "work").unwrap();
            path
        })
        .collect();
    app.window_mut().active_tab_mut().content = Content::Start(start::Start::default());
    app.prev.settings.start_view = prev_store::settings::StartView::List;
    app.recent(&files);
}

pub fn pages_of(path: &Path, sizes: &[(f32, f32)]) {
    let pixel = prev_pdf::engine::Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut doc = prev_pdf::PictureDocument::new();
    for &(w, h) in sizes {
        doc.add(&pixel, PageSize::new(w, h), Rect::new(0., 0., 1., 1.))
            .unwrap();
    }
    std::fs::write(path, doc.finish().unwrap()).unwrap();
}

pub fn five_pages(path: &Path) {
    pages_of(path, &[(600., 800.); 5]);
}

pub fn even_pages(path: &Path) {
    pages_of(path, &[(600., 800.); 12]);
}

pub fn twelve_pages(path: &Path) {
    pages_of(
        path,
        &std::array::from_fn::<_, 12, _>(|n| (600. + n as f32, 800.)),
    );
}

pub fn six_sizes(path: &Path) {
    pages_of(
        path,
        &[
            (600., 800.),
            (800., 600.),
            (1000., 400.),
            (400., 1000.),
            (620., 810.),
            (610., 790.),
        ],
    );
}

pub fn wide_and_narrow(path: &Path) {
    pages_of(
        path,
        &[(1800., 800.), (180., 1300.), (1500., 800.), (1000., 1000.)],
    );
}

pub fn counter_in_view(app: &mut App) -> bool {
    let (shown, targets) = app.shown();
    !shown.is_empty() && targets && app.viewer().selected_pages.is_empty()
}

pub fn check_full_screen_round_trip(case: &str) {
    use prev::pdf::viewer::Zoom;
    let picture = |p: &Path| ImageFixture::rgba(p, 3000, 4000, [200, 120, 40, 255]);
    let mut app = match case {
        "markdown" => App::open("essay.md", essay_with_code),
        "image" | "image being marked up" => App::open("scan.png", picture),
        "start window" => App::open("seed.md", |p| std::fs::write(p, "seed").unwrap()),
        _ => App::open("lesson.pdf", even_pages),
    };
    let go = |app: &mut App, page: usize| {
        app.tell_pdf(PdfMessage::GoTo {
            page,
            point: Some(Point::new(0.0, 300.0)),
        });
    };
    match case {
        "slideshow" => {
            go(&mut app, 4);
            app.shortcut(Action::Slideshow);
            assert!(app.pdf().in_slideshow());
        }
        "two pages" | "single page" => {
            app.mode(if case == "two pages" {
                ViewMode::TwoPages
            } else {
                ViewMode::SinglePage
            });
            go(&mut app, 4);
        }
        "a page picked in the sidebar" => {
            choose_thumbnail(&mut app, 4);
            assert_eq!(app.viewer().target_pages(), [4]);
        }
        "the bottom of the document" => {
            go(&mut app, 11);
            app.tell_pdf(PdfMessage::ScrollBy {
                dx: 0.0,
                dy: 5000.0,
            });
        }
        "markdown" | "image" => {
            if case == "image" {
                app.send_image(image_window::Message::ZoomTo(1.0));
            }
            app.wheel(-900.0);
        }
        "image being marked up" => {
            let task = app.prev.update(Message::Image(
                app.doc(),
                image_window::Message::ToggleMarkup,
            ));
            app.wait_for_load(
                task,
                "image being marked up: the markup never opened",
                &|a| {
                    matches!(
                        &a.window().active_tab().content,
                        Content::Document(Document { images: Some(img), .. })
                            if img.agent_markup().is_some_and(|(_, v, _)| v.is_some())
                    )
                },
            );
            app.settle(vec![]);
            app.send_image(image_window::Message::Markup(
                0,
                pdf_window::Message::Viewer(PdfMessage::Zoom(Zoom::To(2.0))),
            ));
            let (bounds, content, _) = app.scroller();
            assert!(
                content.width > bounds.width && content.height > bounds.height,
                "image being marked up: at 200% the markup is not larger ({content:?} in {bounds:?})"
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
        case == "slideshow" || before.iter().any(|o| *o != Vector::ZERO),
        "{case}: not scrolled"
    );
    let expected = match case {
        "image" | "markdown" => (before, 0),
        "slideshow" | "single page" => (vec![Vector::ZERO], 4),
        "a page picked in the sidebar" => (vec![Vector::ZERO; 2], 0),
        _ => (vec![Vector::ZERO], 0),
    };
    for on in [true, false] {
        app.full_screen(on);
        let counter = match &app.window().active_tab().content {
            Content::Document(Document { pdf: Some(pdf), .. }) => pdf.viewer().unwrap().current,
            _ => 0,
        };
        assert_eq!(
            (offsets(&app.scrollers()), counter),
            expected,
            "{case}, full screen {on}"
        );
    }
}

pub fn numbered_packet(path: &Path, sizes: &[(u32, u32)]) {
    if sizes == [(612, 792); 12] {
        static STANDARD: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        std::fs::write(path, STANDARD.get_or_init(|| numbered_packet_bytes(sizes))).unwrap();
        return;
    }
    std::fs::write(path, numbered_packet_bytes(sizes)).unwrap();
}

pub fn numbered_packet_bytes(sizes: &[(u32, u32)]) -> Vec<u8> {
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
    pdf_fixtures::assemble_pdf(&objects)
}

pub fn printed_numbers(app: &App) -> Vec<usize> {
    let viewer = app.viewer();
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

pub fn check_resize_commands(width: u32, sizes: &[(u32, u32)], page: usize) {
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
        let mut app = App::open_pdf("numbered.pdf", |p| numbered_packet(p, sizes));
        app.frame(TITLE_BAR, Size::new(width as f32, 700.0), false);
        let viewer = app.viewer();
        let area = viewer.layout.page_area(page).unwrap();
        let y = match width {
            705 => (area.y + 0.4844 * area.height).round(),
            900 => {
                (area.y + 1200.0 * prev::pdf::layout::points_to_pixels(viewer.layout.zoom)).round()
            }
            520 => area.y.round(),
            _ => unreachable!(),
        };
        app.wheel_to(y);
        let place = app.place();
        if command == "resize only" {
            app.frame(TITLE_BAR, FULL_SCREEN, false);
        } else {
            app.full_screen(true);
        }
        let after = app.place();
        assert_eq!(after.0, place.0);
        assert!((after.1.y - place.1.y).abs() <= 1.0);
        assert_eq!(app.shown(), (vec![page], true), "{width} {command}");
        assert!(app.viewer().selected_pages.is_empty());
        assert_eq!(app.viewer().current, page);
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
                    assert_eq!(app.shown(), (vec![4, 5], true));
                    assert_eq!(app.viewer().current, 4);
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
                assert_eq!(app.viewer().current, expected);
                assert!(app.shown().0.contains(&expected));
                assert_eq!(printed_numbers(&app.copied()), [expected + 1]);
                continue;
            }
            _ => continue,
        };
        assert_eq!(printed_numbers(&written), numbers, "{width} {command}");
        assert_eq!(written.page_sizes(), expected_sizes, "{width} {command}");
    }
}

pub fn sliver_transition(enter: bool, order: &str) -> App {
    let sizes: &[_] = if enter { &TALL_FIRST } else { &TALL_THIRD };
    let mut app = App::open_pdf("numbered.pdf", |p| numbered_packet(p, sizes));
    app.original_window_canvas();
    if enter {
        app.shortcut(Action::ActualSize);
        app.wheel_to(prev::pdf::layout::MARGIN + 1489.0);
    } else {
        app.frame(0., App::original_canvas(FULL_SCREEN, true), true);
        let v = app.viewer();
        app.wheel_to(
            (v.layout.page_area(2).unwrap().y
                + 1195.0 * prev::pdf::layout::points_to_pixels(v.layout.zoom))
            .round(),
        );
    }
    let size = if enter { FULL_SCREEN } else { WINDOW };
    app.transition_preserving_place(enter, App::original_canvas(size, enter), order);
    let (bounds, _, at) = app.scroller();
    let v = app.viewer();
    let page = if enter { 0 } else { 2 };
    let sliver = at.y + bounds.height - v.layout.page_area(page + 1).unwrap().y;
    assert!(
        // Leaving full screen narrows the page, so a little more of the
        // next page shows below the kept place: Medium's gap to the scroll
        // bar's rail leaves about 32 px.
        sliver > 0.0 && sliver < if enter { 1.0 } else { 36.0 },
        "{order}: {sliver}"
    );
    assert!(v.selected_pages.is_empty());
    app
}

pub fn check_sliver_commands(enter: bool, order: &str) {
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

pub fn choose_thumbnail(app: &mut App, index: usize) {
    use pdf_window::Message as Pdf;
    app.shortcut(Action::Thumbnails);
    app.send_pdf_batch(vec![Pdf::ThumbnailPressed(index), Pdf::ThumbnailsReleased]);
}

pub fn press_key(app: &mut App, key: keyboard::key::Named) {
    app.send(Message::Key(app.id, Key::Named(key), Modifiers::empty()));
}

pub fn actual_size_at_two(sizes: &[(u32, u32)]) -> App {
    let mut app = App::open_pdf("packet.pdf", |p| numbered_packet(p, sizes));
    app.original_window_canvas();
    app.shortcut(Action::ActualSize);
    app.enter_page_number(2);
    app
}

pub fn find_text(app: &mut App, query: &str) {
    let task = app.prev.update(Message::Pdf(
        app.doc(),
        pdf_window::Message::Viewer(PdfMessage::SearchChanged(query.into())),
    ));
    app.load(task);
    app.settle(vec![]);
}

pub fn read_tool(app: &mut App, name: &str) -> serde_json::Value {
    let (tx, rx) = std::sync::mpsc::channel();
    let call = prev::control::Call::local(
        "tools/call",
        serde_json::json!({ "name": name, "arguments": {"window": tools::number(app.id)} }),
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
