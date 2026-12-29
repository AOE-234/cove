#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Everyday photo, drawing and Markdown editing, through the windows' own
//! messages: how long each key, scroll step and edit holds the window up,
//! and how long the work behind it takes. Makes its own files in the folder.

use std::path::Path;
use std::time::Instant;

use iced::advanced::renderer::Headless;
use iced::futures::{FutureExt, StreamExt, executor::block_on, stream::SelectAll};
use iced::widget::text_editor::{Action as Typed, Edit as Typing, Motion};
use iced::{Event, Point, Size, Task, Theme, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::image::window::{Edit, ImageWindow, Message as Photo, Source};
use prev::markdown::{MarkdownWindow, Message as Note, edit::EditPane};
use prev_image::edit::EditStack;

use crate::scroll::{WINDOW, ms};
use crate::stats::{felt, format_ms};

const PHOTO: (u32, u32) = (4032, 3024);

pub fn run(dir: &Path, part: &str) {
    std::fs::create_dir_all(dir).expect("fixtures folder");
    match part {
        "sharpen" => sharpen(),
        "drawing" => drawing(),
        "photo" => photo(dir),
        "note" => note(dir),
        _ => panic!("sharpen, drawing, photo or note"),
    }
}

/// Fine detail everywhere, like a photographed page, so nothing is skipped.
fn textured() -> image::RgbaImage {
    image::RgbaImage::from_fn(PHOTO.0, PHOTO.1, |x, y| {
        let n = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503).rotate_left(x % 13);
        image::Rgba([(n >> 3) as u8, (x / 16 + y / 9) as u8, (n >> 11) as u8, 255])
    })
}

fn sharpen() {
    let picture = textured();
    let mut stack = EditStack::default();
    stack.sharpen(Some(Default::default()));
    let mut times = Vec::new();
    for _ in 0..12 {
        let started = Instant::now();
        let done = stack.apply_pixels(PHOTO.0, PHOTO.1, &picture, std::time::Duration::ZERO);
        times.push(ms(started.elapsed()));
        std::hint::black_box(done);
    }
    println!("sharpen 12 MP: {}", format_ms(&times[2..]));
}

/// A zoomed drawing's window and margin, about 2.25 windows at 2×.
fn drawing() {
    use std::fmt::Write;
    let mut svg =
        String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="1200">"##);
    for i in 0..4000 {
        let (x, y) = (i * 37 % 1600, i * 91 % 1200);
        let _ = write!(
            svg,
            r##"<path d="M{x} {y}q40 -60 80 0t80 0v30q-40 40 -80 0t-80 0z" fill="#{:06x}" fill-opacity=".6" stroke="#223" stroke-width=".7"/>"##,
            i * 4099 % 0xff_ffff
        );
    }
    svg.push_str("</svg>");
    let svg = prev_image::svg::Svg::parse(svg.as_bytes()).expect("drawing");
    let (width, height) = (5184, 3351);
    let mut times = Vec::new();
    for _ in 0..8 {
        let started = Instant::now();
        let tile = svg
            .render_viewport(4., 200, 300, width, height)
            .expect("detail");
        times.push(ms(started.elapsed()));
        std::hint::black_box(tile);
    }
    println!(
        "zoomed drawing {width}×{height}: {}",
        format_ms(&times[1..])
    );
}

fn settle<M: Send + 'static>(
    first: Task<M>,
    mut update: impl FnMut(M) -> Task<M>,
    mut seen: impl FnMut(&M),
) {
    let mut streams = SelectAll::new();
    streams.extend(iced_runtime::task::into_stream(first));
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            seen(&message);
            streams.extend(iced_runtime::task::into_stream(update(message)));
        }
    }
}

