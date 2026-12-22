//! Photo open latency (Early ImageIO copy + full decode + first draw)
//! and Two Photos in Split View (both PhotoEngine markup 32-tile cache contention
//! and ImageWindow Split View 120 Hz redraw).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use iced::advanced::renderer::Headless;
use iced::futures::{StreamExt, executor::block_on};
use iced::{Size, mouse};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::image::window::{ImageWindow, Message as ImageMessage, Source};
use prev_image::ImageFormat;
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{PixelRect, Size as PdfSize};
use prev_pdf::mupdf_engine::PhotoEngine;

use crate::scroll::{WINDOW, ms};
use crate::stats;

pub fn photo_open(dir: &Path, rounds: usize) {
    println!("=== Photo open (ImageWindow: Early copy vs Full Loaded + first draw) ===");
    let mut renderer = block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renderer");

    for (name, ext, format) in [
        ("12mp", "heic", ImageFormat::Heif),
        ("12mp", "jpg", ImageFormat::Jpeg),
        ("24mp", "heic", ImageFormat::Heif),
        ("24mp", "jpg", ImageFormat::Jpeg),
    ] {
        let path = dir.join(format!("photo-{name}.{ext}"));
        let mut early_ms = Vec::new();
        let mut loaded_ms = Vec::new();
        let mut draw_ms = Vec::new();

        for round in 0..=rounds {
            let started = Instant::now();
            let (mut window, task) =
                ImageWindow::open(vec![(path.clone(), Source::Raster(format))]);
            let mut streams = iced::futures::stream::SelectAll::new();
            if let Some(stream) = iced_runtime::task::into_stream(task) {
                streams.push(stream);
            }
            let mut early_at = None;
            let mut loaded_at = None;
            while let Some(action) = block_on(streams.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    let is_early = matches!(msg, ImageMessage::Early(_, _, false, Some(_)));
                    let is_loaded = matches!(msg, ImageMessage::Loaded(_, _, Ok(_)));
                    if let ImageMessage::Loaded(_, _, Err(ref e)) = msg {
                        panic!("photo load failed: {e}");
                    }
                    let next = window.update(msg);
                    if let Some(stream) = iced_runtime::task::into_stream(next) {
                        streams.push(stream);
                    }
                    if is_early && early_at.is_none() {
                        early_at = Some(ms(started.elapsed()));
                    }
                    if is_loaded {
                        loaded_at = Some(ms(started.elapsed()));
                        break;
                    }
                }
            }
            let draw_start = Instant::now();
            let mut ui = UserInterface::build(
                window.view(),
                Size::new(WINDOW.0, WINDOW.1),
                Cache::default(),
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                mouse::Cursor::Unavailable,
            );
            let dt_draw = ms(draw_start.elapsed());

            if round > 0 {
                if let Some(e) = early_at {
                    early_ms.push(e);
                }
                if let Some(l) = loaded_at {
                    loaded_ms.push(l);
                }
                draw_ms.push(dt_draw);
            }
        }
        println!("  {name} {ext:4} early:  {}", stats::format_ms(&early_ms));
        println!("  {name} {ext:4} loaded: {}", stats::format_ms(&loaded_ms));
        println!("  {name} {ext:4} draw:   {}", stats::format_ms(&draw_ms));
    }
}

