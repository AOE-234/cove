#![allow(
    clippy::disallowed_methods,
    reason = "Temporary benchmark fixtures only"
)]
//! Headless 120 Hz markup probes: Pen, Highlighter, Shapes, Eraser (Circle & Object),
//! and deep zoom on an edited page (multiple generations + stand-in tiles).

use std::path::Path;
use std::time::{Duration, Instant};

use crate::scroll::memory::Gpu;
use iced::mouse::{self, Button::Left, Event::*};
use iced::{Event, Point};
use prev::pdf::markup::{Shape, Tool};
use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
use prev::pdf::viewer::{PdfMessage, Zoom};
use prev::pdf::window::Message;
use prev_pdf::annotation::{Annotation, Kind, Rgb};
use prev_pdf::geometry::{Point as PdfPoint, Rect as PdfRect};
use prev_store::settings::EraserMode;

use crate::scroll::{self, WINDOW, Window, ms, open, open_with_renderer, settle};
use crate::stats;

fn send(window: &mut Window, event: Event, point: Point) {
    let messages = window.events(&[event], mouse::Cursor::Available(point));
    window.apply(messages);
}

/// Runs one headless frame: drain worker replies, deliver `event`, send
/// RedrawRequested, build + draw UI (and present on Metal when `gpu` is Some),
/// returning (total_ms, build_ms, draw_and_present_ms).
fn step_frame_gpu(
    window: &mut Window,
    gpu: Option<&Gpu>,
    event: Option<Event>,
    point: Point,
) -> (f64, f64, f64) {
    let tick = Instant::now();
    let arrived = window.arrived();
    window.apply(arrived);
    if let Some(ev) = event {
        send(window, ev, point);
    }
    send(
        window,
        Event::Window(iced::window::Event::RedrawRequested(tick)),
        point,
    );
    let (built, drew) = window.build_and_draw(mouse::Cursor::Available(point), true);
    let present_start = Instant::now();
    if let Some(gpu) = gpu {
        gpu.present(window);
    }
    let presented = present_start.elapsed();
    let total = ms(tick.elapsed());
    (total, ms(built), ms(drew + presented))
}

fn step_frame(window: &mut Window, event: Option<Event>, point: Point) -> (f64, f64, f64) {
    step_frame_gpu(window, None, event, point)
}

/// Ensures page 0 text layout and markup are loaded before interacting (using real Metal wgpu).
fn open_settled_gpu(dir: &Path, file: &str, gpu: &Gpu) -> Window {
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
    let mut window = open_with_renderer(&dir.join(file), cursor, gpu.renderer());
    window.apply(vec![Message::ToggleMarkupBar]);
    settle(&mut window, cursor, Duration::from_millis(400));
    window
}

/// Waits until all edits are no longer in flight and page 0 tiles are ready,
/// drawing frames while pending so we also measure pending-paint frame cost.
fn wait_for_commit_and_tiles(window: &mut Window, point: Point) -> (f64, Vec<f64>) {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(10);
    let mut pending_frames = Vec::new();
    while Instant::now() < deadline {
        let (frame_ms, _, _) = step_frame(window, None, point);
        pending_frames.push(frame_ms);
        let done = window.window.viewer().is_some_and(|v| {
            !v.has_edits_in_flight()
                && v.pending_overlays(0).next().is_none()
                && v.page_tiles_ready(0)
        });
        if done {
            return (ms(started.elapsed()), pending_frames);
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    (ms(started.elapsed()), pending_frames)
}

/// Ensures page 0 text layout and markup are loaded before interacting.
fn open_settled(dir: &Path, file: &str) -> Window {
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0));
    let mut window = open(&dir.join(file), cursor);
    window.apply(vec![Message::ToggleMarkupBar]);
    settle(&mut window, cursor, Duration::from_millis(400));
    window
}

pub fn run(dir: &Path, rounds: usize) {
    pen_probe(dir, rounds);
    highlighter_probe(dir, rounds);
    shapes_probe(dir, rounds);
    eraser_probe(dir, rounds);
}

