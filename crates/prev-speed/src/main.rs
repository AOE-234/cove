//! Headless speed measurements on made-up files. Never installed.
//!
//! ```text
//! prev-speed startup [ROUNDS]         fresh process to first headless Start draw
//! prev-speed open-sample FILE         macOS open ms, sampled peak and retained heap MiB
//! prev-speed fixtures DIR             make the test files
//! prev-speed tiles DIR [ROUNDS]       time to all visible tiles sharp, by render threads
//! prev-speed reading DIR [ROUNDS]    the same for screens further into an open document
//! prev-speed text DIR [ROUNDS]        the same, with text extraction before or after the tiles
//! prev-speed scroll DIR              trackpad scrolling through a whole PDF window, frame by frame
//! prev-speed hand DIR             120 Hz Command-drag and release through a PDF window
//! prev-speed deep-zoom DIR          400–600% pans, Command-wheel zooms and jumps at 120 Hz
//! prev-speed viewer DIR [ROUNDS]     through the viewer: open to sharp, and each page further on
//! prev-speed paging DIR               tiles drawn paging down ten pages and back, by tile budget
//! prev-speed heic DIR [ROUNDS]        HEIC decode time (native on macOS)
//! prev-speed outline DIR [ROUNDS]     open to first page, outline asked for before or after it
//! prev-speed photo-fixtures DIR        make the photo test files (DIR/photos, DIR/folders)
//! prev-speed media DIR PART           edits and scrolling: sharpen, drawing, photo or note
//! prev-speed imageio DIR              native photo previews
//! prev-speed photo-open DIR [ROUNDS]  first photo display
//! prev-speed split-photo DIR [ROUNDS] split photo view
//! prev-speed folder-step DIR [ROUNDS] stepping through a folder
//! prev-speed markup DIR [ROUNDS]      pen, shapes and erasing
//! prev-speed markup-gpu DIR [ROUNDS]  the same on Metal
//! prev-speed deep-zoom-edited DIR     zoom after adding marks
//! prev-speed metal-memory DIR [STEPS] [DOCS]   Metal allocations
//! prev-speed first-tile DIR           first and later tiles
//! prev-speed pages DIR                display lists, links and markup
//! prev-speed laser                    laser pointer drawing
//! prev-speed markdown DIR [ROUNDS]    Markdown parsing and diagrams
//! prev-speed find-bench DIR [ROUNDS]  Find in PDF and Markdown
//! prev-speed gap DIR       exports, OCR typing and long Markdown
//! prev-speed save-bench DIR OUT [ROUNDS]  repeated saves
//! prev-speed fonts                    reading the system font list, once a process
//! prev-speed save DIR OUT             edits and exports, written to OUT
//! ```
//!
//! The screen is the user's MacBook's at 2×: 1728 × 1117 points, full screen,
//! the page area about 1728 × 1070.

mod find_bench;
mod fixtures;
mod folder_bench;
mod gap;
mod markup_bench;
mod media_bench;
mod open_sample;
mod photo_bench;
mod scroll;
mod startup;
mod stats;
mod viewer_bench;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::executor::block_on;
use iced::futures::{FutureExt, StreamExt};
use prev::pdf::layout::{self, Area, Fit, ViewMode};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev_pdf::engine::{Bitmap, Engine, PageDisplay};
use prev_pdf::geometry::{PixelRect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, DocumentInfo, Opened, RenderPool, Ticket, flatten};