pub fn split_photo(dir: &Path, rounds: usize) {
    println!("=== Two photos in Split View ===");

    // Part A: Two 12 MP PhotoEngine markup documents alternating 20 half-screen 512×512 tiles
    // each (40 tiles total vs OWNERS global cap of 32 tiles in mupdf_engine/photo.rs:82).
    let path = dir.join("photo-12mp.jpg");
    let bytes = std::fs::read(&path).expect("read 12mp jpg");
    let decoded = prev_image::decode::decode(&bytes, ImageFormat::Jpeg).expect("decode 12mp");
    let frame = &decoded.frames[0];
    let pdf_size = PdfSize::new(frame.width as f32 / 2.0, frame.height as f32 / 2.0);
    let pdf_bytes = prev_pdf::markup_document(frame.width, frame.height, &frame.pixels, pdf_size)
        .expect("build photo markup pdf");

    let tmp_dir = dir.join("split-photo-tmp");
    std::fs::create_dir_all(&tmp_dir).expect("tmp dir");
    let p_left = tmp_dir.join("left.pdf");
    let p_right = tmp_dir.join("right.pdf");
    std::fs::write(&p_left, &pdf_bytes).expect("write left");
    std::fs::write(&p_right, &pdf_bytes).expect("write right");

    // 4×5 grid = 20 tiles of 512×512 per photo (realistic 2× half-screen Split View)
    let mut tiles_20 = Vec::new();
    for row in 0..4 {
        for col in 0..5 {
            tiles_20.push(PixelRect {
                x: col * 512,
                y: row * 512,
                width: 512,
                height: 512,
            });
        }
    }
    // Also test 3×4 = 12 tiles per photo (24 total <= 32 cap) for comparison!
    let tiles_12 = &tiles_20[..12];

    for (label, tiles) in [
        ("12-tiles-each (24 <= 32 cap)", tiles_12),
        ("20-tiles-each (40 > 32 cap)", &tiles_20[..]),
    ] {
        let misses = Arc::new(AtomicUsize::new(0));
        let make_doc = |p: &Path, misses: Arc<AtomicUsize>| {
            let engine = PhotoEngine(Some(Arc::new(move |_rgb, _w, _h| {
                misses.fetch_add(1, Ordering::Relaxed);
                None
            })));
            let doc = engine.open(p).expect("open photo markup");
            doc.display(0).expect("display 0")
        };
        let left = make_doc(&p_left, Arc::clone(&misses));
        let right = make_doc(&p_right, Arc::clone(&misses));

        // Warm-up pass
        for tile in tiles {
            let _ = left.render_for_display(2.0, *tile).unwrap();
        }
        for tile in tiles {
            let _ = right.render_for_display(2.0, *tile).unwrap();
        }

        let mut pass_ms = Vec::new();
        let misses_before = misses.load(Ordering::Relaxed);
        for _ in 0..rounds.max(5) {
            let started = Instant::now();
            for tile in tiles {
                let _ = left.render_for_display(2.0, *tile).unwrap();
            }
            for tile in tiles {
                let _ = right.render_for_display(2.0, *tile).unwrap();
            }
            pass_ms.push(ms(started.elapsed()));
        }
        let total_draws = rounds.max(5) * tiles.len() * 2;
        let post_warm_misses = misses.load(Ordering::Relaxed) - misses_before;
        println!(
            "  PhotoEngine Split View {label}: {} | post-warm misses {post_warm_misses}/{total_draws} ({:.1}%)",
            stats::format_ms(&pass_ms),
            100.0 * post_warm_misses as f64 / total_draws as f64
        );
    }

    // Part B: ImageWindow Split View vs Single Pane headless redraw (60 frames)
    let mut renderer = block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("tiny-skia renderer");
    let (mut img_win, task) = ImageWindow::open(vec![(
        dir.join("photo-12mp.heic"),
        Source::Raster(ImageFormat::Heif),
    )]);
    let mut streams = iced::futures::stream::SelectAll::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    while let Some(action) = block_on(streams.next()) {
        if let iced_runtime::Action::Output(msg) = action {
            let loaded = matches!(msg, ImageMessage::Loaded(_, _, Ok(_)));
            let next = img_win.update(msg);
            if let Some(stream) = iced_runtime::task::into_stream(next) {
                streams.push(stream);
            }
            if loaded {
                break;
            }
        }
    }
    let mut measure_frames = |win: &mut ImageWindow| -> Vec<f64> {
        let mut cache = Some(Cache::default());
        let mut times = Vec::new();
        let cursor = mouse::Cursor::Available(iced::Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
        for f in 0..70 {
            let started = Instant::now();
            let mut ui = UserInterface::build(
                win.view(),
                Size::new(WINDOW.0, WINDOW.1),
                cache.take().unwrap_or_default(),
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                cursor,
            );
            cache = Some(ui.into_cache());
            if f >= 10 {
                times.push(ms(started.elapsed()));
            }
        }
        times
    };
    let single = measure_frames(&mut img_win);
    let _ = img_win.update(ImageMessage::ToggleSplitView);
    let split = measure_frames(&mut img_win);
    println!(
        "  ImageWindow single-pane frame: {}",
        stats::format_ms(&single)
    );
    println!(
        "  ImageWindow split-view frame:  {}",
        stats::format_ms(&split)
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let _ = Duration::ZERO;
}
