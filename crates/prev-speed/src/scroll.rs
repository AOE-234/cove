//! Trackpad scrolling through a whole PDF window, headless: the window's
//! real interface is built, given scroll events at 120 a second and drawn
//! (on the CPU renderer, which records what the GPU would be given), as
//! iced's event loop does it. Each frame is timed on the interface thread:
//! the events, the window's updates, rebuilding the interface (view and
//! layout) and drawing. Also counted: images newly handed to the GPU, and
//! "late" frames, in which part of the view is not yet sharp.
//!
//! Only public calls that exist in every build compared are used, so this
//! file also builds against older commits.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use iced::advanced::clipboard;
use iced::advanced::image::Id;
use iced::advanced::renderer::Headless;
use iced::futures::StreamExt;
use iced::futures::executor::block_on;
use iced::mouse;
use iced::widget::image::Handle;
use iced::{Event, Point, Size};
use iced_runtime::user_interface::{Cache, UserInterface};
use prev::pdf::layout::{self, Area};
use prev::pdf::viewer::{PdfMessage, PdfViewer};
use prev::pdf::window::{Message, PdfWindow};

/// A full-screen window on a 16-inch MacBook Pro, in points, at 2×.
pub(crate) const WINDOW: (f32, f32) = (1728.0, 1117.0);
pub(crate) const DEVICE_SCALE: f32 = 2.0;
pub(crate) const FRAME: Duration = Duration::from_micros(8_333);
const HZ: f32 = 120.0;

type Stream = iced::futures::stream::BoxStream<'static, iced_runtime::Action<Message>>;

/// Runs the window's tasks on their own thread, as iced's executor does,
/// and hands back what they produce as soon as it is ready.
struct Tasks {
    streams: iced::futures::channel::mpsc::UnboundedSender<Stream>,
    outputs: std::sync::mpsc::Receiver<Message>,
}

impl Tasks {
    fn new() -> Self {
        let (streams, incoming) = iced::futures::channel::mpsc::unbounded::<Stream>();
        let (sender, outputs) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut all = incoming.flatten_unordered(None);
            while let Some(action) = block_on(all.next()) {
                // GPU requests and the like are let go at once.
                if let iced_runtime::Action::Output(message) = action
                    && sender.send(message).is_err()
                {
                    return;
                }
            }
        });
        Self { streams, outputs }
    }
}

/// Per-frame scroll amounts, in points, down positive, for a scenario.
fn profile(name: &str, page_pitch: f32) -> Vec<f32> {
    // A swipe starts at `speed` points a second and, as macOS's momentum
    // does, slows exponentially.
    let mut frames = Vec::new();
    let swipe = |frames: &mut Vec<f32>, start: usize, speed: f32, decay: f32| {
        let mut speed = speed;
        let mut frame = start;
        while speed.abs() > 20.0 {
            if frames.len() <= frame {
                frames.resize(frame + 1, 0.0);
            }
            frames[frame] += speed / HZ;
            speed *= (-1.0 / (decay * HZ)).exp();
            frame += 1;
        }
    };
    match name {
        // Reading: a gentle swipe every 1.2 s for 8 s.
        "reading" => {
            for swipe_at in 0..7 {
                swipe(&mut frames, swipe_at * 144, 1400.0, 0.35);
            }
            frames.resize(8 * 120, 0.0);
        }
        // A fast flick through twenty pages: strong swipes every 0.45 s.
        "flick" => {
            let mut at = 0;
            loop {
                swipe(&mut frames, at, 9000.0, 0.5);
                let travelled: f32 = frames.iter().sum();
                if travelled > 20.0 * page_pitch - 4500.0 {
                    break;
                }
                at += 54;
            }
            frames.resize(frames.len() + 60, 0.0);
        }
        // Down, then straight back up.
        "reversal" => {
            swipe(&mut frames, 0, 6000.0, 0.4);
            swipe(&mut frames, 72, -6000.0, 0.4);
            frames.resize(frames.len() + 60, 0.0);
        }
        _ => panic!("no scenario {name}"),
    }
    frames
}

