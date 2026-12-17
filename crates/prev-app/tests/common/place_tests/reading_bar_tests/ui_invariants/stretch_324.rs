//! Trackpad scrolling past the top or bottom of a PDF, a Markdown
//! file and the Settings sheet stretches a little and springs back. A
//! wheel stops cleanly, Reduced Motion turns the stretch off, and the
//! scroll offset (and with it the PDF page in view) never moves.

use super::motion::Stage;
use super::*;
use winit::platform::scroll_touch::{Touch, set_touch};

/// The content's vertical scroller: the tallest one.
pub(super) fn content(app: &mut App) -> (Rectangle, Rectangle, Vector) {
    app.scrollers()
        .into_iter()
        .filter(|(b, c, _)| c.height > b.height + 60.)
        .max_by(|a, b| a.0.area().total_cmp(&b.0.area()))
        .expect("a scrolling document")
}

/// Draws at the stage's own clock, so a picture never moves the spring.
pub(super) fn picture(stage: &mut Stage) -> ::image::RgbaImage {
    let clock = stage.clock();
    let theme = cove_theme(false);
    let app = &mut stage.app;
    app.prev.theme = theme.clone();
    let height = app.size.height;
    let (w, h, rgba) = app.probe(|p| {
        p.redraw(clock, &theme, theme.palette().text);
        p.render_rgba(&theme, height)
    });
    ::image::RgbaImage::from_raw(w, h, rgba).unwrap()
}

/// How far, in points, the picture inside `area` moved down (positive) or
/// up (negative) against `rest`: the shift that matches best, the
/// smallest of equals, so a plain page counts as unmoved.
pub(super) fn shift(rest: &::image::RgbaImage, now: &::image::RgbaImage, area: Rectangle) -> i32 {
    let (x0, x1) = ((area.x * 2.) as i32 + 8, ((area.x + area.width) * 2.) as i32 - 24);
    let (y0, y1) = ((area.y * 2.) as i32, ((area.y + area.height) * 2.) as i32);
    let cost = |dy: i32| -> u64 {
        let rows = (y0.max(y0 + dy)..y1.min(y1 + dy)).step_by(2);
        let (mut sum, mut n) = (0u64, 0u64);
        for y in rows {
            for x in (x0..x1).step_by(5) {
                let a = rest.get_pixel(x as u32, (y - dy) as u32).0;
                let b = now.get_pixel(x as u32, y as u32).0;
                sum += (0..3).map(|c| u64::from(a[c].abs_diff(b[c]))).sum::<u64>();
                n += 1;
            }
        }
        sum * 1000 / n.max(1)
    };
    let best = (-180..=180).min_by_key(|dy: &i32| (cost(*dy), dy.abs())).unwrap();
    best / 2
}

pub(super) fn push(stage: &mut Stage, at: iced::Point, touch: Touch, steps: &[f32]) -> Vec<bool> {
    stage.app.pointer = mouse::Cursor::Available(at);
    set_touch(touch);
    steps
        .iter()
        .map(|y| {
            stage
                .frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels { x: 0., y: *y },
                })])
                .1
        })
        .collect()
}

pub(super) fn lift(stage: &mut Stage) {
    set_touch(Touch::Lifted);
    let _ = stage.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y: 0. },
    })]);
}

fn pdf_page(app: &App) -> Option<usize> {
    let viewer = app.viewer();
    viewer.layout.current_page(&viewer.view)
}