const VIEW: (f32, f32) = (1728.0, 1070.0);
const DEVICE_SCALE: f32 = 2.0;
const THREADS: [usize; 6] = [6, 8, 12, 14, 16, 18];
/// Text extraction's old and new priority.
const TEXT_BEFORE: u32 = 8;
const TEXT_AFTER: u32 = 1024;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = || PathBuf::from(args.get(1).expect("a fixtures folder"));
    let rounds = |index: usize, default: usize| {
        args.get(index)
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    };
    match args.first().map(String::as_str) {
        Some("fixtures") => fixtures::write_all(&dir()).expect("write fixtures"),
        Some("photo-fixtures") => {
            fixtures::write_photos(&dir().join("photos")).expect("write photo fixtures");
            fixtures::write_folders(&dir(), &dir().join("folders")).expect("write folders");
        }
        Some("hand") => scroll::hand(&dir()),
        Some("deep-zoom") => scroll::deep_zoom(&dir()),
        Some("deep-zoom-edited") => markup_bench::deep_zoom_edited(&dir()),
        Some("markup") => markup_bench::run(&dir(), rounds(2, 5)),
        Some("markup-gpu") => markup_bench::run_gpu(&dir(), rounds(2, 3)),
        Some("photo-open") => photo_bench::photo_open(&dir(), rounds(2, 5)),
        Some("split-photo") => photo_bench::split_photo(&dir(), rounds(2, 5)),
        Some("find-bench") => find_bench::run(&dir(), rounds(2, 5)),
        Some("gap") => gap::run(&dir()),
        Some("media") => media_bench::run(&dir(), args.get(2).map_or("", String::as_str)),
        Some("folder-step") => folder_bench::run(&dir(), rounds(2, 5)),
        Some("save-bench") => save::save_bench(
            &dir(),
            &PathBuf::from(args.get(2).expect("an output folder")),
            rounds(3, 5),
        ),
        // Apple's photo engine exists only on the Mac.
        Some("imageio") => {
            for name in ["12mp", "24mp", "48mp"] {
                for format in ["heic", "jpg"] {
                    let path = dir().join(format!("photo-{name}.{format}"));
                    let mut times = Vec::new();
                    for _ in 0..5 {
                        let started = Instant::now();
                        let bytes = std::fs::read(&path).unwrap();
                        let copy =
                            prev_image::apple::copy(&std::sync::Arc::new(bytes), |(w, h)| {
                                w.max(h) / if name == "48mp" { 2 } else { 1 }
                            });
                        assert!(copy.is_some());
                        times.push(ms(started.elapsed()));
                    }
                    println!("{name} {format}: {}", summary(&times));
                }
            }
        }
        Some("metal-memory") => scroll::memory::run(&dir(), rounds(2, 384), rounds(3, 8)),
        Some("startup") => startup::run(rounds(1, 5)),
        Some("startup-sample") => startup::sample(),
        Some("open-sample") => open_sample::run(dir()),
        Some("tiles") => tiles(&dir(), rounds(2, 7)),
        Some("laser") => laser_bench(),
        Some("text") => text_order(&dir(), rounds(2, 9)),
        Some("reading") => reading(&dir(), rounds(2, 9)),
        Some("paging") => paging(&dir()),
        Some("first-tile") => {
            // How long a page's first and later tiles take to draw alone, on
            // one thread: what tells a typed page from a scan.
            for file in ["packet-300.pdf", "scans-20.pdf"] {
                let (handle, _) = open(&dir().join(file));
                let (mut first, mut later) = (Vec::new(), Vec::new());
                for page in 0..20 {
                    let display = flatten(block_on(handle.display(page))).unwrap();
                    for (index, y) in [0, 512, 1024].into_iter().enumerate() {
                        let area = prev_pdf::geometry::PixelRect {
                            x: 0,
                            y,
                            width: 512,
                            height: 512,
                        };
                        let started = Instant::now();
                        let _ = display.render(2.0, area);
                        let took = ms(started.elapsed());
                        if index == 0 {
                            first.push(took)
                        } else {
                            later.push(took)
                        }
                    }
                }
                println!(
                    "{file}: first tile {}; later tiles {}",
                    summary(&first),
                    summary(&later)
                );
            }
        }
        Some("pages") => {
            for file in ["packet-300.pdf", "scans-20.pdf"] {
                let (handle, _) = open(&dir().join(file));
                let (mut display, mut markup, mut links) = (Vec::new(), Vec::new(), Vec::new());
                for page in 0..20 {
                    let started = Instant::now();
                    flatten(block_on(handle.display(page))).unwrap();
                    display.push(ms(started.elapsed()));
                    let started = Instant::now();
                    flatten(block_on(handle.markup(page))).unwrap();
                    markup.push(ms(started.elapsed()));
                    let started = Instant::now();
                    flatten(block_on(handle.links(page))).unwrap();
                    links.push(ms(started.elapsed()));
                }
                println!(
                    "{file}: display {}\n  markup {}\n  links {}",
                    summary(&display),
                    summary(&markup),
                    summary(&links)
                );
            }
        }
        Some("scroll") => scroll::run(&dir(), args.get(2).map(String::as_str)),
        Some("viewer") => viewer_bench::run(&dir(), rounds(2, 5)),
        Some("heic") => heic(&dir(), rounds(2, 5)),
        Some("outline") => outline(&dir(), rounds(2, 9)),
        Some("fonts") => fonts(),
        Some("markdown") => markdown_bench(rounds(2, 5)),
        Some("save") => save(
            &dir(),
            &PathBuf::from(args.get(2).expect("an output folder")),
        ),
        _ => eprintln!("usage: see crates/prev-speed/src/main.rs"),
    }
}