/// Production Metal `iced_wgpu` offscreen renderer probe (Lyon CPU tessellation + Metal submit).
pub fn run_gpu(dir: &Path, rounds: usize) {
    let gpu = Gpu::new();
    println!("=== Metal iced_wgpu offscreen markup (real Lyon tessellation + Metal present) ===");

    // 1. Pen: 120pt and 600pt (solid — real user Pen tool)
    for (label, steps) in [("pen-120pt", 120usize), ("pen-600pt", 600usize)] {
        let mut frames = Vec::new();
        let mut draw_present = Vec::new();
        let mut commit_ms = Vec::new();
        let mut window = open_settled_gpu(dir, "packet-300.pdf", &gpu);
        window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Draw))]);
        for round in 0..=rounds.min(3) {
            let y_base = 240.0 + (round as f32 * 55.0) % 450.0;
            let mut p = Point::new(420.0, y_base);
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonPressed(Left))),
                p,
            );
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                p = Point::new(420.0 + 840.0 * t, y_base + (i as f32 * 0.25).sin() * 28.0);
                let (tot, _b, dp) = step_frame_gpu(
                    &mut window,
                    Some(&gpu),
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    frames.push(tot);
                    draw_present.push(dp);
                }
            }
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonReleased(Left))),
                p,
            );
            let (c, _) = wait_for_commit_and_tiles(&mut window, p);
            if round > 0 {
                commit_ms.push(c);
            }
        }
        let over = frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  wgpu {label:12} frame:  {} (over 8.33 ms: {}/{}) | draw+present {}",
            stats::format_ms(&frames),
            over,
            frames.len(),
            stats::format_ms(&draw_present)
        );
        println!("  wgpu {label:12} commit: {}", stats::format_ms(&commit_ms));
    }

    // 2. Highlighter (text drag + commit) on Metal wgpu
    {
        use prev_pdf::annotation::TextMarkup;
        let mut frames = Vec::new();
        let mut draw_present = Vec::new();
        let mut commit_ms = Vec::new();
        let mut window = open_settled_gpu(dir, "packet-300.pdf", &gpu);
        window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Highlight(
            TextMarkup::Highlight,
        )))]);
        for round in 0..=rounds.min(3) {
            let y0 = 260.0 + (round as f32 * 60.0) % 400.0;
            let start = Point::new(460.0, y0);
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonPressed(Left))),
                start,
            );
            let mut p = start;
            for i in 1..=60 {
                let t = i as f32 / 60.0;
                p = Point::new(460.0 + 700.0 * t, y0 + 110.0 * t);
                let (tot, _b, dp) = step_frame_gpu(
                    &mut window,
                    Some(&gpu),
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    frames.push(tot);
                    draw_present.push(dp);
                }
            }
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonReleased(Left))),
                p,
            );
            let (c, _) = wait_for_commit_and_tiles(&mut window, p);
            if round > 0 {
                commit_ms.push(c);
            }
        }
        let over = frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  wgpu highlighter  frame:  {} (over 8.33 ms: {}/{}) | draw+present {}",
            stats::format_ms(&frames),
            over,
            frames.len(),
            stats::format_ms(&draw_present)
        );
        println!(
            "  wgpu highlighter  commit: {}",
            stats::format_ms(&commit_ms)
        );
    }

    // 3. Shapes (Oval) on Metal wgpu
    {
        let mut frames = Vec::new();
        let mut draw_present = Vec::new();
        let mut window = open_settled_gpu(dir, "packet-300.pdf", &gpu);
        window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Shape(
            Shape::Oval,
        )))]);
        for round in 0..=rounds.min(3) {
            let start = Point::new(360.0 + round as f32 * 20.0, 220.0);
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonPressed(Left))),
                start,
            );
            let mut p = start;
            for i in 1..=60 {
                let t = i as f32 / 60.0;
                p = Point::new(start.x + 850.0 * t, start.y + 600.0 * t);
                let (tot, _b, dp) = step_frame_gpu(
                    &mut window,
                    Some(&gpu),
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    frames.push(tot);
                    draw_present.push(dp);
                }
            }
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonReleased(Left))),
                p,
            );
            let _ = wait_for_commit_and_tiles(&mut window, p);
        }
        let over = frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  wgpu shape-oval   frame:  {} (over 8.33 ms: {}/{}) | draw+present {}",
            stats::format_ms(&frames),
            over,
            frames.len(),
            stats::format_ms(&draw_present)
        );
    }

    // 4. Eraser (Circle & Object) on Metal wgpu
    for (label, mode) in [
        ("eraser-circ", EraserMode::Circle),
        ("eraser-obj", EraserMode::Object),
    ] {
        let mut frames = Vec::new();
        let mut draw_present = Vec::new();
        let mut polylines_after = 0usize;
        let mut annots_after = 0usize;
        for round in 0..=rounds.min(3) {
            let mut window = open_settled_gpu(dir, "packet-300.pdf", &gpu);
            seed_strokes(&mut window, 20);
            window.apply(vec![Message::Edit(EditMessage::ToolSetting(
                ToolSetting::EraserMode(mode),
                true,
            ))]);
            let start = Point::new(500.0, 200.0);
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonPressed(Left))),
                start,
            );
            let mut p = start;
            for i in 1..=60 {
                let t = i as f32 / 60.0;
                p = Point::new(500.0 + (i as f32 * 0.3).sin() * 140.0, 200.0 + 700.0 * t);
                let (tot, _b, dp) = step_frame_gpu(
                    &mut window,
                    Some(&gpu),
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    frames.push(tot);
                    draw_present.push(dp);
                }
            }
            let _ = step_frame_gpu(
                &mut window,
                Some(&gpu),
                Some(Event::Mouse(ButtonReleased(Left))),
                p,
            );
            let _ = wait_for_commit_and_tiles(&mut window, p);
            if let Some(m) = window.window.viewer().and_then(|v| v.markup.get(&0)) {
                annots_after = m.annotations.len();
                polylines_after = m
                    .annotations
                    .iter()
                    .map(|a| match &a.kind {
                        Kind::Ink(strokes) => strokes.len(),
                        _ => 0,
                    })
                    .sum();
            }
        }
        let over = frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  wgpu {label:12} frame:  {} (over 8.33 ms: {}/{}; annots={annots_after}, polylines={polylines_after}) | draw+present {}",
            stats::format_ms(&frames),
            over,
            frames.len(),
            stats::format_ms(&draw_present)
        );
    }
}