pub(crate) struct Window {
    pub(crate) window: PdfWindow,
    tasks: Tasks,
    pub(crate) renderer: iced::Renderer,
    cache: Option<Cache>,
}

impl Window {
    fn push(&mut self, task: iced::Task<Message>) {
        if let Some(stream) = iced_runtime::task::into_stream(task) {
            let _ = self.tasks.streams.unbounded_send(stream);
        }
    }

    pub(crate) fn apply(&mut self, messages: Vec<Message>) {
        for message in messages {
            let task = self.window.update(message);
            self.push(task);
        }
    }

    /// Hands the interface `events`; gives the messages it made.
    pub(crate) fn events(&mut self, events: &[Event], cursor: mouse::Cursor) -> Vec<Message> {
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(
            self.window.view(),
            Size::new(WINDOW.0, WINDOW.1),
            cache,
            &mut self.renderer,
        );
        let mut messages = Vec::new();
        let _ = ui.update(
            events,
            cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        messages
    }

    /// Builds the interface (view and layout) and, with `draw`, draws it.
    pub(crate) fn build_and_draw(
        &mut self,
        cursor: mouse::Cursor,
        draw: bool,
    ) -> (Duration, Duration) {
        let started = Instant::now();
        let cache = self.cache.take().unwrap_or_default();
        let mut ui = UserInterface::build(
            self.window.view(),
            Size::new(WINDOW.0, WINDOW.1),
            cache,
            &mut self.renderer,
        );
        let built = started.elapsed();
        let started = Instant::now();
        if draw {
            ui.draw(
                &mut self.renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                cursor,
            );
        }
        let drawn = started.elapsed();
        self.cache = Some(ui.into_cache());
        (built, drawn)
    }

    /// Whatever finished in the background, as the event loop hands it
    /// over between frames.
    pub(crate) fn arrived(&mut self) -> Vec<Message> {
        self.tasks.outputs.try_iter().collect()
    }
}

/// What the canvas draws for `view`, as `canvas.rs` chooses it, with each
/// image's id and bytes; and the share of the view's tiles not yet sharp.
fn drawn(viewer: &PdfViewer) -> (Vec<(Id, u64)>, usize, usize, bool) {
    // The scroller also sends UserViewChanged and CanvasView. Read the
    // accepted offset, snapped to points as in Area::drawn, after delivery.
    let view = &Area {
        x: viewer.view.x.round(),
        y: viewer.view.y.round(),
        ..viewer.view
    };
    let bytes = |handle: &Handle| match handle {
        Handle::Rgba { width, height, .. } => u64::from(*width) * u64::from(*height) * 4,
        _ => 0,
    };
    let mut images = Vec::new();
    let (mut missing, mut total) = (0, 0);
    let mut empty_page = false;
    for page in viewer.layout.visible_pages(view) {
        let Some(area) = viewer.layout.page_area(page) else {
            continue;
        };
        let tiles: Vec<_> = layout::visible_tiles(&area, view, viewer.device_scale)
            .into_iter()
            .map(|tile| viewer.tile(&viewer.tile_key(page, &tile)))
            .collect();
        let before = images.len();
        let has_tiles = !tiles.is_empty();
        total += tiles.len();
        missing += tiles.iter().filter(|tile| tile.is_none()).count();
        if tiles.iter().any(Option::is_none) {
            if let Some(preview) = viewer.page_preview(page) {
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
                if rect.intersects(view) {
                    images.push((handle.id(), bytes(handle)));
                }
            }
        }
        for handle in tiles.into_iter().flatten() {
            images.push((handle.id(), bytes(handle)));
        }
        empty_page |= has_tiles && images.len() == before;
    }
    (images, missing, total, empty_page)
}

#[derive(Default)]
pub(crate) struct Frames {
    events: Vec<f64>,
    update: Vec<f64>,
    view: Vec<f64>,
    draw: Vec<f64>,
    pub(crate) total: Vec<f64>,
    gpu_mb: Vec<f64>,
    pub(crate) late: usize,
    /// Longest run of late frames, in frames.
    late_run: usize,
    worst_missing: f64,
    pub(crate) empty_frames: usize,
    travel: f32,
    horizontal: f32,
    peak_zoom: f32,
}

fn percentile(values: &[f64], share: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

pub(crate) fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// Runs `steps` of scrolling, a frame each 8.3 ms in real time.
mod pacing;

fn scroll(window: &mut Window, steps: &[f32], cursor: mouse::Cursor) -> Frames {
    drive(window, steps, cursor, |_, dy| mouse::ScrollDelta::Pixels {
        x: 0.0,
        y: -dy,
    })
}

pub(crate) fn drive(
    window: &mut Window,
    steps: &[f32],
    cursor: mouse::Cursor,
    delta: impl Fn(usize, f32) -> mouse::ScrollDelta,
) -> Frames {
    let mut last_x = window.window.viewer().map(|v| v.view.x);
    let mut replay = pacing::Replay::from_env();
    let mut frames = Frames::default();
    let mut last_y = window.window.viewer().map(|v| v.view.y);
    let mut previous: HashSet<Id> = HashSet::new();
    let mut run = 0;
    let started = Instant::now();
    for (index, &dy) in steps.iter().enumerate() {
        let deadline = started + FRAME * (index as u32 + 1);
        let frame_started = Instant::now();
        // Results that came in since the last frame.
        let begun = Instant::now();
        let arrived = window.arrived();
        let had_arrivals = !arrived.is_empty();
        window.apply(arrived);
        let mut update = begun.elapsed();
        let mut view = Duration::ZERO;
        if had_arrivals {
            let (built, _) = window.build_and_draw(cursor, false);
            view += built;
        }
        // The scroll event, as the trackpad sends it.
        let begun = Instant::now();
        let mut events_time = Duration::ZERO;
        if dy != 0.0 {
            let event = Event::Mouse(mouse::Event::WheelScrolled {
                delta: delta(index, dy),
            });
            let events = std::slice::from_ref(&event);
            let inputs = replay.as_mut().map(|input| input.events(dy, cursor));
            let events = inputs.as_deref().unwrap_or(events);
            let messages = window.events(events, cursor);
            events_time += begun.elapsed();
            if !messages.is_empty() {
                let begun = Instant::now();
                window.apply(messages);
                update += begun.elapsed();
                let (built, _) = window.build_and_draw(cursor, false);
                view += built;
            }
        }
        // The redraw: the canvas reports where it is now, then draws.
        let begun = Instant::now();
        let redraw = Event::Window(iced::window::Event::RedrawRequested(Instant::now()));
        let reported = window.events(&[redraw], cursor);
        events_time += begun.elapsed();
        let (built, drew) = window.build_and_draw(cursor, true);
        view += built;
        // What the reports ask for runs straight after the frame.
        let begun = Instant::now();
        window.apply(reported);
        update += begun.elapsed();
        let total = frame_started.elapsed();
        frames.events.push(ms(events_time));
        frames.update.push(ms(update));
        frames.view.push(ms(view));
        frames.draw.push(ms(drew));
        frames.total.push(ms(total));
        if let Some(viewer) = window.window.viewer() {
            let (images, missing, total, empty_page) = drawn(viewer);
            frames.peak_zoom = frames.peak_zoom.max(viewer.layout.zoom);
            if let Some(x) = last_x.replace(viewer.view.x) {
                frames.horizontal += (viewer.view.x - x).abs();
            }
            frames.empty_frames += usize::from(empty_page);
            if let Some(y) = last_y.replace(viewer.view.y) {
                frames.travel += (viewer.view.y - y).abs();
            }
            let new: u64 = images
                .iter()
                .filter(|(id, _)| !previous.contains(id))
                .map(|(_, bytes)| *bytes)
                .sum();
            previous = images.iter().map(|(id, _)| *id).collect();
            frames.gpu_mb.push(new as f64 / 1e6);
            if std::env::var_os("PREV_SPEED_DEBUG").is_some() && index % 30 == 0 {
                let pages = viewer.layout.visible_pages(&viewer.view);
                let with_display = pages
                    .iter()
                    .filter(|page| {
                        viewer.page_tiles_ready(**page) || viewer.page_preview(**page).is_some()
                    })
                    .count();
                eprintln!(
                    "frame {index}: view y {:.0}, pages {pages:?}, with preview or tiles {with_display}, tiles missing {missing}/{total}, arrived {}, request to arrival of the last 20: {:?} ms",
                    viewer.view.y,
                    viewer.tile_latencies.len(),
                    viewer
                        .tile_latencies
                        .iter()
                        .rev()
                        .take(20)
                        .map(|d| d.as_millis())
                        .collect::<Vec<_>>()
                );
            }
            if missing > 0 {
                frames.late += 1;
                run += 1;
                frames.late_run = frames.late_run.max(run);
                frames.worst_missing = frames
                    .worst_missing
                    .max(missing as f64 / total.max(1) as f64);
            } else {
                run = 0;
            }
        }
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_micros(200));
        }
    }
    frames
}