fn engine() -> Arc<dyn Engine> {
    Arc::new(MupdfEngine)
}

fn markdown_bench(rounds: usize) {
    use prev::markdown::rich::{RichKey, RichKind, RichOutput, collect_keys, render_rich};
    const DOC: &str = r#"# Tides & Currents Field Guide

## Overview

Cellular transport balances passive gradients and ATP-driven pumps across lipid bilayers.

| Transporter | Location | Cofactor | Notes |
| --- | --- | --- | --- |
| CTR1 | Plasma membrane | Cu(I) | High-affinity uptake |
| ATP7A | Trans-Golgi | ATP | Systemic export |
| ATP7B | Hepatocyte Golgi | ATP | Biliary excretion |

```rust
fn flux(gradient: f64, conductance: f64) -> f64 {
    -conductance * gradient
}
```

```mermaid
flowchart LR
    Blood[Portal Blood] --> CTR1[CTR1 Uptake]
    CTR1 --> ATOX1[ATOX1 Chaperone]
    ATOX1 --> ATP7B[ATP7B Golgi Pump]
    ATP7B --> CP[Ceruloplasmin]
```

```math
\Delta G = \Delta G^\circ + RT \ln \frac{[C]^c[D]^d}{[A]^a[B]^b}
```
"#;
    let mut parse_ms = Vec::new();
    let mut mermaid_ms = Vec::new();
    let mut latex_ms = Vec::new();
    let mut total_ms = Vec::new();
    for round in 0..=rounds {
        let t_total = Instant::now();
        let t_parse = Instant::now();
        let items: Vec<_> = iced::widget::markdown::parse(DOC).collect();
        let mut keys = Vec::<RichKey>::new();
        collect_keys(&items, false, 16, &mut keys);
        let dt_parse = ms(t_parse.elapsed());

        let mut dt_mermaid = 0.0;
        let mut dt_latex = 0.0;
        for key in &keys {
            let t = Instant::now();
            let out = render_rich(key);
            assert!(
                matches!(out, RichOutput::Ready { .. }),
                "rich render failed: {out:?}"
            );
            let dt = ms(t.elapsed());
            match key.kind {
                RichKind::Mermaid => dt_mermaid += dt,
                RichKind::Math => dt_latex += dt,
            }
        }
        let dt_total = ms(t_total.elapsed());
        if round > 0 {
            parse_ms.push(dt_parse);
            mermaid_ms.push(dt_mermaid);
            latex_ms.push(dt_latex);
            total_ms.push(dt_total);
        }
    }
    println!("markdown parse:       {}", summary(&parse_ms));
    println!("mermaid render:       {}", summary(&mermaid_ms));
    println!("latex render:         {}", summary(&latex_ms));
    println!("rich markdown total:  {}", summary(&total_ms));
}

