#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Folder stepping probe using the real `Prev` application state machine on a
//! disposable folder of synthetic files (PDF, scan PDF, HEIC, Markdown).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, stream::BoxStream};
use iced::window;
use iced_runtime::Action as Run;
use prev::Prev;
use prev::app::{Content, Message};
use prev::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev::ui::Outside;
use prev::ui::reading::folder::{Action as FolderAction, Folder};
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::geometry::Rect;
use prev_store::settings::Settings;

use crate::scroll::ms;
use crate::stats;

struct AppDriver {
    prev: Prev,
    streams: Vec<BoxStream<'static, Run<Message>>>,
}

impl AppDriver {
    fn new() -> Self {
        prev_store::paths::set_locations(
            prev_store::paths::Locations::defaults().expect("isolated locations"),
        );
        Self {
            prev: Prev::with_settings(Settings::default(), None, None),
            streams: Vec::new(),
        }
    }

    fn add(&mut self, task: iced::Task<Message>) {
        if let Some(stream) = iced_runtime::task::into_stream(task) {
            self.streams.push(stream);
        }
    }

    fn send(&mut self, msg: Message) {
        let task = self.prev.update(msg);
        self.add(task);
    }

    fn step_once(&mut self) -> bool {
        use iced::futures::FutureExt;
        let mut progressed = false;
        let mut idx = 0;
        while idx < self.streams.len() {
            match self.streams[idx].next().now_or_never() {
                Some(Some(Run::Output(msg))) => {
                    progressed = true;
                    let task = self.prev.update(msg);
                    self.add(task);
                    idx += 1;
                }
                Some(Some(_other)) => {
                    progressed = true;
                    idx += 1;
                }
                Some(None) => {
                    let _ = self.streams.swap_remove(idx);
                }
                None => {
                    idx += 1;
                }
            }
        }
        progressed
    }

    fn run_until(&mut self, limit: Duration, mut done: impl FnMut(&Self) -> bool) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if done(self) {
                return true;
            }
            if !self.step_once() {
                // A sleep here would be counted once for every tile.
                std::thread::yield_now();
            }
        }
        done(self)
    }

    fn window_id(&self) -> window::Id {
        *self.prev.windows.keys().next().expect("a window")
    }

    fn folder(&self, w: window::Id) -> Option<&Folder> {
        let Content::Document(doc) = &self.prev.windows.get(&w)?.active_tab().content else {
            return None;
        };
        doc.folder()
    }

    fn choose_folder(&mut self, w: window::Id, action: FolderAction) {
        let tab = self.prev.windows[&w].active_tab();
        let doc_id = tab.id;
        let pick = Outside::new(action);
        let msg = match &tab.content {
            Content::Document(d) if d.pdf.is_some() => {
                Message::Pdf(doc_id, prev::pdf::window::Message::Side(pick))
            }
            Content::Document(d) if d.images.is_some() => {
                Message::Image(doc_id, prev::image::window::Message::Side(pick))
            }
            Content::Document(d) if d.markdown.is_some() => {
                Message::Markdown(doc_id, prev::markdown::Message::Side(pick))
            }
            _ => panic!("not a document tab"),
        };
        self.send(msg);
    }

    fn doc_ready(&self, w: window::Id, target: &Path) -> bool {
        let Some(win) = self.prev.windows.get(&w) else {
            return false;
        };
        let Content::Document(d) = &win.active_tab().content else {
            return false;
        };
        let folder_at = d
            .folder()
            .and_then(|f| f.files.get(f.current))
            .is_some_and(|p| p == target);
        if !folder_at {
            return false;
        }
        if let Some(pdf) = &d.pdf {
            !pdf.opening() && pdf.viewer().is_some()
        } else if let Some(img) = &d.images {
            !img.opening()
        } else if let Some(md) = &d.markdown {
            !md.opening() && md.has_content()
        } else {
            false
        }
    }
}

