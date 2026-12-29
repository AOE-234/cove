#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Through the viewer, as the app draws: time from the viewer's first
//! request for a screen until every visible tile and preview is drawn into
//! memory. Opening the file comes before the clock starts, and the GPU
//! upload and showing on screen are not part of it.
//! Only public viewer calls that exist in every build compared are used,
//! so this file also builds against older commits.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::StreamExt;
use iced::futures::executor::block_on;
use prev::pdf::layout::Area;
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Opened, RenderPool, flatten};

const VIEW: (f32, f32) = (1728.0, 1070.0);
const DEVICE_SCALE: f32 = 2.0;

use crate::fixtures;
use crate::stats::felt;
use crate::{ms, summary};

/// Runs the viewer's tasks until every visible tile is sharp, then lets the
/// rest finish; gives the time to sharp.
fn until_sharp(viewer: &mut PdfViewer, task: iced::Task<PdfMessage>) -> Duration {
    let started = Instant::now();
    let mut streams = iced::futures::stream::SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    let sharp = |viewer: &PdfViewer| {
        let pages = viewer.layout.visible_pages(&viewer.view);
        !pages.is_empty()
            && pages
                .into_iter()
                .all(|page| viewer.page_tiles_ready(page) && viewer.previews.contains_key(&page))
    };
    // Pages drawn ahead can be sharp before the first reply.
    let mut at = sharp(viewer).then_some(Duration::ZERO);
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let next = viewer.update(message);
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
            if at.is_none() && sharp(viewer) {
                at = Some(started.elapsed());
            }
        }
        let _ = viewer.take_requests();
    }
    at.expect("the screen never got sharp")
}

/// Through the viewer, as the app draws: a document opened afresh until
/// its first screen is sharp, then the next page, nine times, then a page far
/// from them, which nothing drew ahead.
pub fn run(dir: &Path, rounds: usize) {
    let threads = std::env::var("PREV_SPEED_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(14);
    let pool = RenderPool::new(threads);
    for (name, file) in [
        ("text pages", "packet-300.pdf"),
        ("scanned pages", "scans-20.pdf"),
    ] {
        let mut first = Vec::new();
        let mut further = Vec::new();
        let mut far = Vec::new();
        for round in 0..=rounds {
            let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), dir.join(file));
            let Ok(Opened::Ready(info)) = flatten(block_on(opened)) else {
                panic!("open {file}");
            };
            let page = info.page_sizes.len() * 3 / 4;
            let mut viewer = PdfViewer::new(handle, info, Arc::clone(&pool));
            let scale = viewer.update(PdfMessage::DeviceScale(DEVICE_SCALE));
            let view = viewer.update(PdfMessage::ViewChanged(Area {
                x: 0.0,
                y: 0.0,
                width: VIEW.0,
                height: VIEW.1,
            }));
            let task = iced::Task::batch([scale, view]);
            let opened = until_sharp(&mut viewer, task);
            let mut pages = Vec::new();
            for _ in 0..9 {
                let task = viewer.update(PdfMessage::NextPage);
                pages.push(ms(until_sharp(&mut viewer, task)));
            }
            let task = viewer.update(PdfMessage::GoTo { page, point: None });
            let jumped = until_sharp(&mut viewer, task);
            // The first round only warms up.
            if round > 0 {
                first.push(ms(opened));
                further.extend(pages);
                far.push(ms(jumped));
            }
        }
        println!(
            "{name}, {threads} render threads, through the viewer; from the first request for a screen (the file already open) until its tiles and previews are drawn in memory, GPU and screen not included:"
        );
        println!("  first screen drawn  {}", summary(&first));
        println!("  next page drawn     {}", summary(&further));
        println!("  far page drawn      {}", summary(&far));
    }
}

