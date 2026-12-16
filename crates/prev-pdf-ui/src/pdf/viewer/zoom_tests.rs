//! Pages that fit across the view stay centred while zooming; wider
//! pages zoom around the pointer (or centre for keyboard/buttons) with no jump.

use super::tests::navigation_pdf;
use super::*;

fn pointer(v: &PdfViewer) -> (f32, f32) {
    (v.view.width * 0.85, v.view.height * 0.3)
}

fn pinch(v: &mut PdfViewer, factor: f32, anchor: (f32, f32)) {
    let _ = v.update(PdfMessage::Zoom(Zoom::By { factor, anchor }));
}

fn row(v: &PdfViewer) -> (f32, f32) {
    let top = v.layout.page_area(0).unwrap().y;
    v.layout
        .pages
        .iter()
        .flatten()
        .filter(|a| a.y == top)
        .fold((f32::MAX, f32::MIN), |(l, r), a| {
            (l.min(a.x), r.max(a.right()))
        })
}

fn step_limit(v: &PdfViewer, factor: f32) -> f32 {
    let (l, r) = row(v);
    (factor - 1.0).abs() * (r - l) + 0.5
}

fn edges(v: &PdfViewer) -> (f32, f32) {
    let a = v.layout.page_area(0).unwrap();
    (a.x - v.view.x, a.right() - v.view.x)
}

fn off_centre(v: &PdfViewer) -> f32 {
    let (l, r) = row(v);
    (l + r) / 2.0 - v.view.x - (v.view.width - layout::BAR_RESERVE) / 2.0
}

fn under(v: &PdfViewer, page: usize, anchor: (f32, f32)) -> Point {
    v.layout
        .to_page(page, v.view.x + anchor.0, v.view.y + anchor.1)
        .unwrap()
}

fn fitted(mode: ViewMode) -> (tempfile::TempDir, PdfViewer) {
    let (dir, mut v) = navigation_pdf();
    if mode != ViewMode::Continuous {
        let _ = v.update(PdfMessage::SetMode(mode));
    }
    let _ = v.update(PdfMessage::Zoom(Zoom::FitPage));
    let _ = v.update(PdfMessage::Zoom(Zoom::To(v.layout.zoom * 0.6)));
    assert!(v.fits_across());
    (dir, v)
}

