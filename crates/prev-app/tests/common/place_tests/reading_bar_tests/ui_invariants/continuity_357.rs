//! "next time we need to have the same continuity and same good
//! spacing that the pdf viewer has", checked on the drawn bar.

use super::*;

/// A scrolled photo or drawing passes under the bar, so a line marks the
/// bar's edge, as on the other formats. At the top there is none.
#[test]
fn ui_invariant_357_photo_and_svg_bars_show_their_edge_once_scrolled() {
    for (name, mut app) in [("photo", photo_app(900.)), ("svg", svg_app(900.))] {
        for _ in 0..12 {
            app.shortcut(Action::ZoomIn);
        }
        finish(&mut app);
        let canvas = app.scroller().0;
        let wheel = |app: &mut App, y: f32| {
            app.pointer = mouse::Cursor::Available(canvas.center());
            app.mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0., y },
            });
            app.pointer = mouse::Cursor::Unavailable;
            let image = reading_image(app, false);
            // The last row of the bar against the paper just above it, in
            // an empty stretch right of the window buttons.
            image.get_pixel(190, 107) != image.get_pixel(190, 100)
        };
        assert!(!wheel(&mut app, 100_000.), "{name}: a line at the top");
        assert!(wheel(&mut app, -60.), "{name}: no line once scrolled");
        assert!(!wheel(&mut app, 60.), "{name}: the line stayed");
    }
}

/// In full screen the first symbol starts equally far from the screen's
/// edge on Start, PDF and Markdown.
#[test]
fn ui_invariant_357_full_screen_bars_start_at_one_place() {
    let first_ink = |mut app: App| {
        app.frame(0., Size::new(1512., 900.), true);
        app.settle(vec![]);
        app.pointer = mouse::Cursor::Unavailable;
        let image = reading_image(&mut app, false);
        let paper = *image.get_pixel(4, 54);
        // Low enough for the pale edge of Cove's own icon on Start.
        let start = (4..400)
            .find(|&x| (8..100).any(|y| pixel_diff(image.get_pixel(x, y).0, paper.0) > 20))
            .expect("a first symbol");
        start as f32 / 2.
    };
    let pdf = first_ink(fixture(1100.));
    for (name, app) in [
        ("Markdown", markdown_app(1100.)),
        ("Start", start_app(1100., true)),
    ] {
        let other = first_ink(app);
        assert!((other - pdf).abs() <= 1., "{name} {other}, PDF {pdf}");
    }
}