fn pen_probe(dir: &Path, rounds: usize) {
    println!("=== Pen stroke (120 Hz drag + commit) ===");
    for (label, steps) in [("short-120pt", 120usize), ("long-600pt", 600usize)] {
        let mut drag_frames = Vec::new();
        let mut draw_only = Vec::new();
        let mut commit_ms = Vec::new();
        let mut pending_frames = Vec::new();
        let mut window = open_settled(dir, "packet-300.pdf");
        window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Draw))]);
        settle(
            &mut window,
            mouse::Cursor::Available(Point::new(800.0, 400.0)),
            Duration::from_millis(100),
        );

        for round in 0..=rounds {
            let y_base = 220.0 + (round as f32 * 45.0) % 500.0;
            let mut p = Point::new(420.0, y_base);
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), p);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                p = Point::new(420.0 + 840.0 * t, y_base + (i as f32 * 0.25).sin() * 28.0);
                let (tot, _built, drew) = step_frame(
                    &mut window,
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    drag_frames.push(tot);
                    draw_only.push(drew);
                }
            }
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), p);
            let (c_ms, p_frames) = wait_for_commit_and_tiles(&mut window, p);
            if round > 0 {
                commit_ms.push(c_ms);
                pending_frames.extend(p_frames);
            }
        }
        let over = drag_frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  pen {label} drag frame:   {} (over 8.33 ms: {}/{})",
            stats::format_ms(&drag_frames),
            over,
            drag_frames.len()
        );
        println!(
            "  pen {label} draw only:    {}",
            stats::format_ms(&draw_only)
        );
        println!(
            "  pen {label} pending frame:{}",
            stats::format_ms(&pending_frames)
        );
        println!(
            "  pen {label} commit->sharp:{}",
            stats::format_ms(&commit_ms)
        );
    }
}