fn report(label: &str, frames: &Frames) {
    let count = frames.total.len();
    assert!(frames.travel > 0.0, "scroll never moved the viewer");
    println!(
        "  {label:12} frame median {:.2} ms, p99 {:.2}, worst {:.1} (events {:.2}/{:.1}, update {:.2}/{:.1}, view+layout {:.2}/{:.1}, draw {:.2}/{:.1}: median/worst); over 8.3 ms: {}",
        percentile(&frames.total, 0.5),
        percentile(&frames.total, 0.99),
        percentile(&frames.total, 1.0),
        percentile(&frames.events, 0.5),
        percentile(&frames.events, 1.0),
        percentile(&frames.update, 0.5),
        percentile(&frames.update, 1.0),
        percentile(&frames.view, 0.5),
        percentile(&frames.view, 1.0),
        percentile(&frames.draw, 0.5),
        percentile(&frames.draw, 1.0),
        frames.total.iter().filter(|total| **total > 8.33).count(),
    );
    println!(
        "  {:12} new to the GPU per frame: median {:.1} MB, p99 {:.1}, worst {:.1}; late frames {} of {count} ({:.0} ms), longest run {:.0} ms, worst {:.0}% of the view's tiles missing",
        "",
        percentile(&frames.gpu_mb, 0.5),
        percentile(&frames.gpu_mb, 0.99),
        percentile(&frames.gpu_mb, 1.0),
        frames.late,
        frames.late as f64 * 8.333,
        frames.late_run as f64 * 8.333,
        frames.worst_missing * 100.0,
    );
    println!(
        "               actual travel {:.0} pt, frames with a visible page lacking any image: {}",
        frames.travel, frames.empty_frames
    );
}

