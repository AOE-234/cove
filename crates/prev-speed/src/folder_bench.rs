//! Folder stepping probe using the real `Prev` application state machine on a
//! disposable folder of synthetic files (PDF, scan PDF, HEIC, Markdown).
//!
//! Safety: refuses to run unless `HOME` points to a temporary folder outside the real home folder,
//! so the user's real Application Support / live settings / recents can never be touched.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::futures::{StreamExt, stream::BoxStream};
use iced::window;
use iced_runtime::Action as Run;
use prev::Prev;
use prev::app::{Content, Message};
use prev::ui::Outside;
use prev::ui::reading::folder::{Action as FolderAction, Folder};
use prev_store::settings::Settings;

use crate::scroll::ms;
use crate::stats;

fn assert_isolated_home() {
    let state = prev_store::paths::state_dir().expect("state_dir");
    assert!(
        state.starts_with(std::env::temp_dir()),
        "REFUSED: folder-step requires isolated HOME (got state_dir={})",
        state.display()
    );
}

struct AppDriver {
    prev: Prev,
    streams: Vec<BoxStream<'static, Run<Message>>>,
}

impl AppDriver {
    fn new() -> Self {
        assert_isolated_home();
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

pub fn run(dir: &Path, rounds: usize) {
    assert_isolated_home();
    println!("=== Folder stepping (real Prev state machine, isolated HOME) ===");

    let folder_dir = dir.join("folder-step-bench");
    let _ = std::fs::remove_dir_all(&folder_dir);
    std::fs::create_dir_all(&folder_dir).expect("create folder-step-bench");

    // 6-file grading folder mixing PDFs, scans, photos, Markdown
    let files: Vec<(&str, PathBuf)> = vec![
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

    let canonical: Vec<(&str, PathBuf)> = files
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
        if ok && round > 0 {
            thumb_ms.push(took);
        }
    }
    println!(
        "  Folder Bar 6 thumbnails (panel open): {}",
        stats::format_ms(&thumb_ms)
    );

    let _ = std::fs::remove_dir_all(&folder_dir);
}