fn highlighter_probe(dir: &Path, rounds: usize) {
    println!("=== Highlighter stroke (text drag + commit) ===");
    use prev_pdf::annotation::TextMarkup;
    let mut drag_frames = Vec::new();
    let mut draw_only = Vec::new();
    let mut commit_ms = Vec::new();
    let mut pending_frames = Vec::new();
    let mut window = open_settled(dir, "packet-300.pdf");
    window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Highlight(
        TextMarkup::Highlight,
    )))]);
    settle(
        &mut window,
        mouse::Cursor::Available(Point::new(800.0, 400.0)),
        Duration::from_millis(200),
    );

    for round in 0..=rounds {
        let y0 = 260.0 + (round as f32 * 60.0) % 420.0;
        let start = Point::new(460.0, y0);
        let _ = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), start);
        let mut p = start;
        for i in 1..=60 {
            let t = i as f32 / 60.0;
            p = Point::new(460.0 + 700.0 * t, y0 + 110.0 * t);
            let (tot, _built, drew) = step_frame(
                &mut window,
                Some(Event::Mouse(CursorMoved { position: p })),
                p,
            );
            if round > 0 {
                drag_frames.push(tot);
                draw_only.push(drew);
            }
        }
        let _ = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), p);
        let (c_ms, p_frames) = wait_for_commit_and_tiles(&mut window, p);
        if round > 0 {
            commit_ms.push(c_ms);
            pending_frames.extend(p_frames);
        }
    }
    let final_annots = window
        .window
        .viewer()
        .and_then(|v| v.markup.get(&0))
        .map_or(0, |m| m.annotations.len());
    let over = drag_frames.iter().filter(|&&x| x > 8.33).count();
    println!(
        "  highlighter drag frame:   {} (over 8.33 ms: {}/{}; annots={final_annots})",
        stats::format_ms(&drag_frames),
        over,
        drag_frames.len()
    );
    println!(
        "  highlighter draw only:    {}",
        stats::format_ms(&draw_only)
    );
    println!(
        "  highlighter pending frame:{}",
        stats::format_ms(&pending_frames)
    );
    println!(
        "  highlighter commit->sharp:{}",
        stats::format_ms(&commit_ms)
    );
}

fn shapes_probe(dir: &Path, rounds: usize) {
    println!("=== Shapes stroke (Circle & Rectangle drag across tiles + commit) ===");
    for (label, shape) in [("oval", Shape::Oval), ("rectangle", Shape::Rectangle)] {
        let mut drag_frames = Vec::new();
        let mut draw_only = Vec::new();
        let mut commit_ms = Vec::new();
        let mut pending_frames = Vec::new();
        let mut window = open_settled(dir, "packet-300.pdf");
        window.apply(vec![Message::Edit(EditMessage::SetTool(Tool::Shape(
            shape,
        )))]);
        settle(
            &mut window,
            mouse::Cursor::Available(Point::new(800.0, 400.0)),
            Duration::from_millis(100),
        );

        for round in 0..=rounds {
            let off = (round as f32 * 25.0) % 150.0;
            let start = Point::new(360.0 + off, 200.0 + off);
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), start);
            let mut p = start;
            for i in 1..=60 {
                let t = i as f32 / 60.0;
                // Span ~900×650 pt on screen => crosses multiple 512px tiles at 2×
                p = Point::new(start.x + 880.0 * t, start.y + 620.0 * t);
                let (tot, _built, drew) = step_frame(
                    &mut window,
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    drag_frames.push(tot);
                    draw_only.push(drew);
                }
            }
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), p);
            let (c_ms, p_frames) = wait_for_commit_and_tiles(&mut window, p);
            if round > 0 {
                commit_ms.push(c_ms);
                pending_frames.extend(p_frames);
            }
        }
        let over = drag_frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  shape {label:9} drag:     {} (over 8.33 ms: {}/{})",
            stats::format_ms(&drag_frames),
            over,
            drag_frames.len()
        );
        println!(
            "  shape {label:9} draw:     {}",
            stats::format_ms(&draw_only)
        );
        println!(
            "  shape {label:9} pending:  {}",
            stats::format_ms(&pending_frames)
        );
        println!(
            "  shape {label:9} commit:   {}",
            stats::format_ms(&commit_ms)
        );
    }
}

fn seed_strokes(window: &mut Window, count: usize) {
    use prev::pdf::viewer::editing::AgentEdit;
    let red = Rgb::new(0.85, 0.12, 0.12);
    for i in 0..count {
        let y = 120.0 + (i as f32) * 24.0;
        let pts: Vec<PdfPoint> = (0..32)
            .map(|k| PdfPoint::new(90.0 + k as f32 * 13.0, y + (k as f32 * 0.4).sin() * 6.0))
            .collect();
        let mut annot = Annotation::new(
            format!("seed-ink-{i}"),
            Kind::Ink(vec![pts]),
            PdfRect::new(85.0, y - 10.0, 515.0, y + 10.0),
        );
        annot.style.color = Some(red);
        annot.style.line_width = 2.5;
        window.apply(vec![Message::Edit(EditMessage::Agent(Box::new(
            AgentEdit::Add {
                page: 0,
                annotation: annot,
            },
        )))]);
    }
    let _ = wait_for_commit_and_tiles(window, Point::new(800.0, 400.0));
}