/// Ten quick turns and flips of a 12 MP photo, then close.
fn photo(dir: &Path) {
    let path = dir.join("media-12mp.png");
    if !path.exists() {
        textured().save(&path).expect("write photo");
    }
    let original = std::fs::read(&path).expect("read photo");
    let source = Source::Raster(prev_image::ImageFormat::Png);
    let (mut held, mut saved, mut handed, mut drawn) = (vec![], vec![], vec![], 0);
    for _ in 0..3 {
        std::fs::write(&path, &original).expect("put the photo back");
        let (mut window, task) = ImageWindow::open(vec![(path.clone(), source)]);
        settle(task, |message| window.update(message), |_| ());
        for _ in 0..5 {
            let started = Instant::now();
            std::hint::black_box(window.shown_image().expect("opened"));
            handed.push(ms(started.elapsed()));
        }
        let started = Instant::now();
        let mut tasks = Vec::new();
        for edit in [
            Edit::RotateRight,
            Edit::RotateRight,
            Edit::RotateRight,
            Edit::FlipHorizontal,
            Edit::FlipVertical,
        ]
        .repeat(2)
        {
            let edit_started = Instant::now();
            tasks.push(window.update(Photo::Edit(edit)));
            held.push(ms(edit_started.elapsed()));
        }
        tasks.push(window.flush());
        let mut last = 0.;
        settle(
            Task::batch(tasks),
            |message| window.update(message),
            |message| match message {
                Photo::FullRendered(..) => drawn += 1,
                Photo::Saved(_, _, result) => {
                    result.as_ref().expect("saved");
                    last = ms(started.elapsed());
                }
                _ => {}
            },
        );
        saved.push(last);
    }
    println!(
        "ten quick edits, window held up by each: {}",
        format_ms(&held)
    );
    println!(
        "ten quick edits, until all are saved:    {}",
        format_ms(&saved)
    );
    println!("full-size drawings per ten edits: {}", drawn / 3);
    println!("handing the picture over: {}", format_ms(&handed));
}

/// One window and the page it shows, updated as the app does it.
struct Reader {
    window: MarkdownWindow,
    size: Size,
    preview_updates: usize,
    pending: SelectAll<iced::futures::stream::BoxStream<'static, iced_runtime::Action<Note>>>,
    cache: Cache,
    renderer: iced::Renderer,
}

impl Reader {
    /// The note as opened from disk, laid out once.
    fn open(path: &Path) -> Self {
        let (window, task) = MarkdownWindow::open(path.to_owned());
        let renderer = block_on(iced::Renderer::new(
            prev::ui::font::TEXT,
            iced::Pixels(16.),
            Some("tiny-skia"),
        ));
        let mut reader = Self {
            window,
            size: Size::new(WINDOW.0, WINDOW.1),
            preview_updates: 0,
            pending: SelectAll::new(),
            cache: Cache::default(),
            renderer: renderer.expect("tiny-skia renderer"),
        };
        let mut opening = iced_runtime::task::into_stream(task).expect("a note to read");
        while let Some(action) = block_on(opening.next()) {
            if let iced_runtime::Action::Output(message @ Note::FileLoaded(..)) = action {
                reader.handle(vec![message]);
                break;
            }
        }
        reader
    }