fn opened(path: &Path, pool: &Arc<RenderPool>) -> PdfViewer {
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.to_owned());
    let Ok(Opened::Ready(info)) = flatten(block_on(opened)) else {
        panic!("open {}", path.display());
    };
    PdfViewer::new(handle, info, Arc::clone(pool))
}

fn view_at(y: f32) -> PdfMessage {
    PdfMessage::ViewChanged(Area {
        x: 0.0,
        y,
        width: VIEW.0,
        height: VIEW.1,
    })
}

/// A PDF without a table of contents, opened as the window opens it: the
/// contents are asked for before the first page. Also the next page straight
/// after, and when the contents come.
pub fn first_page(dir: &Path, rounds: usize) {
    let pool = RenderPool::new(14);
    let (mut parsed, mut sharp, mut next, mut contents) = (vec![], vec![], vec![], vec![]);
    for round in 0..=rounds {
        let mut viewer = opened(&dir.join("packet-300.pdf"), &pool);
        let started = Instant::now();
        let outline = viewer.handle.outline();
        let answered = std::thread::spawn(move || {
            let _ = flatten(block_on(outline)).expect("the contents");
            ms(started.elapsed())
        });
        flatten(block_on(viewer.handle.display(0))).expect("the first page");
        let first = ms(started.elapsed());
        let scale = viewer.update(PdfMessage::DeviceScale(DEVICE_SCALE));
        let view = viewer.update(view_at(0.0));
        until_sharp(&mut viewer, iced::Task::batch([scale, view]));
        let drawn = ms(started.elapsed());
        let task = viewer.update(PdfMessage::NextPage);
        let further = ms(until_sharp(&mut viewer, task));
        let answered = answered.join().expect("the contents");
        if round > 0 {
            parsed.push(first);
            sharp.push(drawn);
            next.push(further);
            contents.push(answered);
        }
    }
    println!("first page read, contents asked first: {}", felt(&parsed));
    println!("first screen drawn, all replies in:    {}", felt(&sharp));
    println!("next page drawn:                       {}", felt(&next));
    println!("the contents answered:                 {}", felt(&contents));
}

/// The viewer and its open tasks, driven a frame at a time.
struct Reading {
    viewer: PdfViewer,
    tasks: iced::futures::stream::SelectAll<
        iced::futures::stream::BoxStream<'static, iced_runtime::Action<PdfMessage>>,
    >,
    displays: usize,
}

impl Reading {
    fn take(&mut self, task: iced::Task<PdfMessage>) {
        self.tasks.extend(iced_runtime::task::into_stream(task));
    }

    fn send(&mut self, message: PdfMessage) {
        let task = self.viewer.update(message);
        self.take(task);
    }

    /// Takes in whatever is ready until `limit` or `done`.
    fn run(&mut self, limit: Duration, done: impl Fn(&PdfViewer) -> bool) -> bool {
        use iced::futures::FutureExt;
        let end = Instant::now() + limit;
        loop {
            if done(&self.viewer) {
                return true;
            }
            match self.tasks.next().now_or_never().flatten() {
                Some(iced_runtime::Action::Output(message)) => {
                    let reply = match &message {
                        PdfMessage::Fresh(_, reply) => reply,
                        other => other,
                    };
                    self.displays += usize::from(matches!(reply, PdfMessage::DisplayReady(..)));
                    self.send(message);
                    let _ = self.viewer.take_requests();
                }
                Some(_) => {}
                None if Instant::now() >= end => return false,
                None => std::thread::sleep(Duration::from_micros(100)),
            }
        }
    }
}

fn front_is_sharp(viewer: &PdfViewer) -> bool {
    let pages = viewer.layout.visible_pages(&viewer.view);
    !pages.is_empty()
        && pages
            .into_iter()
            .all(|page| viewer.page_tiles_ready(page) && viewer.previews.contains_key(&page))
}