fn eraser_probe(dir: &Path, rounds: usize) {
    println!("=== Eraser stroke (Circle & Object over 20 strokes) ===");
    for (label, mode) in [
        ("circle", EraserMode::Circle),
        ("object", EraserMode::Object),
    ] {
        let mut drag_frames = Vec::new();
        let mut draw_only = Vec::new();
        let mut commit_ms = Vec::new();

        for round in 0..=rounds {
            let mut window = open_settled(dir, "packet-300.pdf");
            seed_strokes(&mut window, 20);
            window.apply(vec![Message::Edit(EditMessage::ToolSetting(
                ToolSetting::EraserMode(mode),
                true,
            ))]);
            settle(
                &mut window,
                mouse::Cursor::Available(Point::new(800.0, 400.0)),
                Duration::from_millis(80),
            );

            let start = Point::new(500.0, 200.0);
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), start);
            let mut p = start;
            for i in 1..=60 {
                let t = i as f32 / 60.0;
                p = Point::new(500.0 + (i as f32 * 0.3).sin() * 140.0, 200.0 + 700.0 * t);
                let (tot, _built, drew) = step_frame(
                    &mut window,
                    Some(Event::Mouse(CursorMoved { position: p })),
                    p,
                );
                if round > 0 {
                    drag_frames.push(tot);
                    draw_only.push(drew);
                }
            }
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), p);
            let (c_ms, _) = wait_for_commit_and_tiles(&mut window, p);
            if round > 0 {
                commit_ms.push(c_ms);
            }
            if round == rounds {
                let left = window
                    .window
                    .viewer()
                    .and_then(|v| v.markup.get(&0))
                    .map_or(0, |m| m.annotations.len());
                println!("  eraser {label:6} strokes remaining after swipe: {left}/20");
            }
        }
        let over = drag_frames.iter().filter(|&&x| x > 8.33).count();
        println!(
            "  eraser {label:6} drag:      {} (over 8.33 ms: {}/{})",
            stats::format_ms(&drag_frames),
            over,
            drag_frames.len()
        );
        println!(
            "  eraser {label:6} draw:      {}",
            stats::format_ms(&draw_only)
        );
        println!(
            "  eraser {label:6} commit:    {}",
            stats::format_ms(&commit_ms)
        );
    }
}

/// Deep zoom (400% & 600%) on an EDITED page with multiple zoom scales and
/// generations in `tiles` (exercising `stand_ins()`, `tile_version()`, and `tile_ready()`).
pub fn deep_zoom_edited(dir: &Path) {
    println!("=== Deep zoom on an edited page (5 generations + cached scales) ===");
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0 + 20.0));
    for file in ["packet-300.pdf", "scans-20.pdf"] {
        let mut window = open(&dir.join(file), cursor);
        // Populate tiles at several zoom levels first so stand_ins() has multiple scales.
        for zoom in [1.5_f32, 2.5, 4.0] {
            window.apply(vec![Message::Viewer(PdfMessage::Zoom(Zoom::To(zoom)))]);
            settle(&mut window, cursor, Duration::from_millis(350));
        }
        // Apply 5 sequential edits on page 0 so generation >= 5 and old-generation tiles exist.
        seed_strokes(&mut window, 5);
        // Zoom to 600% and pan immediately while 600% tiles render (triggers stand_ins + tile_version).
        window.apply(vec![Message::Viewer(PdfMessage::Zoom(Zoom::To(6.0)))]);
        let pan_during_render = scroll::drive(&mut window, &[24.0; 180], cursor, |i, dy| {
            mouse::ScrollDelta::Pixels {
                x: if (i + 30) % 120 < 60 { -20.0 } else { 20.0 },
                y: -dy,
            }
        });
        println!(
            "  {file} edited 600% pan (cold->warm): {}, late {}, blank {}",
            scroll::timings(&pan_during_render.total),
            pan_during_render.late,
            pan_during_render.empty_frames,
        );
        // Now make an edit AT 600% and measure frames while tiles re-render and arrive (tile_ready).
        let started = Instant::now();
        seed_strokes(&mut window, 1);
        let edit_600_ms = ms(started.elapsed());
        let pan_post_edit = scroll::drive(&mut window, &[24.0; 180], cursor, |i, dy| {
            mouse::ScrollDelta::Pixels {
                x: if (i + 30) % 120 < 60 { -20.0 } else { 20.0 },
                y: -dy,
            }
        });
        println!(
            "  {file} edited 600% edit->sharp: {edit_600_ms:.2} ms; post-edit pan: {}, late {}",
            scroll::timings(&pan_post_edit.total),
            pan_post_edit.late,
        );
    }
}