    fn ui<T>(
        &mut self,
        act: impl FnOnce(&mut UserInterface<'_, Note, Theme, iced::Renderer>, &mut iced::Renderer) -> T,
    ) -> T {
        let mut ui = UserInterface::build(
            self.window
                .view_with(&Theme::Light, None, None, self.size.width),
            self.size,
            std::mem::take(&mut self.cache),
            &mut self.renderer,
        );
        let done = act(&mut ui, &mut self.renderer);
        self.cache = ui.into_cache();
        done
    }

    /// Handles messages until none is left, laying the page out after each
    /// round and measuring it when asked.
    fn handle(&mut self, messages: Vec<Note>) {
        self.drive(messages, true);
    }

    fn drive(&mut self, mut messages: Vec<Note>, settle: bool) {
        loop {
            let layout = !messages.is_empty();
            for message in messages.drain(..) {
                self.preview_updates += usize::from(matches!(message, Note::PreviewDue));
                self.pending
                    .extend(iced_runtime::task::into_stream(self.window.update(message)));
            }
            if layout {
                self.ui(|_, _| ());
            }
            while let Some(action) = if settle {
                block_on(self.pending.next())
            } else {
                self.pending.next().now_or_never().flatten()
            } {
                match action {
                    iced_runtime::Action::Widget(mut operation) => {
                        self.ui(|ui, renderer| ui.operate(renderer, operation.as_mut()));
                        let _ = operation.finish();
                    }
                    iced_runtime::Action::Output(message) => messages.push(message),
                    _ => {}
                }
            }
            if messages.is_empty() {
                break;
            }
        }
    }
}

/// `parts` headings, each with a paragraph, a list and a longer line.
fn note_text(parts: usize) -> String {
    let part = "Glucose is broken down in **ten steps**, and [each one](#part) costs or \
                yields energy the cell can use later on.\n\n- first\n- second *step*\n\n";
    (0..parts)
        .map(|n| {
            format!(
                "## Part {n}\n\n{part}{}\n\n",
                "A plain line to read. ".repeat(6)
            )
        })
        .collect()
}

/// The first letter after a pause in Split, from the key to the page that
/// shows it, laid out; and how long the key itself holds the window up.
pub fn first_letter(dir: &Path) {
    std::fs::create_dir_all(dir).expect("fixtures folder");
    for (name, parts) in [("2 KB", 6), ("30 KB", 100), ("300 KB", 1000)] {
        let path = dir.join("felt-note.md");
        std::fs::write(&path, note_text(parts)).expect("write note");
        let mut reader = Reader::open(&path);
        reader.size = Size::new(1728., 1070.);
        reader.handle(vec![Note::ToggleEdit, Note::SetEditPane(EditPane::Split)]);
        reader.handle(vec![Note::EditAction(Typed::Move(Motion::DocumentStart))]);
        let (mut keys, mut pages) = (vec![], vec![]);
        for round in 0..=20 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let started = Instant::now();
            let letter = Note::EditAction(Typed::Edit(Typing::Insert('a')));
            reader.drive(vec![letter], false);
            let key = ms(started.elapsed());
            reader.handle(Vec::new());
            // The first letter of a note only warms up.
            if round > 0 {
                keys.push(key);
                pages.push(ms(started.elapsed()));
            }
        }
        println!("first letter, {name} note, on the page: {}", felt(&pages));
        println!("first letter, {name} note, key itself:  {}", felt(&keys));
    }
}