/// Opens `path` in a window, settled at Fit Width, ready to scroll.
pub(crate) fn open(path: &Path, cursor: mouse::Cursor) -> Window {
    let renderer = block_on(iced::Renderer::new(
        prev::ui::font::TEXT,
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("a CPU renderer");
    open_with_renderer(path, cursor, renderer)
}

pub(crate) fn open_with_renderer(
    path: &Path,
    cursor: mouse::Cursor,
    renderer: iced::Renderer,
) -> Window {
    let (window, task) = PdfWindow::open(path.to_owned());
    let mut window = Window {
        window,
        tasks: Tasks::new(),
        renderer,
        cache: None,
    };
    window.push(task);
    // Open, at the screen's scale, and drawn until settled.
    let deadline = Instant::now() + Duration::from_secs(20);
    while window.window.viewer().is_none() && Instant::now() < deadline {
        if let Ok(message) = window.tasks.outputs.recv_timeout(Duration::from_millis(50)) {
            window.apply(vec![message]);
        }
    }
    let task = window.window.set_device_scale(DEVICE_SCALE);
    window.push(task);
    settle(&mut window, cursor, Duration::from_millis(600));
    window
}

/// Draws frames with no scrolling for `time`, letting work finish.
pub(crate) fn settle(window: &mut Window, cursor: mouse::Cursor, time: Duration) {
    let still = vec![0.0; (time.as_secs_f32() * HZ) as usize];
    let _ = scroll(window, &still, cursor);
}

pub fn run(dir: &Path, only: Option<&str>) {
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0 + 20.0));
    for (name, file) in [("typed", "packet-300.pdf"), ("scanned", "scans-20.pdf")] {
        for scenario in ["reading", "flick", "reversal"] {
            if only.is_some_and(|only| only != scenario && only != name) {
                continue;
            }
            let mut window = open(&dir.join(file), cursor);
            let pitch = window.window.viewer().map_or(2300.0, |viewer| {
                viewer.layout.content.height / viewer.page_count().max(1) as f32
            });
            let steps = profile(scenario, pitch);
            println!(
                "{name} PDF, {scenario}: {} frames, {:.0} points ({:.1} pages)",
                steps.len(),
                steps.iter().sum::<f32>(),
                steps.iter().sum::<f32>() / pitch
            );
            let first = scroll(&mut window, &steps, cursor);
            report("first pass", &first);
            // Back to the top and the same again over pages already drawn.
            let back: f32 = -steps.iter().sum::<f32>();
            let _ = scroll(&mut window, &[back], cursor);
            settle(&mut window, cursor, Duration::from_millis(600));
            let second = scroll(&mut window, &steps, cursor);
            report("second pass", &second);
        }
    }
}