fn open(path: &Path) -> (DocumentHandle, DocumentInfo) {
    let (handle, opened) = DocumentHandle::open(engine(), path.to_owned());
    match flatten(block_on(opened)).expect("open the fixture") {
        Opened::Ready(info) => (handle, info),
        Opened::NeedsPassword => panic!("fixture is locked"),
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Median, lowest and highest.
fn summary(values: &[f64]) -> String {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let median = stats::sorted_median(&sorted);
    format!(
        "median {median:8.1} ms  (min {:7.1}, max {:7.1}, n={})",
        sorted.first().copied().unwrap_or(0.0),
        sorted.last().copied().unwrap_or(0.0),
        sorted.len()
    )
}

/// The full-screen view's render scale and the tiles of each visible page,
/// as the viewer works them out.
fn screen_tiles(info: &DocumentInfo, first: usize) -> (f32, Vec<(usize, PixelRect)>) {
    let viewport = Size::new(VIEW.0, VIEW.1);
    let zoom = layout::resolve_zoom(
        Fit::Width,
        ViewMode::Continuous,
        &info.page_sizes,
        0,
        viewport,
    );
    let laid = layout::layout(ViewMode::Continuous, &info.page_sizes, 0, zoom, viewport);
    let view = Area {
        x: 0.0,
        y: laid.page_area(first).map_or(0.0, |area| area.y),
        width: VIEW.0,
        height: VIEW.1,
    };
    let scale = layout::points_to_pixels(zoom) * DEVICE_SCALE;
    let mut tiles = Vec::new();
    for page in laid.visible_pages(&view) {
        if let Some(area) = laid.page_area(page) {
            for tile in layout::visible_tiles(&area, &view, DEVICE_SCALE) {
                tiles.push((page, tile));
            }
        }
    }
    (scale, tiles)
}

struct FirstPaint {
    tiles: Duration,
    text: Duration,
    count: usize,
}

/// Opens `path` afresh (so MuPDF has decoded none of its images or fonts
/// yet), then asks for what the viewer asks for on opening — a preview and
/// the text of each visible page, and every visible tile — and times them.
fn first_paint(path: &Path, pool: &RenderPool, text_priority: u32) -> FirstPaint {
    let (handle, info) = open(path);
    paint(&handle, &info, 0, pool, text_priority)
}

/// The same for the screen whose top is page `first`.
fn paint(
    handle: &DocumentHandle,
    info: &DocumentInfo,
    first: usize,
    pool: &RenderPool,
    text_priority: u32,
) -> FirstPaint {
    let (scale, tiles) = screen_tiles(info, first);
    let mut displays = std::collections::BTreeMap::new();
    for (page, _) in &tiles {
        displays
            .entry(*page)
            .or_insert_with(|| flatten(block_on(handle.display(*page))).expect("parse the page"));
    }
    let started = Instant::now();
    let mut previews = Vec::new();
    let mut texts = Vec::new();
    for (order, (_, display)) in displays.iter().enumerate() {
        let size = display.size();
        let preview_scale = 320.0 / size.width.max(1.0);
        let (width, height) = prev_pdf::engine::page_pixels(size, preview_scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        previews.push(pool.render(
            Arc::clone(display),
            preview_scale,
            area,
            order as u32,
            Ticket::new(),
        ));
        texts.push(pool.text(Arc::clone(display), text_priority, Ticket::new()));
    }
    let pages: Vec<usize> = displays.keys().copied().collect();
    // PREV_SPEED_PROBE: one tile of each page alone first, timed.
    if std::env::var_os("PREV_SPEED_PROBE").is_some() {
        let mut probes = Vec::new();
        for (page, display) in &displays {
            if let Some((_, tile)) = tiles.iter().find(|(p, _)| p == page) {
                let display = Arc::clone(display);
                let tile = *tile;
                probes.push(pool.render(display, scale, tile, 0, Ticket::new()));
            }
        }
        for probe in probes {
            let _ = block_on(probe);
        }
        eprintln!("probe {:.1} ms", ms(started.elapsed()));
    }
    let receivers: Vec<_> = tiles
        .iter()
        .map(|(page, tile)| {
            let order = pages.iter().position(|p| p == page).unwrap_or(0) as u32;
            pool.render(
                Arc::clone(&displays[page]),
                scale,
                *tile,
                16 + order,
                Ticket::new(),
            )
        })
        .collect();
    let mut text_done = Duration::ZERO;
    let mut tiles_done = Duration::ZERO;
    // Tiles and text race on the pool; note when the last of each lands.
    let mut pending = iced::futures::stream::FuturesUnordered::new();
    for receiver in receivers {
        pending.push(async move { (true, receiver.await.is_ok()) }.boxed());
    }
    for receiver in texts {
        pending.push(async move { (false, receiver.await.is_ok()) }.boxed());
    }
    while let Some((is_tile, finished)) = block_on(pending.next()) {
        assert!(finished, "render");
        if is_tile {
            tiles_done = started.elapsed();
        } else {
            text_done = started.elapsed();
        }
    }
    for preview in previews {
        let _ = block_on(preview);
    }
    FirstPaint {
        tiles: tiles_done,
        text: text_done,
        count: tiles.len(),
    }
}

fn tiles(dir: &Path, rounds: usize) {
    let documents = [
        ("text page", dir.join("packet-300.pdf")),
        ("scanned page", dir.join("scans-20.pdf")),
    ];
    let pools = pools();
    let mut times = vec![vec![Vec::new(); pools.len()]; documents.len()];
    let mut counts = vec![0; documents.len()];
    // One warm-up, unrecorded, then rounds in a rotating order.
    for (_, path) in &documents {
        let _ = first_paint(path, &pools[0].1, TEXT_AFTER);
    }
    for round in 0..rounds {
        for step in 0..pools.len() {
            let index = (step + round) % pools.len();
            for (document, (_, path)) in documents.iter().enumerate() {
                let paint = first_paint(path, &pools[index].1, TEXT_AFTER);
                counts[document] = paint.count;
                times[document][index].push(ms(paint.tiles));
            }
        }
    }
    for (document, (name, _)) in documents.iter().enumerate() {
        println!(
            "{name}: {} tiles of 512 px at {DEVICE_SCALE}x",
            counts[document]
        );
        for (index, (threads, _)) in pools.iter().enumerate() {
            println!(
                "  {threads:2} threads  {}",
                summary(&times[document][index])
            );
        }
    }
}

/// A pool for each thread count measured: [`THREADS`], or those listed in
/// `PREV_SPEED_THREAD_LIST` ("1,2,4").
fn pools() -> Vec<(usize, Arc<RenderPool>)> {
    let list: Vec<usize> = std::env::var("PREV_SPEED_THREAD_LIST")
        .ok()
        .map(|list| {
            list.split(',')
                .filter_map(|n| n.trim().parse().ok())
                .collect()
        })
        .unwrap_or_else(|| THREADS.to_vec());
    list.into_iter()
        .map(|threads| (threads, RenderPool::new(threads)))
        .collect()
}

/// Pages after the first in a document already open: fonts already
/// drawn, each scanned page's image still to decode. One screen per round,
/// each on pages not seen before.
fn reading(dir: &Path, rounds: usize) {
    let pools = pools();
    for (name, file, pages) in [
        ("text pages", "packet-300.pdf", 300),
        ("scanned pages", "scans-20.pdf", 20),
    ] {
        let mut times = vec![Vec::new(); pools.len()];
        for (index, (_, pool)) in pools.iter().enumerate() {
            let (handle, info) = open(&dir.join(file));
            let _ = paint(&handle, &info, 0, pool, TEXT_AFTER);
            let mut page = 2;
            for _ in 0..rounds {
                if page + 1 >= pages {
                    break;
                }
                times[index].push(ms(paint(&handle, &info, page, pool, TEXT_AFTER).tiles));
                page += 2;
            }
        }
        println!("{name}, a screen further on:");
        for (index, (threads, _)) in pools.iter().enumerate() {
            println!("  {threads:2} threads  {}", summary(&times[index]));
        }
    }
}

fn text_order(dir: &Path, rounds: usize) {
    let threads: usize = std::env::var("PREV_SPEED_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(6);
    let pool = RenderPool::new(threads);
    for (name, path) in [
        ("text page", dir.join("packet-300.pdf")),
        ("scanned page", dir.join("scans-20.pdf")),
    ] {
        let _ = first_paint(&path, &pool, TEXT_AFTER);
        let mut results = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
        for round in 0..rounds {
            for step in 0..2 {
                let which = (step + round) % 2;
                let priority = [TEXT_BEFORE, TEXT_AFTER][which];
                let paint = first_paint(&path, &pool, priority);
                results[which].0.push(ms(paint.tiles));
                results[which].1.push(ms(paint.text));
            }
        }
        println!("{name}, {threads} render threads:");
        for (which, label) in ["text before tiles (old)", "text after tiles (new)"]
            .iter()
            .enumerate()
        {
            println!("  {label:24} tiles {}", summary(&results[which].0));
            println!("  {:24} text  {}", "", summary(&results[which].1));
        }
    }
}

/// Runs a viewer's tasks until none is left, as the app would.
fn pump(viewer: &mut PdfViewer, task: iced::Task<PdfMessage>) {
    let mut streams = iced::futures::stream::SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let next = viewer.update(message);
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
        }
        let _ = viewer.take_requests();
    }
}

fn paging(dir: &Path) {
    let path = dir.join("packet-300.pdf");
    let pool = RenderPool::new(14);
    let budgets = [
        (
            "128 MB per window (old)",
            Some(prev::pdf::tile_budget::DEFAULT_WINDOW),
        ),
        ("shared budget, one window (new)", None),
    ];
    println!(
        "tile budget on this machine: {} MB shared by the open PDF windows",
        prev::pdf::tile_budget::total() / (1024 * 1024),
    );
    for (label, budget) in budgets {
        prev::pdf::tile_budget::set_fixed(budget);
        let (handle, info) = open(&path);
        let mut viewer = PdfViewer::new(handle, info, Arc::clone(&pool));
        let task = viewer.update(PdfMessage::ViewChanged(Area {
            x: 0.0,
            y: 0.0,
            width: VIEW.0,
            height: VIEW.1,
        }));
        pump(&mut viewer, task);
        let task = viewer.update(PdfMessage::DeviceScale(DEVICE_SCALE));
        pump(&mut viewer, task);
        let first = viewer.tile_latencies.len();
        let started = Instant::now();
        for _ in 0..10 {
            let task = viewer.update(PdfMessage::NextPage);
            pump(&mut viewer, task);
        }
        let down = viewer.tile_latencies.len();
        let down_time = started.elapsed();
        let started = Instant::now();
        for _ in 0..10 {
            let task = viewer.update(PdfMessage::PreviousPage);
            pump(&mut viewer, task);
        }
        let back = viewer.tile_latencies.len();
        println!(
            "{label}: first view {first} tiles; ten pages down {} tiles drawn ({:.0} ms); ten back up {} tiles drawn ({:.0} ms); now on page {}",
            down - first,
            ms(down_time),
            back - down,
            ms(started.elapsed()),
            viewer.current + 1
        );
    }
    prev::pdf::tile_budget::set_fixed(None);
}

fn heic(dir: &Path, rounds: usize) {
    for (name, _, _) in fixtures::PHOTOS {
        let bytes = std::fs::read(dir.join(format!("photo-{name}.heic"))).expect("read photo");
        let mut times = Vec::new();
        for _ in 0..rounds {
            let started = Instant::now();
            let decoded =
                prev_image::decode::decode(&bytes, prev_image::ImageFormat::Heif).expect("decode");
            times.push(ms(started.elapsed()));
            assert!(decoded.width() > 0);
        }
        println!("{name} HEIC (ImageIO): {}", summary(&times));
    }
}

fn outline(dir: &Path, rounds: usize) {
    let pool = RenderPool::new(14);
    for (label, file) in [
        ("no outline", "packet-300.pdf"),
        ("300-entry outline", "packet-300-outline-300.pdf"),
        ("3000-entry outline", "packet-300-outline-3000.pdf"),
    ] {
        let path = dir.join(file);
        let mut results = [Vec::new(), Vec::new()];
        for round in 0..=rounds {
            for step in 0..2 {
                let outline_first = (step + round) % 2 == 0;
                let started = Instant::now();
                let (handle, _) = open(&path);
                let (outline, display) = if outline_first {
                    let outline = handle.outline();
                    (outline, handle.display(0))
                } else {
                    let display = handle.display(0);
                    (handle.outline(), display)
                };
                let display = flatten(block_on(display)).expect("first page");
                let preview = render_preview(&pool, display);
                let first_page = started.elapsed();
                flatten(block_on(outline)).expect("outline");
                assert!(preview.width > 0);
                // The first round only warms up.
                if round > 0 {
                    results[usize::from(!outline_first)].push(ms(first_page));
                }
            }
        }
        println!("300-page packet, {label}: open to first page preview");
        println!("  outline asked first (old)  {}", summary(&results[0]));
        println!("  first page asked first     {}", summary(&results[1]));
    }
}

fn render_preview(pool: &RenderPool, display: Arc<dyn PageDisplay>) -> Bitmap {
    let size = display.size();
    let scale = 320.0 / size.width.max(1.0);
    let (width, height) = prev_pdf::engine::page_pixels(size, scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    flatten(block_on(pool.render(
        display,
        scale,
        area,
        0,
        Ticket::new(),
    )))
    .expect("preview")
}

fn laser_bench() {
    // 5-second, 120 Hz, ~2,000 pt/s Long-trail figure-eight drag (target: p99 <= 0.5 ms).
    let base = Instant::now();
    let mut trail: Vec<(iced::Point, Instant)> = Vec::new();
    let mut wake: Vec<(iced::Point, Instant)> = Vec::new();
    let mut times_ms = Vec::with_capacity(600);
    let mut max_tris = 0_usize;
    let lifetime = Duration::from_secs(3);
    let wake_life = Duration::from_millis(160);
    for frame in 0..600_u64 {
        let now = base + Duration::from_micros(frame * 8_333);
        let t = frame as f32 * (1.0 / 120.0);
        // Figure-eight at ~2,000 pt/s peak speed across a 1728 x 1070 screen.
        let omega = 3.2_f32;
        let pos = iced::Point::new(
            864.0 + 460.0 * (omega * t).sin(),
            535.0 + 260.0 * (2.0 * omega * t).sin(),
        );
        trail.push((pos, now));
        if trail.len() > 768 {
            trail.remove(0);
        }
        trail.retain(|(_, ts)| now.saturating_duration_since(*ts) < lifetime);
        wake.push((pos, now));
        if wake.len() > 48 {
            wake.remove(0);
        }
        wake.retain(|(_, ts)| now.saturating_duration_since(*ts) < wake_life);

        let started = Instant::now();
        let (_, tris) = prev::pdf::window::laser::benchmark_frame_mesh(&trail, &wake, pos, now);
        let took_ms = ms(started.elapsed());
        max_tris = max_tris.max(tris);
        // Skip first 10 frames of warm-up.
        if frame >= 10 {
            times_ms.push(took_ms);
        }
    }
    times_ms.sort_by(f64::total_cmp);
    let p50 = times_ms[times_ms.len() / 2];
    let p99 = times_ms[(times_ms.len() * 99) / 100];
    let max = *times_ms.last().unwrap_or(&0.0);
    println!(
        "laser 5s Long-trail figure-eight (120 Hz): p50 {p50:.3} ms, p99 {p99:.3} ms, max {max:.3} ms (max {max_tris} tris, 1 mesh + 1 quad/frame)"
    );
}

fn fonts() {
    let started = Instant::now();
    let _ = iced::advanced::graphics::text::font_system();
    println!("system font list: {:.1} ms", ms(started.elapsed()));
}

mod save;
use save::save;