/// The Markdown sample, long enough to scroll in every layout.
fn long_markdown(width: f32) -> App {
    let mut app = App::open_with(
        "Long notes.md",
        |path| std::fs::write(path, SAMPLE_MD.repeat(6)).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

struct Layout {
    name: &'static str,
    pdf: bool,
    build: fn() -> App,
}

const LAYOUTS: [Layout; 7] = [
    Layout { name: "pdf-window", pdf: true, build: || fixture(1100.) },
    Layout {
        name: "pdf-full-screen",
        pdf: true,
        build: || {
            let mut app = fixture(1512.);
            app.full_screen(true);
            finish(&mut app);
            app
        },
    },
    Layout { name: "pdf-narrow-420", pdf: true, build: || fixture(420.) },
    Layout { name: "markdown-window", pdf: false, build: || long_markdown(1100.) },
    Layout {
        name: "markdown-full-screen",
        pdf: false,
        build: || {
            let mut app = long_markdown(1512.);
            app.full_screen(true);
            finish(&mut app);
            app
        },
    },
    Layout { name: "markdown-narrow-420", pdf: false, build: || long_markdown(420.) },
    Layout {
        name: "settings-general",
        pdf: false,
        build: || open_settings_tab(start_app(960., false), settings_view::SettingsTab::General),
    },
];

/// 9 pt a frame, as fingers move, and a slow 1 pt a frame.
const QUICK: [f32; 8] = [9.; 8];
const SLOW: [f32; 30] = [1.; 30];

#[test]
fn ui_invariant_324_fingers_stretch_at_both_ends_and_spring_back_without_moving_the_offset() {
    load_ui_fonts();
    let out = std::env::var_os("PREV_STRETCH_PICTURES").map(std::path::PathBuf::from);
    let mut failures = Vec::new();
    for layout in &LAYOUTS {
        let mut stage = Stage::new((layout.build)(), true);
        let (bounds, _, start) = content(&mut stage.app);
        let at = bounds.center();
        for (end, sign) in [("top", 1.), ("bottom", -1.)] {
            if end == "bottom" {
                let _ = push(&mut stage, at, Touch::Wheel, &[-40_000.]);
                stage.rest();
            }
            let offset = content(&mut stage.app).2;
            let page = layout.pdf.then(|| pdf_page(&stage.app));
            let rest = picture(&mut stage);
            for (speed, steps) in [("quick", &QUICK[..]), ("slow", &SLOW[..])] {
                let steps: Vec<f32> = steps.iter().map(|s| s * sign).collect();
                let wants = push(&mut stage, at, Touch::Fingers, &steps);
                let held = picture(&mut stage);
                let moved = shift(&rest, &held, bounds);
                let pulled: f32 = steps.iter().sum::<f32>().abs();
                let name = format!("{} {end} {speed}", layout.name);
                if let Some(out) = &out
                    && speed == "quick"
                {
                    held.save(out.join(format!("{}-{end}-held.png", layout.name))).unwrap();
                }
                // Less than the fingers moved, but plainly visible; the
                // picture moves away from the end being pulled.
                if !(moved as f32 * sign >= pulled * 0.3 && moved as f32 * sign <= pulled * 0.6) {
                    failures.push(format!("{name}: picture moved {moved} pt for {pulled} pt"));
                }
                if !wants.iter().all(|w| *w) {
                    failures.push(format!("{name}: a held stretch stopped asking for frames"));
                }
                if content(&mut stage.app).2 != offset
                    || layout.pdf && Some(pdf_page(&stage.app)) != page
                {
                    failures.push(format!("{name}: the scroll offset or page in view moved"));
                }
                lift(&mut stage);
                let mut frames = 1;
                let mut mid = None;
                while stage.frame(vec![]).1 {
                    frames += 1;
                    if frames == 6 {
                        mid = Some(picture(&mut stage));
                    }
                    assert!(frames < 200, "{name}: never came to rest");
                }
                if let (Some(out), Some(mid)) = (&out, &mid)
                    && speed == "quick"
                {
                    mid.save(out.join(format!("{}-{end}-springing.png", layout.name))).unwrap();
                }
                if let Some(mid) = mid {
                    let back = shift(&rest, &mid, bounds);
                    if !(back * moved.signum() >= 0 && back.abs() < moved.abs()) {
                        failures.push(format!("{name}: springing back showed {back} after {moved}"));
                    }
                }
                // About half a second, counting the lift and the frame that stops.
                if !(20..=70).contains(&frames) {
                    failures.push(format!("{name}: back at rest after {frames} frames"));
                }
                let after = picture(&mut stage);
                if shift(&rest, &after, bounds) != 0 || content(&mut stage.app).2 != offset {
                    failures.push(format!("{name}: did not come back to where it was"));
                }
            }
        }
        let _ = start;
        set_touch(Touch::Wheel);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn ui_invariant_324_wheels_and_reduced_motion_stop_cleanly_at_the_ends() {
    load_ui_fonts();
    for layout in [&LAYOUTS[0], &LAYOUTS[3], &LAYOUTS[6]] {
        for (touch, reduced) in [(Touch::Wheel, false), (Touch::Fingers, true)] {
            let mut stage = Stage::new((layout.build)(), !reduced);
            ui::motion::set_reduced(reduced);
            let (bounds, _, offset) = content(&mut stage.app);
            let rest = picture(&mut stage);
            let wants = push(&mut stage, bounds.center(), touch, &QUICK);
            let name = format!("{} {touch:?} reduced={reduced}", layout.name);
            if let Some(out) = std::env::var_os("PREV_STRETCH_DEBUG") {
                let out = std::path::PathBuf::from(out);
                rest.save(out.join(format!("{}-rest.png", layout.name))).unwrap();
                picture(&mut stage).save(out.join(format!("{}-now.png", layout.name))).unwrap();
            }
            assert_eq!(shift(&rest, &picture(&mut stage), bounds), 0, "{name}");
            assert!(!wants.iter().any(|w| *w), "{name}: asked for frames {wants:?}");
            assert_eq!(content(&mut stage.app).2, offset, "{name}");
            lift(&mut stage);
            assert!(!stage.frame(vec![]).1, "{name}: kept moving after the lift");
            set_touch(Touch::Wheel);
        }
    }
}

/// Away from the ends fingers and wheel scroll exactly as before, so the
/// stretch changes no scrolling speed, and moving back out of a stretch
/// first undoes it before the document scrolls.
#[test]
fn ui_invariant_324_scrolling_speed_is_unchanged_and_a_stretch_unwinds_first() {
    load_ui_fonts();
    let mut offsets = Vec::new();
    for touch in [Touch::Wheel, Touch::Fingers] {
        let mut stage = Stage::new(fixture(1100.), true);
        let (bounds, _, _) = content(&mut stage.app);
        let _ = push(&mut stage, bounds.center(), touch, &[-9.; 40]);
        let _ = push(&mut stage, bounds.center(), touch, &[4.; 10]);
        offsets.push(content(&mut stage.app).2);
        set_touch(Touch::Wheel);
    }
    assert_eq!(offsets[0], offsets[1]);
    assert_eq!(offsets[0].y, 9. * 40. - 4. * 10.);

    let mut stage = Stage::new(fixture(1100.), true);
    let (bounds, _, _) = content(&mut stage.app);
    let _ = push(&mut stage, bounds.center(), Touch::Fingers, &[9.; 6]);
    let _ = push(&mut stage, bounds.center(), Touch::Fingers, &[-9.; 6]);
    assert_eq!(content(&mut stage.app).2.y, 0., "unwinding the stretch scrolled");
    let _ = push(&mut stage, bounds.center(), Touch::Fingers, &[-9.; 2]);
    assert_eq!(content(&mut stage.app).2.y, 18.);
    set_touch(Touch::Wheel);
}

/// A trackpad fling that coasts into the top bounces once and comes back,
/// leaving the page in view and page commands where they were.
#[test]
fn ui_invariant_324_a_coasting_fling_bounces_once_and_page_commands_keep_their_page() {
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    let (bounds, _, _) = content(&mut stage.app);
    let at = bounds.center();
    let _ = push(&mut stage, at, Touch::Wheel, &[-600.]);
    stage.rest();
    let page = pdf_page(&stage.app);
    let _ = push(&mut stage, at, Touch::Fingers, &[30.; 4]);
    lift(&mut stage);
    let glide: Vec<f32> = (0..90).map(|i| 40. * 0.94_f32.powi(i)).collect();
    let wants = push(&mut stage, at, Touch::Coasting, &glide);
    assert_eq!(content(&mut stage.app).2.y, 0.);
    assert!(wants.iter().any(|w| *w), "the glide never bounced");
    lift(&mut stage);
    let frames = stage.frames_to_rest();
    assert!(frames < 60, "bounce lasted {frames} frames");
    assert_eq!((page, pdf_page(&stage.app)), (Some(0), Some(0)));
    set_touch(Touch::Wheel);
}

/// While the last page is stretched past the bottom, Rotate turns the
/// page in view, the last, and no other.
#[test]
fn ui_invariant_324_a_page_command_during_a_stretch_acts_on_the_page_in_view() {
    load_ui_fonts();
    let mut stage = Stage::new(fixture(1100.), true);
    let (bounds, _, _) = content(&mut stage.app);
    let at = bounds.center();
    let _ = push(&mut stage, at, Touch::Wheel, &[-40_000.]);
    stage.rest();
    let page = pdf_page(&stage.app).unwrap();
    let sizes = stage.app.page_sizes();
    let _ = push(&mut stage, at, Touch::Fingers, &[-9.; 8]);
    assert_eq!(pdf_page(&stage.app), Some(page));
    super::motion::rotate(&mut stage);
    let turned: Vec<usize> = (0..sizes.len())
        .filter(|i| stage.app.page_sizes()[*i] != sizes[*i])
        .collect();
    assert_eq!(turned, vec![page], "rotated {turned:?}, page in view {page}");
    set_touch(Touch::Wheel);
}

#[test]
fn macos_scroll_phases_name_fingers_their_glide_and_the_wheel() {
    use winit::platform::scroll_touch::from_phases;
    // NSEventPhase: Began 1, Changed 4, Ended 8, Cancelled 16, MayBegin 32.
    assert_eq!(from_phases(0, 0), Touch::Wheel);
    for phase in [1, 4, 32] {
        assert_eq!(from_phases(phase, 0), Touch::Fingers);
    }
    for phase in [8, 16] {
        assert_eq!(from_phases(phase, 0), Touch::Lifted);
    }
    assert_eq!(from_phases(0, 1), Touch::Coasting);
    assert_eq!(from_phases(0, 4), Touch::Coasting);
    assert_eq!(from_phases(0, 8), Touch::Lifted);
}