/// Press with no preceding move. Replay a 360-point drag and let the
/// widget coast, timing input, view updates, layout and headless drawing.
pub fn hand(dir: &Path) {
    use iced::keyboard::{Event::ModifiersChanged, Modifiers};
    use mouse::{Button::Left, Event::*};
    let mut point = Point::new(800., 800.);
    let mut window = open(&dir.join("packet-300.pdf"), mouse::Cursor::Unavailable);
    let send = |window: &mut Window, event, point| {
        let messages = window.events(&[event], mouse::Cursor::Available(point));
        window.apply(messages);
    };
    send(
        &mut window,
        Event::Keyboard(ModifiersChanged(Modifiers::COMMAND)),
        point,
    );
    send(&mut window, Event::Mouse(ButtonPressed(Left)), point);
    let y = |window: &Window| window.window.viewer().unwrap().view.y;
    let start = y(&window);
    let mut samples = Vec::new();
    let mut at_release = 0.;
    let mut previous = start;
    for frame in 1..=300 {
        let tick = Instant::now();
        let arrived = window.arrived();
        window.apply(arrived);
        if frame <= 120 {
            point.y -= 3.;
            send(
                &mut window,
                Event::Mouse(CursorMoved { position: point }),
                point,
            );
        } else if frame == 121 {
            at_release = y(&window);
            send(&mut window, Event::Mouse(ButtonReleased(Left)), point);
        }
        send(
            &mut window,
            Event::Window(iced::window::Event::RedrawRequested(tick)),
            point,
        );
        window.build_and_draw(mouse::Cursor::Available(point), true);
        samples.push(ms(tick.elapsed()));
        if frame <= 120 {
            assert!(
                (y(&window) - start - 3. * frame as f32).abs() < 0.01,
                "pointer mismatch at {frame}"
            );
        } else {
            assert!(y(&window) >= previous);
        }
        if frame == 300 {
            assert_eq!(y(&window), previous);
        }
        previous = y(&window);
        std::thread::sleep(FRAME.saturating_sub(tick.elapsed()));
    }
    assert!(previous > at_release);
    println!(
        "Command-drag: {} pt, glide {:.1} pt, {}",
        at_release - start,
        previous - at_release,
        timings(&samples)
    );
}

pub mod memory;