#[test]
fn fitted_pinch_stays_centred_and_transitions_smoothly_without_jump() {
    // 1. Stays centred while fitting across the view in all 3 modes.
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        let (_dir, mut v) = fitted(mode);
        let anchor = pointer(&v);
        let mut steps = 0;
        loop {
            pinch(&mut v, 1.01, anchor);
            if !v.fits_across() {
                break;
            }
            steps += 1;
            assert!(
                v.view.x == 0.0 && off_centre(&v).abs() <= 0.5,
                "{mode:?} step {steps}"
            );
        }
        assert!(steps > 5, "{mode:?}");
    }

    // 2. Leaving the centre has no jump and holds the crossing point under the pointer.
    for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
        let (_dir, mut v) = fitted(mode);
        let anchor = pointer(&v);
        let (mut last, mut filled) = (edges(&v), None);
        for step in 0..800 {
            let was_fitted = v.fits_across();
            pinch(&mut v, 1.002, anchor);
            let now = edges(&v);
            let moved = (now.0 - last.0).abs().max((now.1 - last.1).abs());
            assert!(
                moved <= step_limit(&v, 1.002),
                "{mode:?} step {step}: {moved}"
            );
            last = now;
            if was_fitted && !v.fits_across() {
                filled = v
                    .layout
                    .anchor_nearest(v.view.x + anchor.0, v.view.y + anchor.1);
            }
        }
        let (page, filled) = filled.expect("passed view width");
        assert_eq!(page, usize::from(mode == ViewMode::TwoPages));
        assert!(v.layout.content.width > v.view.width * 1.5);
        let scale = layout::points_to_pixels(v.layout.zoom);
        assert!(
            (under(&v, page, anchor).x - filled.x).abs() * scale <= 1.0,
            "{mode:?}"
        );

        // 3. One large step lands where 150 small steps do.
        let (_d1, mut small) = fitted(mode);
        let (_d2, mut large) = fitted(mode);
        let a = pointer(&small);
        let start = small.layout.zoom;
        for _ in 0..150 {
            pinch(&mut small, 1.01, a);
        }
        assert!(!small.fits_across());
        pinch(&mut large, small.layout.zoom / start, a);
        assert!((large.layout.zoom - small.layout.zoom).abs() < 1e-3);
        assert!(
            (large.view.x - small.view.x).abs() <= 1.0
                && (large.view.y - small.view.y).abs() <= 1.0,
            "{mode:?}"
        );

        // 4. Zooming back out from the right edge slides smoothly to centre.
        let (_d3, mut out) = fitted(mode);
        let _ = out.update(PdfMessage::Zoom(Zoom::To(out.layout.zoom * 4.0)));
        let _ = out.update(PdfMessage::ScrollBy {
            dx: 10_000.0,
            dy: 0.0,
        });
        assert!(out.view.x > 100.0);
        let left_anchor = (out.view.width * 0.15, out.view.height * 0.5);
        let (mut last, mut steps) = (edges(&out), 0);
        while !out.fits_across() {
            let limit = step_limit(&out, 0.998);
            pinch(&mut out, 0.998, left_anchor);
            let now = edges(&out);
            assert!(
                (now.0 - last.0).abs().max((now.1 - last.1).abs()) <= limit,
                "{mode:?} step {steps}"
            );
            last = now;
            steps += 1;
            assert!(steps < 1000);
        }
        for _ in 0..5 {
            pinch(&mut out, 0.99, left_anchor);
        }
        assert!(
            out.view.x == 0.0 && off_centre(&out).abs() <= 0.5,
            "{mode:?}"
        );
    }
}

#[test]
fn pointer_keyboard_and_single_page_vertical_zoom_anchors() {
    // 1. Wider-than-view pinch holds the point under pointer across and down.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(2.0)));
    let _ = v.update(PdfMessage::ScrollBy {
        dx: 120.0,
        dy: 300.0,
    });
    assert!(!v.fits_across());
    let anchor = pointer(&v);
    let held = under(&v, 0, anchor);
    for step in 0..20 {
        pinch(&mut v, if step < 12 { 1.08 } else { 0.95 }, anchor);
        let (now, scale) = (
            under(&v, 0, anchor),
            layout::points_to_pixels(v.layout.zoom),
        );
        assert!(
            (now.x - held.x).abs() * scale <= 0.5 && (now.y - held.y).abs() * scale <= 0.5,
            "step {step}"
        );
    }

    // 2. Pinching back in after an edge clamp follows the point now under pointer.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(2.5)));
    let _ = v.update(PdfMessage::ScrollBy {
        dx: 10_000.0,
        dy: 400.0,
    });
    let left_anchor = (v.view.width * 0.15, v.view.height * 0.5);
    for _ in 0..6 {
        pinch(&mut v, 0.95, left_anchor);
    }
    assert!(!v.fits_across());
    let held = under(&v, 0, left_anchor);
    for step in 0..6 {
        pinch(&mut v, 1.05, left_anchor);
        assert!(
            (under(&v, 0, left_anchor).x - held.x).abs() * layout::points_to_pixels(v.layout.zoom)
                <= 0.5,
            "step {step}"
        );
    }

    // 3. Keyboard/button zoom stays centred while fitting, then keeps the middle point.
    let (_dir, mut v) = fitted(ViewMode::Continuous);
    while v.fits_across() {
        let _ = v.update(PdfMessage::Zoom(Zoom::In));
        if v.fits_across() {
            assert!(off_centre(&v).abs() <= 0.5);
        }
    }
    let _ = v.update(PdfMessage::ScrollBy {
        dx: -40.0,
        dy: 250.0,
    });
    let mid = (v.view.width / 2.0, v.view.height / 2.0);
    let (page, held) = v
        .layout
        .anchor_nearest(v.view.x + mid.0, v.view.y + mid.1)
        .unwrap();
    for zoom in [Zoom::In, Zoom::Out, Zoom::In, Zoom::In] {
        let _ = v.update(PdfMessage::Zoom(zoom));
        if !v.fits_across() {
            let (now, scale) = (
                under(&v, page, mid),
                layout::points_to_pixels(v.layout.zoom),
            );
            assert!(
                (now.x - held.x).abs() * scale <= 0.5 && (now.y - held.y).abs() * scale <= 0.5,
                "{zoom:?}"
            );
        }
    }

    // 4. Single-page vertical zoom transitions smoothly once page fills height.
    let (_d1, mut small) = fitted(ViewMode::SinglePage);
    let (_d2, mut large) = fitted(ViewMode::SinglePage);
    assert!(small.fits_down());
    let anchor = (small.view.width * 0.5, small.view.height * 0.8);
    let start = small.layout.zoom;
    let mut last = small.layout.page_area(0).unwrap().y - small.view.y;
    for step in 0..120 {
        pinch(&mut small, 1.01, anchor);
        let a = small.layout.page_area(0).unwrap();
        let top = a.y - small.view.y;
        assert!((top - last).abs() <= 0.01 * a.height + 0.5, "step {step}");
        last = top;
    }
    assert!(!small.fits_down());
    pinch(&mut large, small.layout.zoom / start, anchor);
    assert!((large.view.y - small.view.y).abs() <= 1.0);
}

