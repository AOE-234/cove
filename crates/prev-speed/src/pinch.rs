//! A pinch, headless: the zoom swing `PREV_BENCH` drives (×1.02 a frame,
//! 40 frames in, 40 out), at 120 frames a second in real time, with the
//! render pool working between frames as it does in the app. Each frame
//! it does what the window does on the interface thread — the zoom, the
//! tiles that arrived, and the canvas's choice of what to draw — and
//! counts what the GPU would be handed.
//!
//! Only public viewer calls that exist in every build compared are used,
//! so this file also builds against older commits.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::advanced::image::Id;
use iced::futures::executor::block_on;
use iced::futures::{FutureExt, StreamExt};
use iced::widget::image::Handle;
use prev::pdf::layout::{self, Area};
use prev::pdf::viewer::{PdfMessage, PdfViewer, TileKey, Zoom};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Opened, RenderPool, flatten};

const VIEW: (f32, f32) = (1728.0, 1070.0);
const DEVICE_SCALE: f32 = 2.0;
const FRAME: Duration = Duration::from_micros(8_333);
const STEP: f32 = 1.02;
const STEPS_EACH_WAY: usize = 40;

#[derive(Default)]
struct Counts {
    finished: usize,
    stopped: usize,
    /// Bytes of each finished tile, by key, and the key of each handle.
    arrived: HashMap<TileKey, (Id, usize)>,
    keys: HashMap<Id, TileKey>,
    drawn: HashSet<TileKey>,
}

type Streams = iced::futures::stream::SelectAll<
    iced::futures::stream::BoxStream<'static, iced_runtime::Action<PdfMessage>>,
>;

fn push(streams: &mut Streams, task: iced::Task<PdfMessage>) {
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
}

/// Hands `message` to the viewer, noting tiles, and gives the time taken.
fn deliver(
    viewer: &mut PdfViewer,
    streams: &mut Streams,
    counts: &mut Counts,
    message: PdfMessage,
) -> Duration {
    let mut inner = &message;
    while let PdfMessage::Fresh(_, boxed) = inner {
        inner = boxed;
    }
    if let PdfMessage::TileReady(key, _, result) = inner {
        match result {
            Some((handle, bytes)) => {
                counts.finished += 1;
                counts.arrived.insert(*key, (handle.id(), *bytes));
                counts.keys.insert(handle.id(), *key);
            }
            None => counts.stopped += 1,
        }
    }
    let started = Instant::now();
    let task = viewer.update(message);
    let _ = viewer.take_requests();
    let spent = started.elapsed();
    push(streams, task);
    spent
}

/// What the canvas draws this frame, as `canvas.rs` chooses it: each
/// visible page's sharp tiles and, while any is missing, its preview and
/// stand-in tiles. Gives each image's id and bytes.
fn draw_list(viewer: &PdfViewer, counts: &mut Counts) -> Vec<(Id, u64)> {
    let view = viewer.view;
    let mut images = Vec::new();
    let bytes = |handle: &Handle| match handle {
        Handle::Rgba { width, height, .. } => u64::from(*width) * u64::from(*height) * 4,
        _ => 0,
    };
    for page in viewer.layout.visible_pages(&view) {
        let Some(area) = viewer.layout.page_area(page) else {
            continue;
        };
        let tiles: Vec<_> = layout::visible_tiles(&area, &view, viewer.device_scale)
            .into_iter()
            .map(|tile| {
                let key = viewer.tile_key(page, &tile);
                (key, viewer.tile(&key))
            })
            .collect();
        if tiles.iter().any(|(_, handle)| handle.is_none()) {
            if let Some(preview) = viewer.previews.get(&page) {
                images.push((preview.id(), bytes(preview)));
            }
            let points_to_pixels = viewer.render_scale() / viewer.device_scale;
            for (pixels, scale, handle) in viewer.stand_in_tiles(page) {
                let per_pixel = points_to_pixels / scale;
                let rect = Area {
                    x: area.x + pixels.x as f32 * per_pixel,
                    y: area.y + pixels.y as f32 * per_pixel,
                    width: pixels.width as f32 * per_pixel,
                    height: pixels.height as f32 * per_pixel,
                };
                if rect.intersects(&view) {
                    images.push((handle.id(), bytes(handle)));
                    if let Some(key) = counts.keys.get(&handle.id()) {
                        counts.drawn.insert(*key);
                    }
                }
            }
        }
        for (key, handle) in tiles {
            if let Some(handle) = handle {
                images.push((handle.id(), bytes(handle)));
                counts.drawn.insert(key);
            }
        }
    }
    images
}