pub(crate) fn timings(samples: &[f64]) -> String {
    format!(
        "p50/p95/p99/max {:.3}/{:.3}/{:.3}/{:.3} ms, over 8.33 ms {}/{}",
        percentile(samples, 0.50),
        percentile(samples, 0.95),
        percentile(samples, 0.99),
        percentile(samples, 1.0),
        samples.iter().filter(|&&ms| ms > 8.33).count(),
        samples.len()
    )
}

/// Real wheel events through the full headless window. Late means missing
/// at least one sharp tile. Blank means a visible page had no image at all.
pub fn deep_zoom(dir: &Path) {
    use iced::keyboard::{Event::ModifiersChanged, Modifiers};
    use prev::pdf::viewer::Zoom;
    let cursor = mouse::Cursor::Available(Point::new(WINDOW.0 / 2.0, WINDOW.1 / 2.0 + 20.0));
    for file in ["packet-300.pdf", "scans-20.pdf"] {
        let report = |name: &str, f: Frames| {
            println!(
                "{file} {name}: {}, late {}, blank {}, travel {:.0}×{:.0} pt, peak {:.1}%",
                timings(&f.total),
                f.late,
                f.empty_frames,
                f.horizontal,
                f.travel,
                100.0 * f.peak_zoom
            );
        };
        let mut window = open(&dir.join(file), cursor);
        let set_zoom = |window: &mut Window, zoom| {
            window.apply(vec![Message::Viewer(PdfMessage::Zoom(Zoom::To(zoom)))]);
            settle(window, cursor, Duration::from_millis(600));
            let viewer = window.window.viewer().unwrap();
            assert!((viewer.layout.zoom - zoom).abs() < 0.01);
            let pages = viewer.page_count();
            let ready = (0..pages)
                .filter(|&p| viewer.page_preview(p).is_some())
                .count();
            let mut pictures = prev::memory_budget::Inventory::default();
            prev::memory_budget::Cache::inventory(viewer, &mut pictures, true);
            println!(
                "{file} at {:.0}% after 600 ms: whole pages {ready}/{pages}, viewer CPU pictures {} bytes",
                zoom * 100.0,
                pictures.cpu()
            );
        };
        for zoom in [4.0, 6.0] {
            set_zoom(&mut window, zoom);
            let pan = drive(&mut window, &[24.0; 360], cursor, |i, dy| {
                mouse::ScrollDelta::Pixels {
                    x: if (i + 30) % 120 < 60 { -20.0 } else { 20.0 },
                    y: -dy,
                }
            });
            assert!(pan.travel > 1000.0 && pan.horizontal > 1000.0);
            report(&format!("pan {}%", zoom * 100.0), pan);
        }
        set_zoom(&mut window, 4.0);
        let command = |window: &mut Window, modifiers| {
            let messages = window.events(&[Event::Keyboard(ModifiersChanged(modifiers))], cursor);
            window.apply(messages);
        };
        command(&mut window, Modifiers::COMMAND);
        let wheel = drive(&mut window, &[1.0; 240], cursor, |i, _| {
            mouse::ScrollDelta::Lines {
                x: 0.0,
                y: if i % 8 < 4 { 1.0 } else { -1.0 },
            }
        });
        assert!(wheel.peak_zoom > 5.8 && wheel.peak_zoom < 6.0);
        report("Command-wheel", wheel);
        command(&mut window, Modifiers::empty());
        settle(&mut window, cursor, Duration::from_millis(600));
        // Accelerate from a fraction of a view to a whole view per tick,
        // reversing often enough to keep even the short scan moving.
        let jumps: Vec<_> = (0..360)
            .map(|i| {
                let step = (i % 60 + 1) as f32;
                if i % 120 < 60 {
                    18.0 * step
                } else {
                    -18.0 * step
                }
            })
            .collect();
        let jump = scroll(&mut window, &jumps, cursor);
        assert!(jump.travel > 100_000.0);
        report("accelerated", jump);
    }
}
