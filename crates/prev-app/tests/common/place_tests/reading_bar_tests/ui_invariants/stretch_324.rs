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
    let x0 = ((area.x * 2.) as i32 + 8).max(0) as usize;
    let x1 =
        (((area.x + area.width) * 2.) as i32 - 24).clamp(x0 as i32, rest.width() as i32) as usize;
    let y0 = ((area.y * 2.) as i32).max(0) as usize;
    let y1 = (((area.y + area.height) * 2.) as i32).clamp(y0 as i32, rest.height() as i32) as usize;
    let h = y1.saturating_sub(y0);
    if h == 0 || x1 <= x0 {
        return 0;
    }

    let stride = rest.width() as usize * 4;
    let raw_r = rest.as_raw();
    let raw_n = now.as_raw();

    // Stage 1: build 4-band RGB row signatures in one linear pass so we can
    // scan all 361 shifts (-180..=180) in <1 ms instead of 138M get_pixel calls.
    let cols = x1 - x0;
    let row_sigs = |raw: &[u8]| -> Vec<[u32; 12]> {
        let mut sigs = vec![[0u32; 12]; h];
        for (ri, sig) in sigs.iter_mut().enumerate() {
            let row = &raw[(y0 + ri) * stride..];
            let mut x = x0;
            while x < x1 {
                let band = ((x - x0) * 4 / cols).min(3) * 3;
                let off = x * 4;
                sig[band] += u32::from(row[off]);
                sig[band + 1] += u32::from(row[off + 1]);
                sig[band + 2] += u32::from(row[off + 2]);
                x += 5;
            }
        }
        sigs
    };
    let sig_r = row_sigs(raw_r);
    let sig_n = row_sigs(raw_n);

    let mut ranked: Vec<(u64, i32)> = (-180..=180)
        .map(|dy| {
            let start = dy.max(0) as usize;
            let end = (h as i32 + dy).min(h as i32).max(start as i32) as usize;
            let (mut sum, mut n) = (0u64, 0u64);
            let mut y = start;
            while y < end {
                let a = &sig_r[(y as i32 - dy) as usize];
                let b = &sig_n[y];
                for c in 0..12 {
                    sum += u64::from(a[c].abs_diff(b[c]));
                }
                n += 1;
                y += 2;
            }
            (sum * 1000 / n.max(1), dy)
        })
        .collect();
    ranked.sort_unstable_by_key(|&(c, dy)| (c, dy.abs()));

    // Stage 2: exact raw-slice pixel cost over 0, the top 16 signature shifts,
    // and +/-2 px around the top 4 signature shifts so exactness never drifts.
    let mut candidates = Vec::with_capacity(40);
    candidates.push(0i32);
    for &(_, dy) in ranked.iter().take(16) {
        candidates.push(dy);
    }
    for &(_, dy) in ranked.iter().take(4) {
        for d in (dy - 2).max(-180)..=(dy + 2).min(180) {
            candidates.push(d);
        }
    }
    candidates.sort_unstable();
    candidates.dedup();

    let exact_cost = |dy: i32| -> u64 {
        let start = (y0 as i32).max(y0 as i32 + dy) as usize;
        let end = (y1 as i32).min(y1 as i32 + dy).max(start as i32) as usize;
        let (mut sum, mut n) = (0u64, 0u64);
        let mut y = start;
        while y < end {
            let row_a = &raw_r[((y as i32 - dy) as usize) * stride..];
            let row_b = &raw_n[y * stride..];
            let mut x = x0;
            while x < x1 {
                let off = x * 4;
                sum += u64::from(row_a[off].abs_diff(row_b[off]))
                    + u64::from(row_a[off + 1].abs_diff(row_b[off + 1]))
                    + u64::from(row_a[off + 2].abs_diff(row_b[off + 2]));
                n += 1;
                x += 5;
            }
            y += 2;
        }
        sum * 1000 / n.max(1)
    };

    let best = candidates
        .into_iter()
        .min_by_key(|&dy| (exact_cost(dy), dy.abs()))
        .unwrap();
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
    Layout {
        name: "pdf-window",
        pdf: true,
        build: || fixture(1100.),
    },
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
    Layout {
        name: "pdf-narrow-420",
        pdf: true,
        build: || fixture(420.),
    },
    Layout {
        name: "markdown-window",
        pdf: false,
        build: || long_markdown(1100.),
    },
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
    Layout {
        name: "markdown-narrow-420",
        pdf: false,
        build: || long_markdown(420.),
    },
    Layout {
        name: "settings-general",
        pdf: false,
        build: || open_settings_tab(start_app(960., false), settings_view::SettingsTab::General),
    },
];

/// 9 pt a frame, as fingers move, and a slow 1 pt a frame.
const QUICK: [f32; 8] = [9.; 8];
const SLOW: [f32; 30] = [1.; 30];

fn check_fingers_stretch_layout(layout: &Layout) {
    load_ui_fonts();
    let out = std::env::var_os("PREV_STRETCH_PICTURES").map(std::path::PathBuf::from);
    let mut failures = Vec::new();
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
                held.save(out.join(format!("{}-{end}-held.png", layout.name)))
                    .unwrap();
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
                mid.save(out.join(format!("{}-{end}-springing.png", layout.name)))
                    .unwrap();
            }
            if let Some(mid) = mid {
                let back = shift(&rest, &mid, bounds);
                if !(back * moved.signum() >= 0 && back.abs() < moved.abs()) {
                    failures.push(format!(
                        "{name}: springing back showed {back} after {moved}"
                    ));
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
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

macro_rules! stretch_layout_test {
    ($name:ident, $idx:expr) => {
        #[test]
        fn $name() {
            check_fingers_stretch_layout(&LAYOUTS[$idx]);
        }
    };
}

stretch_layout_test!(ui_invariant_324_fingers_stretch_pdf_window, 0);
stretch_layout_test!(ui_invariant_324_fingers_stretch_pdf_full_screen, 1);
stretch_layout_test!(ui_invariant_324_fingers_stretch_pdf_narrow_420, 2);
stretch_layout_test!(ui_invariant_324_fingers_stretch_markdown_window, 3);
stretch_layout_test!(ui_invariant_324_fingers_stretch_markdown_full_screen, 4);
stretch_layout_test!(ui_invariant_324_fingers_stretch_markdown_narrow_420, 5);
stretch_layout_test!(ui_invariant_324_fingers_stretch_settings_general, 6);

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
                rest.save(out.join(format!("{}-rest.png", layout.name)))
                    .unwrap();
                picture(&mut stage)
                    .save(out.join(format!("{}-now.png", layout.name)))
                    .unwrap();
            }
            assert_eq!(shift(&rest, &picture(&mut stage), bounds), 0, "{name}");
            assert!(
                !wants.iter().any(|w| *w),
                "{name}: asked for frames {wants:?}"
            );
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
    assert_eq!(
        content(&mut stage.app).2.y,
        0.,
        "unwinding the stretch scrolled"
    );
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
    assert_eq!(
        turned,
        vec![page],
        "rotated {turned:?}, page in view {page}"
    );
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