fn percentile(values: &mut [f64], share: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * share).round() as usize]
}

/// Bytes of the tiles still held, of those that arrived.
fn held(viewer: &PdfViewer, counts: &Counts) -> (usize, u64) {
    let mut tiles = 0;
    let mut bytes = 0;
    for (key, (id, size)) in &counts.arrived {
        if viewer.tile(key).is_some_and(|handle| handle.id() == *id) {
            tiles += 1;
            bytes += *size as u64;
        }
    }
    (tiles, bytes)
}

pub fn run(path: &Path, threads: usize, swings: usize) {
    let pool = RenderPool::new(threads);
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.to_owned());
    let Ok(Opened::Ready(info)) = flatten(block_on(opened)) else {
        panic!("open {}", path.display());
    };
    let mut viewer = PdfViewer::new(handle, info, pool);
    let mut streams: Streams = iced::futures::stream::SelectAll::new();
    let mut counts = Counts::default();
    let first = viewer.update(PdfMessage::ViewChanged(Area {
        x: 0.0,
        y: 0.0,
        width: VIEW.0,
        height: VIEW.1,
    }));
    push(&mut streams, first);
    let scale = viewer.update(PdfMessage::DeviceScale(DEVICE_SCALE));
    push(&mut streams, scale);
    // The page at rest first, sharp.
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            deliver(&mut viewer, &mut streams, &mut counts, message);
        }
    }
    let _ = draw_list(&viewer, &mut counts);
    let at_rest = (counts.finished, counts.stopped);

    let mut frame_ms = Vec::new();
    let mut zoom_ms = Vec::new();
    let mut images_per_frame = Vec::new();
    let mut drawn_mb = Vec::new();
    let mut upload_mb = Vec::new();
    let mut previous: HashSet<Id> = HashSet::new();
    let anchor = (VIEW.0 / 2.0, VIEW.1 / 2.0);
    // A slow pinch: the fingers move only every this many frames, as when
    // they pause between small moves. 1, the default, moves every frame.
    let hold: usize = std::env::var("PINCH_HOLD_FRAMES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
        .max(1);
    let started = Instant::now();
    for frame in 0..swings * STEPS_EACH_WAY * 2 * hold {
        let deadline = started + FRAME * (frame as u32 + 1);
        let step = frame / hold;
        let inward = (step / STEPS_EACH_WAY).is_multiple_of(2);
        let factor = if inward { STEP } else { 1.0 / STEP };
        let mut interface = Duration::ZERO;
        let begun = Instant::now();
        let task = if frame % hold == 0 {
            viewer.update(PdfMessage::Zoom(Zoom::By { factor, anchor }))
        } else {
            iced::Task::none()
        };
        let _ = viewer.take_requests();
        let zoom = begun.elapsed();
        interface += zoom;
        push(&mut streams, task);
        let begun = Instant::now();
        let images = draw_list(&viewer, &mut counts);
        interface += begun.elapsed();
        let ids: HashSet<Id> = images.iter().map(|(id, _)| *id).collect();
        let new_bytes: u64 = images
            .iter()
            .filter(|(id, _)| !previous.contains(id))
            .map(|(_, bytes)| *bytes)
            .sum();
        let all_bytes: u64 = images.iter().map(|(_, bytes)| *bytes).sum();
        previous = ids;
        // Tiles that land before the next frame are handled now.
        while Instant::now() < deadline {
            match streams.next().now_or_never() {
                Some(Some(iced_runtime::Action::Output(message))) => {
                    interface += deliver(&mut viewer, &mut streams, &mut counts, message);
                }
                Some(Some(_)) => {}
                Some(None) | None => std::thread::sleep(Duration::from_micros(200)),
            }
        }
        frame_ms.push(interface.as_secs_f64() * 1000.0);
        zoom_ms.push(zoom.as_secs_f64() * 1000.0);
        images_per_frame.push(images.len() as f64);
        drawn_mb.push(all_bytes as f64 / 1e6);
        upload_mb.push(new_bytes as f64 / 1e6);
    }
    let late = started.elapsed().as_secs_f64() / (FRAME.as_secs_f64() * frame_ms.len() as f64);
    let (tiles_after, bytes_after) = held(&viewer, &counts);
    let during = (counts.finished - at_rest.0, counts.stopped - at_rest.1);
    // Then a last half swing in, to rest at a zoom not seen before, and
    // the time from its last step until every visible tile is sharp.
    for _ in 0..STEPS_EACH_WAY / 2 {
        let deadline = Instant::now() + FRAME;
        let task = viewer.update(PdfMessage::Zoom(Zoom::By {
            factor: STEP,
            anchor,
        }));
        let _ = viewer.take_requests();
        push(&mut streams, task);
        let _ = draw_list(&viewer, &mut counts);
        while Instant::now() < deadline {
            match streams.next().now_or_never() {
                Some(Some(iced_runtime::Action::Output(message))) => {
                    deliver(&mut viewer, &mut streams, &mut counts, message);
                }
                Some(Some(_)) => {}
                Some(None) | None => std::thread::sleep(Duration::from_micros(200)),
            }
        }
    }
    let rested = Instant::now();
    let sharp = |viewer: &PdfViewer| {
        viewer
            .layout
            .visible_pages(&viewer.view)
            .into_iter()
            .all(|page| viewer.page_tiles_ready(page))
    };
    let mut to_sharp = None;
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            deliver(&mut viewer, &mut streams, &mut counts, message);
            if to_sharp.is_none() && sharp(&viewer) {
                to_sharp = Some(rested.elapsed());
            }
        }
    }
    let _ = draw_list(&viewer, &mut counts);
    let (tiles_settled, bytes_settled) = held(&viewer, &counts);
    let unused = counts
        .arrived
        .keys()
        .filter(|key| !counts.drawn.contains(key))
        .count();
    let total_upload: f64 = upload_mb.iter().sum();
    println!(
        "{} with {threads} render threads, {swings} swings ({} frames, run took {:.2}x real time)",
        path.file_name().unwrap_or_default().to_string_lossy(),
        frame_ms.len(),
        late
    );
    println!(
        "  interface work per frame: median {:.2} ms, p95 {:.2}, max {:.1} (of which the zoom itself: median {:.2} ms, max {:.1})",
        percentile(&mut frame_ms.clone(), 0.5),
        percentile(&mut frame_ms.clone(), 0.95),
        percentile(&mut frame_ms, 1.0),
        percentile(&mut zoom_ms.clone(), 0.5),
        percentile(&mut zoom_ms, 1.0),
    );
    println!(
        "  images drawn per frame: median {:.0}, p95 {:.0}, max {:.0}; MB drawn per frame: median {:.0}, max {:.0}",
        percentile(&mut images_per_frame.clone(), 0.5),
        percentile(&mut images_per_frame.clone(), 0.95),
        percentile(&mut images_per_frame, 1.0),
        percentile(&mut drawn_mb.clone(), 0.5),
        percentile(&mut drawn_mb, 1.0),
    );
    println!(
        "  new to the GPU per frame: median {:.1} MB, p95 {:.1}, max {:.1}; {total_upload:.0} MB in all",
        percentile(&mut upload_mb.clone(), 0.5),
        percentile(&mut upload_mb.clone(), 0.95),
        percentile(&mut upload_mb, 1.0),
    );
    println!(
        "  tiles during the pinch: {} finished, {} stopped before starting; finished but never drawn (whole run): {unused} of {}",
        during.0, during.1, counts.finished
    );
    println!(
        "  tile memory held: {tiles_after} tiles, {:.0} MB right after the swings; {tiles_settled} tiles, {:.0} MB once settled at a new zoom",
        bytes_after as f64 / 1e6,
        bytes_settled as f64 / 1e6
    );
    println!(
        "  from the last step of a zoom to every visible tile sharp: {}",
        to_sharp.map_or("never".to_owned(), |at| format!(
            "{:.0} ms",
            at.as_secs_f64() * 1000.0
        ))
    );
}