#[test]
fn walkthrough_restore_fit_and_locked_search_panning() {
    use crate::ui::reading::controls::ViewLocks;
    let full = Area {
        x: 0.,
        y: 0.,
        width: 900.,
        height: 614.,
    };
    let narrow = Area {
        width: 446.,
        ..full
    };

    // 1. Restoring FitPage and fixed zoom at a new pane size.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::ViewChanged(full));
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    let fitted = v.layout.zoom;
    let mut old = v.reading_place().unwrap();
    old.fit = None;
    v.restore_place(old);
    assert_eq!(v.fit, Fit::Width);
    for zoom in [Zoom::FitPage, Zoom::To(fitted), Zoom::To(1.5)] {
        let _ = v.update(PdfMessage::ViewChanged(full));
        let _ = v.update(PdfMessage::Zoom(zoom));
        let fit = v.fit;
        v.place_to_restore = v.reading_place();
        let _ = v.update(PdfMessage::ViewChanged(narrow));
        assert_eq!(v.fit, fit);
        match fit {
            Fit::Zoom(val) => assert_eq!(v.layout.zoom, val),
            Fit::Page => {
                let page = v.layout.page_area(v.current).unwrap();
                assert!(
                    page.width <= narrow.width && page.height <= narrow.height && v.view.x == 0.
                );
            }
            _ => unreachable!(),
        }
    }

    // 2. Locked search only pans horizontally for words outside visible width.
    let (_dir, mut v) = navigation_pdf();
    let _ = v.update(PdfMessage::ViewChanged(full));
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    let zoom = v.layout.zoom;
    v.set_locks(ViewLocks {
        zoom: true,
        horizontal: true,
        vertical: true,
    });
    let _ = v.update(PdfMessage::ViewChanged(Area {
        width: 668.,
        ..full
    }));
    v.search.matches = [
        (1, Rect::new(305., 200., 360., 214.).into()),
        (2, Rect::new(520., 200., 570., 214.).into()),
    ]
    .into();
    let _ = v.update(PdfMessage::NextMatch);
    assert_eq!((v.current, v.view.x), (1, 0.));
    let _ = v.update(PdfMessage::NextMatch);
    let right = v.layout.to_document(2, Point::new(570., 214.)).unwrap().0;
    assert!(
        v.current == 2
            && v.view.x > 0.
            && right <= v.view.right() - layout::BAR_RESERVE
            && v.layout.zoom == zoom
    );
    let _ = v.update(PdfMessage::ViewChanged(full));
    assert_eq!(v.view.x, 0.);
}