/// The page one stops on after passing many others: by the scroll bar, by the
/// thumbnails, and the words of a scan; each beside the same page reached
/// directly.
pub fn passed(dir: &Path, rounds: usize) {
    let pool = RenderPool::new(14);
    let made = |name: &str, make: fn() -> Vec<u8>| {
        let path = dir.join(name);
        if !path.exists() {
            std::fs::write(&path, make()).expect("write the sample");
        }
        path
    };
    let files = [
        made("heavy-120.pdf", || fixtures::heavy_pdf(120)),
        dir.join("packet-300.pdf"),
        dir.join("scans-20.pdf"),
    ];
    const FRAME: Duration = Duration::from_micros(8_333);
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let fresh = opened(&path, &pool);
        let mut parse = Vec::new();
        for page in 0..5 {
            let started = Instant::now();
            flatten(block_on(fresh.handle.display(page))).expect("a page");
            parse.push(ms(started.elapsed()));
        }
        println!("{name}: one page read in {}", felt(&parse));
        for (way, steps, thumbnails) in [
            ("going there directly", 0, false),
            ("scrolling there", 60, false),
            ("thumbnails on the way", 60, true),
        ] {
            let (mut stop, mut waited) = (vec![], vec![]);
            for round in 0..=rounds {
                let mut reading = Reading {
                    viewer: opened(&path, &pool),
                    tasks: Default::default(),
                    displays: 0,
                };
                let last_page = reading.viewer.page_count() - 1;
                reading.send(PdfMessage::DeviceScale(DEVICE_SCALE));
                reading.send(view_at(0.0));
                reading.run(Duration::from_secs(20), front_is_sharp);
                reading.run(Duration::from_millis(400), |_| false);
                for step in 1..steps {
                    let page = (step * 2).min(last_page);
                    if thumbnails {
                        let task = reading.viewer.request_thumbnails(page..page + 12);
                        reading.take(task);
                    } else {
                        let y = reading.viewer.layout.page_area(page).map_or(0.0, |a| a.y);
                        reading.send(view_at(y));
                    }
                    reading.run(FRAME, |_| false);
                }
                reading.displays = 0;
                let stopped = Instant::now();
                let page = 119.min(last_page);
                let y = reading.viewer.layout.page_area(page).map_or(0.0, |a| a.y);
                reading.send(view_at(y));
                assert!(
                    reading.run(Duration::from_secs(60), front_is_sharp),
                    "{name} never got sharp"
                );
                if round > 0 {
                    stop.push(ms(stopped.elapsed()));
                    waited.push(reading.displays);
                }
            }
            println!(
                "{name}, {way}: stop to sharp {}; pages read meanwhile {waited:?}",
                felt(&stop)
            );
        }
    }
    let scan = made("typed-scan-10.pdf", || fixtures::typed_scan_pdf(10));
    let (mut words, mut alone) = (vec![], vec![]);
    for round in 0..=rounds {
        for ten in [false, true] {
            let mut reading = Reading {
                viewer: opened(&scan, &pool),
                tasks: Default::default(),
                displays: 0,
            };
            reading.viewer.live_text_enabled = true;
            reading.send(PdfMessage::DeviceScale(DEVICE_SCALE));
            for page in if ten { 0..9 } else { 0..0 } {
                let y = reading.viewer.layout.page_area(page).map_or(0.0, |a| a.y);
                reading.send(view_at(y));
                reading.run(Duration::from_millis(100), |_| false);
            }
            let y = reading.viewer.layout.page_area(9).map_or(0.0, |a| a.y);
            let started = Instant::now();
            reading.send(view_at(y));
            let read = reading.run(Duration::from_secs(20), |viewer| viewer.is_page_ocr(9));
            assert!(read, "the last page's words never came");
            if round > 0 {
                if ten { &mut words } else { &mut alone }.push(ms(started.elapsed()));
            }
        }
    }
    println!(
        "words of the page in front, alone:           {}",
        felt(&alone)
    );
    println!(
        "words of the page in front, after nine more: {}",
        felt(&words)
    );
}