/// Return near the top of a note in Split, which puts one more paragraph
/// above all others: how long the window stands still for it.
pub fn return_key(dir: &Path) {
    std::fs::create_dir_all(dir).expect("fixtures folder");
    for (name, parts) in [("2 KB", 6), ("30 KB", 100), ("300 KB", 1000)] {
        let path = dir.join("felt-note.md");
        std::fs::write(&path, note_text(parts)).expect("write note");
        let mut reader = Reader::open(&path);
        reader.size = Size::new(1728., 1070.);
        reader.handle(vec![Note::ToggleEdit, Note::SetEditPane(EditPane::Split)]);
        reader.handle(vec![Note::EditAction(Typed::Move(Motion::DocumentStart))]);
        for (what, edit) in [("letter", Typing::Insert('a')), ("Return", Typing::Enter)] {
            let mut held = Vec::new();
            for round in 0..=12 {
                if matches!(edit, Typing::Enter) {
                    let letter = Note::EditAction(Typed::Edit(Typing::Insert('a')));
                    reader.handle(vec![letter]);
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
                // The key itself, and what comes after a pause in the typing.
                let mut messages = vec![Note::EditAction(Typed::Edit(edit.clone()))];
                let (pressed, mut longest) = (Instant::now(), 0_f64);
                while !messages.is_empty() || pressed.elapsed().as_millis() < 150 {
                    let started = Instant::now();
                    reader.drive(std::mem::take(&mut messages), false);
                    longest = longest.max(ms(started.elapsed()));
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                reader.handle(Vec::new());
                if round > 0 {
                    held.push(longest);
                }
            }
            println!(
                "{what} at the top, {name} note, window held: {}",
                felt(&held)
            );
        }
    }
}

/// Next in Find in Split: how long the window is held, near the end.
pub fn find_beside(dir: &Path) {
    std::fs::create_dir_all(dir).expect("fixtures folder");
    for (name, parts) in [("30 KB", 100), ("300 KB", 1000)] {
        let path = dir.join("felt-find.md");
        let text = note_text(parts) + "\n\nzebra one\n\nzebra two\n";
        std::fs::write(&path, text).expect("write note");
        let mut reader = Reader::open(&path);
        reader.size = Size::new(1728., 1070.);
        reader.handle(vec![Note::ToggleEdit, Note::SetEditPane(EditPane::Split)]);
        reader.handle(vec![Note::SearchChanged("zebra".into())]);
        let mut held = Vec::new();
        for _ in 0..20 {
            let started = Instant::now();
            reader.handle(vec![Note::NextMatch]);
            held.push(ms(started.elapsed()));
        }
        println!(
            "Next in Split, {name} note, window held: {}",
            felt(&held[2..])
        );
    }
}

/// Scrolling and typing in a 300 KB note with its contents list open.
fn note(dir: &Path) {
    let path = dir.join("media-note.md");
    let text = note_text(1000);
    std::fs::write(&path, &text).expect("write note");
    let mut reader = Reader::open(&path);
    reader.handle(vec![Note::Outline]);

    let mut steps = Vec::new();
    for _ in 0..40 {
        let started = Instant::now();
        let messages = reader.ui(|ui, renderer| {
            let mut messages = Vec::new();
            let _ = ui.update(
                &[Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0., y: -40. },
                })],
                mouse::Cursor::Available(Point::new(WINDOW.0 / 2., WINDOW.1 / 2.)),
                renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            messages
        });
        assert!(!messages.is_empty(), "the note scrolls");
        reader.handle(messages);
        steps.push(ms(started.elapsed()));
    }
    println!(
        "note scroll step ({} KB): {}",
        text.len() / 1024,
        format_ms(&steps[5..])
    );

    reader.handle(vec![Note::ToggleEdit, Note::SetEditPane(EditPane::Source)]);
    reader.handle(vec![Note::EditAction(Typed::Move(Motion::DocumentStart))]);
    let mut keys = Vec::new();
    for _ in 0..60 {
        let started = Instant::now();
        reader.handle(vec![Note::EditAction(Typed::Edit(Typing::Insert('a')))]);
        keys.push(ms(started.elapsed()));
    }
    println!("note key press: {}", format_ms(&keys[10..]));

    for (width, preview) in [(1728., "visible"), (680., "hidden")] {
        reader.size = Size::new(width, 1070.);
        reader.handle(vec![Note::SetEditPane(EditPane::Split)]);
        reader.handle(vec![Note::EditAction(Typed::Move(Motion::DocumentStart))]);
        keys.clear();
        reader.preview_updates = 0;
        let burst = Instant::now();
        for _ in 0..60 {
            let started = Instant::now();
            reader.drive(
                vec![Note::EditAction(Typed::Edit(Typing::Insert('a')))],
                false,
            );
            keys.push(ms(started.elapsed()));
        }
        let typing = ms(burst.elapsed());
        let settle = Instant::now();
        reader.handle(Vec::new());
        let tail = ms(settle.elapsed());
        println!(
            "note Split {width} × 1070 (preview {preview}) key press: {} (60 keys {typing:.2} ms, settle {tail:.2} ms, {} preview updates)",
            format_ms(&keys),
            reader.preview_updates
        );
    }
}