/// Pen strokes and card presses with the Notes sidebar open, over more and
/// more notes: the longest frame from the release until ten frames after the
/// tiles are ready.
pub fn notes(dir: &Path, rounds: usize) {
    use iced::futures::executor::block_on;
    use prev::pdf::window::Sidebar;
    use prev_pdf::worker::{DocumentHandle, Edit, flatten};
    for count in [0, 50, 300, 1000] {
        let path = dir.join(format!("notes-{count}.pdf"));
        std::fs::copy(dir.join("packet-300.pdf"), &path).expect("copy the packet");
        if count > 0 {
            let engine = std::sync::Arc::new(prev_pdf::mupdf_engine::MupdfEngine);
            let (handle, opened) = DocumentHandle::open(engine, path.clone());
            flatten(block_on(opened)).expect("open the packet");
            for note in 0..count {
                let (x, y) = (60.0 + (note / 299) as f32 * 40.0, 700.0);
                let mut annotation = Annotation::new(
                    format!("note-{note}"),
                    Kind::Note,
                    PdfRect::new(x, y, x + 14.0, y + 14.0),
                );
                annotation.contents = "Check this step. ".repeat(2 + note % 11);
                flatten(block_on(
                    handle.edit(1 + note % 299, Edit::Add(annotation, None)),
                ))
                .expect("add a note");
            }
            let to = path.clone();
            let write = Box::new(move |bytes: &[u8]| {
                std::fs::write(&to, bytes).map_err(|error| error.to_string())
            });
            flatten(block_on(handle.save(write))).expect("save the notes");
        }
        let mut window = open_settled(dir, &format!("notes-{count}.pdf"));
        window.apply(vec![
            Message::ShowSidebar(Some(Sidebar::Notes)),
            Message::Edit(EditMessage::SetTool(Tool::Draw)),
        ]);
        let pen = Point::new(900.0, 400.0);
        settle(
            &mut window,
            mouse::Cursor::Available(pen),
            Duration::from_millis(600),
        );
        let after = |window: &mut Window, point| {
            (0..10).fold(0.0_f64, |worst, _| {
                worst.max(step_frame(window, None, point).0)
            })
        };
        let (mut strokes, mut presses) = (Vec::new(), Vec::new());
        for round in 0..=rounds {
            let y = 220.0 + (round as f32 * 45.0) % 500.0;
            let mut p = Point::new(800.0, y);
            let _ = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), p);
            for i in 1..=30 {
                p = Point::new(800.0 + i as f32 * 6.0, y);
                let moved = Event::Mouse(CursorMoved { position: p });
                let _ = step_frame(&mut window, Some(moved), p);
            }
            let up = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), p).0;
            let (_, frames) = wait_for_commit_and_tiles(&mut window, p);
            let worst = frames.into_iter().fold(up, f64::max);
            let worst = worst.max(after(&mut window, p));
            // On a card, in the sidebar's middle.
            let card = Point::new(130.0, 420.0);
            let moved = Event::Mouse(CursorMoved { position: card });
            let _ = step_frame(&mut window, Some(moved), card);
            let _ = after(&mut window, card);
            let down = step_frame(&mut window, Some(Event::Mouse(ButtonPressed(Left))), card).0;
            let up = step_frame(&mut window, Some(Event::Mouse(ButtonReleased(Left))), card).0;
            let press = down.max(up).max(after(&mut window, card));
            settle(
                &mut window,
                mouse::Cursor::Available(pen),
                Duration::from_millis(200),
            );
            if round > 0 {
                strokes.push(worst);
                presses.push(press);
            }
        }
        println!(
            "{count} notes, longest frame after a stroke: {}",
            stats::felt(&strokes)
        );
        println!(
            "{count} notes, longest frame of a press:     {}",
            stats::felt(&presses)
        );
    }
}
