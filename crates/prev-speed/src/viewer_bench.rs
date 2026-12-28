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