type Files = Vec<(&'static str, PathBuf)>;

/// A grading folder of six files, open at the first.
fn six_files(dir: &Path) -> (PathBuf, Files, AppDriver) {
    let folder_dir = dir.join("folder-step-bench");
    let _ = std::fs::remove_dir_all(&folder_dir);
    std::fs::create_dir_all(&folder_dir).expect("create folder-step-bench");

    // 6-file grading folder mixing PDFs, scans, photos, Markdown
    let files: Files = vec![
        ("pdf1", folder_dir.join("01-student.pdf")),
        ("pdf2", folder_dir.join("02-student.pdf")),
        ("scan", folder_dir.join("03-scan.pdf")),
        ("heic", folder_dir.join("04-photo.heic")),
        ("md", folder_dir.join("05-notes.md")),
        ("jpg", folder_dir.join("06-photo.jpg")),
    ];
    std::fs::copy(dir.join("packet-300.pdf"), &files[0].1).expect("copy pdf1");
    std::fs::copy(dir.join("form-3.pdf"), &files[1].1).expect("copy pdf2");
    std::fs::copy(dir.join("scans-20.pdf"), &files[2].1).expect("copy scan");
    std::fs::copy(dir.join("photo-12mp.heic"), &files[3].1).expect("copy heic");
    std::fs::write(&files[4].1, "# Student Notes\n\nComplete lab results.\n").expect("write md");
    std::fs::copy(dir.join("photo-12mp.jpg"), &files[5].1).expect("copy jpg");

    let canonical: Files = files
        .iter()
        .map(|(k, p)| (*k, std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .collect();

    let mut d = AppDriver::new();
    let open_task = d.prev.open_paths(vec![canonical[0].1.clone()]);
    d.add(open_task);
    assert!(
        d.run_until(Duration::from_secs(10), |d| {
            !d.prev.windows.is_empty()
                && d.folder(d.window_id())
                    .is_some_and(|f| f.files.len() == canonical.len())
        }),
        "initial folder open"
    );
    (folder_dir, canonical, d)
}

/// Next pressed twice, 10 ms apart, with nothing to save and right after a
/// mark: from the first press until the third file is open, and how often it
/// is reached at all.
pub fn second_press(dir: &Path, rounds: usize) {
    let (folder_dir, files, mut d) = six_files(dir);
    let w = d.window_id();
    for marked in [false, true] {
        let (mut times, mut reached) = (Vec::new(), 0);
        for round in 0..=rounds {
            if marked {
                let id = d.prev.windows[&w].active_tab().id;
                let mark = Annotation::new(
                    prev_pdf::annotation::new_id(),
                    Kind::Square,
                    Rect::new(60.0, 60.0, 90.0, 90.0),
                );
                let edit = EditMessage::Agent(Box::new(AgentEdit::Add {
                    page: 0,
                    annotation: mark,
                }));
                d.send(Message::Pdf(id, prev::pdf::window::Message::Edit(edit)));
            }
            let started = Instant::now();
            d.choose_folder(w, FolderAction::Step(true));
            d.run_until(Duration::from_millis(10), |_| false);
            d.choose_folder(w, FolderAction::Step(true));
            let there = d.run_until(Duration::from_secs(2), |d| d.doc_ready(w, &files[2].1));
            if there && round > 0 {
                reached += 1;
                times.push(ms(started.elapsed()));
            }
            d.choose_folder(w, FolderAction::Go(files[0].1.clone()));
            assert!(
                d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, &files[0].1)),
                "back to the first file"
            );
        }
        println!(
            "Next twice, {}: third file reached {reached} of {rounds} times: {}",
            if marked {
                "after a mark"
            } else {
                "nothing to save"
            },
            stats::felt(&times)
        );
    }
    let _ = std::fs::remove_dir_all(&folder_dir);
}

/// `sources` copied into a folder of their own, in this order.
fn folder_of(dir: &Path, name: &str, sources: &[&str]) -> (PathBuf, Vec<PathBuf>) {
    let folder = dir.join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a folder");
    let folder = std::fs::canonicalize(folder).expect("its path");
    let copy = |(at, source): (usize, &&str)| {
        let path = folder.join(format!("{at:02}-{source}"));
        std::fs::copy(dir.join(source), &path).expect("copy a sample");
        path
    };
    let files = sources.iter().enumerate().map(copy).collect();
    (folder, files)
}

impl AppDriver {
    /// Opens `first` and waits until its folder of `count` files is known.
    fn at(first: &Path, count: usize) -> (Self, window::Id) {
        let mut d = Self::new();
        let open = d.prev.open_paths(vec![first.to_owned()]);
        d.add(open);
        let listed = |d: &Self| {
            !d.prev.windows.is_empty()
                && (d.folder(d.window_id())).is_some_and(|f| f.files.len() == count)
        };
        assert!(d.run_until(Duration::from_secs(10), listed), "folder open");
        let w = d.window_id();
        (d, w)
    }

    fn document(&self, w: window::Id) -> &prev::app::Document {
        let Content::Document(document) = &self.prev.windows[&w].active_tab().content else {
            panic!("not a document tab")
        };
        document
    }

    /// Whether the file in front is drawn sharp, or decoded whole.
    fn sharp(&self, w: window::Id) -> bool {
        let document = self.document(w);
        match (&document.pdf, &document.images) {
            (Some(pdf), _) => pdf.viewer().is_some_and(|v| v.page_tiles_ready(0)),
            (_, Some(images)) => !images.opening() && !images.is_early_preview(),
            _ => true,
        }
    }

    /// Gives a PDF just opened the window it is drawn in.
    fn show_page(&mut self, w: window::Id) {
        use prev::pdf::viewer::PdfMessage;
        if self.document(w).pdf.is_none() {
            return;
        }
        let doc = self.prev.windows[&w].active_tab().id;
        let area = prev::pdf::layout::Area {
            x: 0.0,
            y: 0.0,
            width: 1728.0,
            height: 1070.0,
        };
        for message in [PdfMessage::DeviceScale(2.0), PdfMessage::ViewChanged(area)] {
            let message = prev::pdf::window::Message::Viewer(message);
            self.send(Message::Pdf(doc, message));
        }
    }
}

/// Next through a folder with a second of reading at each file: from the
/// press until the next file is open, and until it is sharp.
pub fn next_file(dir: &Path, rounds: usize) {
    let sources = [
        "form-3.pdf",
        "form-3.pdf",
        "scans-20.pdf",
        "packet-300.pdf",
        "photo-12mp.jpg",
        "photo-12mp.heic",
        "photo-24mp.jpg",
        "scans-20.pdf",
    ];
    let (folder, files) = folder_of(dir, "felt-next-file", &sources);
    let (mut d, w) = AppDriver::at(&files[0], files.len());
    let mut times = vec![(Vec::new(), Vec::new()); files.len()];
    for round in 0..=rounds {
        for (at, file) in files.iter().enumerate().skip(1) {
            d.run_until(Duration::from_millis(1000), |_| false);
            let started = Instant::now();
            d.choose_folder(w, FolderAction::Step(true));
            let there = d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, file));
            assert!(there, "step to {}", file.display());
            let open = ms(started.elapsed());
            d.show_page(w);
            assert!(d.run_until(Duration::from_secs(10), |d| d.sharp(w)));
            // The first step has no direction to go by.
            if round > 0 && at > 1 {
                times[at].0.push(open);
                times[at].1.push(ms(started.elapsed()));
            }
        }
        d.choose_folder(w, FolderAction::Go(files[0].clone()));
        assert!(d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, &files[0])));
    }
    for (at, source) in sources.iter().enumerate().skip(2) {
        let (open, sharp) = &times[at];
        println!("Next to {source}, open:  {}", stats::felt(open));
        println!("Next to {source}, sharp: {}", stats::felt(sharp));
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// Three quick steps through big photos: from the last press until the photo
/// it leads to is on screen, and until it is decoded whole.
pub fn passed_photos(dir: &Path, rounds: usize) {
    for source in ["photo-24mp.jpg", "photo-48mp.jpg", "photo-48mp.heic"] {
        let (folder, files) = folder_of(dir, "felt-passed-photos", &[source; 5]);
        let (mut d, w) = AppDriver::at(&files[0], files.len());
        for quick in [false, true] {
            let (mut shown, mut whole) = (Vec::new(), Vec::new());
            for round in 0..=rounds {
                d.choose_folder(w, FolderAction::Go(files[0].clone()));
                d.run_until(Duration::from_secs(10), |d| {
                    d.doc_ready(w, &files[0]) && d.sharp(w)
                });
                // What earlier rounds left running comes to its end.
                d.run_until(Duration::from_millis(1500), |_| false);
                let last = if quick { 3 } else { 1 };
                for file in &files[1..last] {
                    d.choose_folder(w, FolderAction::Step(true));
                    let to = |d: &AppDriver| {
                        (d.folder(w)).is_some_and(|f| f.files.get(f.current) == Some(file))
                    };
                    assert!(d.run_until(Duration::from_secs(10), to), "a quick step");
                    d.run_until(Duration::from_millis(60), |_| false);
                }
                let started = Instant::now();
                d.choose_folder(w, FolderAction::Step(true));
                let file = &files[last];
                assert!(d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, file)));
                let first = ms(started.elapsed());
                assert!(d.run_until(Duration::from_secs(10), |d| d.sharp(w)));
                if round > 0 {
                    shown.push(first);
                    whole.push(ms(started.elapsed()));
                }
            }
            let what = if quick {
                "third quick step"
            } else {
                "one step"
            };
            println!("{source}, {what}, on screen: {}", stats::felt(&shown));
            println!("{source}, {what}, whole:     {}", stats::felt(&whole));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Next while the photo it leads to is being read ahead: `pause` after the one
/// in front is whole, until the next is on screen.
pub fn steady_photos(dir: &Path, rounds: usize) {
    for source in ["photo-48mp.jpg", "photo-48mp.heic"] {
        let (folder, files) = folder_of(dir, "felt-steady-photos", &[source; 8]);
        let (mut d, w) = AppDriver::at(&files[0], files.len());
        for (at_pause, pause) in [10, 40, 80].into_iter().enumerate() {
            let (mut shown, mut whole) = (Vec::new(), Vec::new());
            for round in usize::from(at_pause > 0)..=rounds {
                d.choose_folder(w, FolderAction::Go(files[0].clone()));
                d.run_until(Duration::from_secs(10), |d| {
                    d.doc_ready(w, &files[0]) && d.sharp(w)
                });
                d.run_until(Duration::from_millis(700), |_| false);
                for (at, file) in files.iter().enumerate().skip(1) {
                    let started = Instant::now();
                    d.choose_folder(w, FolderAction::Step(true));
                    assert!(d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, file)));
                    let first = ms(started.elapsed());
                    assert!(d.run_until(Duration::from_secs(10), |d| d.sharp(w)));
                    if round > 0 && at > 2 {
                        shown.push(first);
                        whole.push(ms(started.elapsed()));
                    }
                    d.run_until(Duration::from_millis(pause), |_| false);
                }
            }
            println!(
                "{source}, {pause} ms after whole, on screen: {}",
                stats::felt(&shown)
            );
            println!(
                "{source}, {pause} ms after whole, whole:     {}",
                stats::felt(&whole)
            );
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Start with twelve files: from the list until the first picture, and until
/// the last.
pub fn start(dir: &Path, rounds: usize) {
    let sources = [
        "scans-20.pdf",
        "photo-48mp.jpg",
        "form-3.pdf",
        "photo-24mp.heic",
        "packet-300.pdf",
        "photo-12mp.jpg",
    ];
    let list = |files: &[PathBuf]| {
        let look = |path: &PathBuf| (path.clone(), path.metadata().expect("a sample"));
        prev::app::start::RecentFile::list(files.iter().map(look).collect())
    };
    let (mut first, mut last) = (Vec::new(), Vec::new());
    for round in 0..=rounds {
        // New files each time: macOS has no picture of them yet.
        let (folder, files) = folder_of(dir, "felt-start", &[sources, sources].concat());
        let mut d = AppDriver::new();
        let open = d.prev.open_paths(Vec::new());
        d.add(open);
        d.run_until(Duration::from_millis(200), |_| false);
        // Tall enough for all twelve.
        let w = d.window_id();
        d.prev.start_mut(w).expect("Start").viewport = 4000.;
        let started = Instant::now();
        d.send(Message::RecentFilesRead(
            d.prev.recent_reads,
            Some(list(&files)),
        ));
        let made = |d: &AppDriver| {
            let pictures = d.prev.pictures();
            (d.prev.recent().iter())
                .filter(|file| pictures.of(file).is_some())
                .count()
        };
        assert!(d.run_until(Duration::from_secs(20), |d| made(d) > 0));
        let one = ms(started.elapsed());
        let all = d.run_until(Duration::from_secs(20), |d| made(d) == files.len());
        assert!(all, "{} of {} pictures", made(&d), files.len());
        if round > 0 {
            first.push(one);
            last.push(ms(started.elapsed()));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
    println!("Start, 12 files, first picture: {}", stats::felt(&first));
    println!("Start, 12 files, last picture:  {}", stats::felt(&last));
}

pub fn run(dir: &Path, rounds: usize) {
    println!("=== Folder stepping (real Prev state machine, isolated HOME) ===");

    let (folder_dir, canonical, mut d) = six_files(dir);
    let w = d.window_id();

    let transitions = [
        ("pdf300 -> pdf3", 0, 1),
        ("pdf3 -> scan20", 1, 2),
        ("scan20 -> heic12mp", 2, 3),
        ("heic12mp -> md", 3, 4),
        ("md -> jpg12mp", 4, 5),
        ("jpg12mp -> pdf300 (revisit)", 5, 0),
    ];

    let mut results: Vec<(&str, Vec<f64>, Vec<f64>)> = transitions
        .iter()
        .map(|(label, _, _)| (*label, Vec::new(), Vec::new()))
        .collect();

    for round in 0..=rounds.max(3) {
        for (idx, &(_label, _from, to)) in transitions.iter().enumerate() {
            let target = &canonical[to].1;
            let started = Instant::now();
            d.choose_folder(w, FolderAction::Go(target.clone()));
            assert!(
                d.run_until(Duration::from_secs(10), |d| d.doc_ready(w, target)),
                "step to {}",
                target.display()
            );
            let open_ms = ms(started.elapsed());
            // For PDFs, also drive initial viewport + 2x scale until page 0 tiles are sharp
            // (real time until the user sees a sharp page after stepping).
            let mut sharp_ms = open_ms;
            let is_pdf = matches!(
                &d.prev.windows[&w].active_tab().content,
                Content::Document(doc) if doc.pdf.is_some()
            );
            if is_pdf {
                let doc_id = d.prev.windows[&w].active_tab().id;
                d.send(Message::Pdf(
                    doc_id,
                    prev::pdf::window::Message::Viewer(prev::pdf::viewer::PdfMessage::DeviceScale(
                        2.0,
                    )),
                ));
                d.send(Message::Pdf(
                    doc_id,
                    prev::pdf::window::Message::Viewer(prev::pdf::viewer::PdfMessage::ViewChanged(
                        prev::pdf::layout::Area {
                            x: 0.0,
                            y: 0.0,
                            width: 1728.0,
                            height: 1070.0,
                        },
                    )),
                ));
                assert!(
                    d.run_until(Duration::from_secs(10), |d| {
                        let Content::Document(doc) = &d.prev.windows[&w].active_tab().content
                        else {
                            return false;
                        };
                        doc.pdf
                            .as_ref()
                            .and_then(|p| p.viewer())
                            .is_some_and(|v| v.page_tiles_ready(0))
                    }),
                    "tiles sharp for {}",
                    target.display()
                );
                sharp_ms = ms(started.elapsed());
            }
            if round > 0 {
                results[idx].1.push(open_ms);
                results[idx].2.push(sharp_ms);
            }
        }
    }

    for (label, open_times, sharp_times) in &results {
        println!(
            "  step {label:28}: open {} | sharp {}",
            stats::format_ms(open_times),
            stats::format_ms(sharp_times)
        );
    }

    // Measure Folder Bar grid thumbnail loading (panel open -> all 6 previews loaded)
    let mut thumb_ms = Vec::new();
    for round in 0..=rounds.max(3) {
        // Close panel if open (sync_folders clears previews on close!)
        if d.folder(w).is_some_and(|f| f.panel) {
            d.choose_folder(w, FolderAction::ClosePanel);
            d.run_until(Duration::from_millis(200), |d| {
                d.folder(w)
                    .is_some_and(|f| !f.panel && f.previews.is_empty())
            });
        }
        let started = Instant::now();
        d.choose_folder(w, FolderAction::Panel);
        let ok = d.run_until(Duration::from_secs(15), |d| {
            d.folder(w)
                .is_some_and(|f| f.previews.len() >= canonical.len() && f.loading.is_empty())
        });
        let took = ms(started.elapsed());
        assert!(ok, "the thumbnails did not arrive in 15 s");
        if round > 0 {
            thumb_ms.push(took);
        }
    }
    println!(
        "  Folder Bar 6 thumbnails (panel open): {}",
        stats::format_ms(&thumb_ms)
    );

    let _ = std::fs::remove_dir_all(&folder_dir);
}
