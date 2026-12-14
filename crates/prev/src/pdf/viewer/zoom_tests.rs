//! Wish 152, the reader on 8 Dec: "i actually go back on what i said and i think
//! the doc should stay centered when zooming in until you it will not be
//! visible anymore and then follows the cursor if that makes sense".
//!
//! Pages that fit across the view stay centred as they zoom. Once they are
//! wider than the view, a pinch or Command-scroll zooms around the point
//! under the pointer, and the keyboard and the zoom buttons around the
//! middle of the view. The page leaves the centre, and comes back to it,
//! with no jump.

use super::tests::navigation_pdf;
use super::*;

/// The pointer in the view, right of the middle and above it, where a
/// reader grading the right-hand column of a page would pinch.
fn pointer(viewer: &PdfViewer) -> (f32, f32) {
    (viewer.view.width * 0.85, viewer.view.height * 0.3)
}

fn pinch(viewer: &mut PdfViewer, factor: f32, anchor: (f32, f32)) {
    let _ = viewer.update(PdfMessage::Zoom(Zoom::By { factor, anchor }));
}

/// The left and right edges of the first row of pages, in the document.
fn row(viewer: &PdfViewer) -> (f32, f32) {
    let top = viewer.layout.page_area(0).unwrap().y;
    viewer
        .layout
        .pages
        .iter()
        .flatten()
        .filter(|area| area.y == top)
        .fold((f32::MAX, f32::MIN), |(left, right), area| {
            (left.min(area.x), right.max(area.right()))
        })
}

/// How far a zoom by `factor` around a point can move an edge of the
/// first page: the factor's share of the row's width, plus rounding.
fn step_limit(viewer: &PdfViewer, factor: f32) -> f32 {
    let (left, right) = row(viewer);
    (factor - 1.0).abs() * (right - left) + 0.5
}

/// The first page's left and right edges on screen.
fn edges(viewer: &PdfViewer) -> (f32, f32) {
    let area = viewer.layout.page_area(0).unwrap();
    (area.x - viewer.view.x, area.right() - viewer.view.x)
}

/// How far the middle of the pages is from the middle of the reading area:
/// the view less the scroll bar's resting track at its right (wish 154,
/// The reader: "yes centre it between the sidebar and scroll bar").
fn off_centre(viewer: &PdfViewer) -> f32 {
    let (left, right) = row(viewer);
    let reading = viewer.view.width - layout::BAR_RESERVE;
    (left + right) / 2.0 - viewer.view.x - reading / 2.0
}

/// The point of `page` under `anchor`, in page points.
fn under(viewer: &PdfViewer, page: usize, anchor: (f32, f32)) -> Point {
    viewer
        .layout
        .to_page(page, viewer.view.x + anchor.0, viewer.view.y + anchor.1)
        .unwrap()
}

fn fitted(mode: ViewMode) -> (tempfile::TempDir, PdfViewer) {
    let (dir, mut viewer) = navigation_pdf();
    if mode != ViewMode::Continuous {
        let _ = viewer.update(PdfMessage::SetMode(mode));
    }
    // Fitted, then smaller, so even a pair of pages has room to grow
    // before it fills the view.
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitPage));
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(viewer.layout.zoom * 0.6)));
    assert!(viewer.fits_across(), "a small page fits across the view");
    (dir, viewer)
}

/// While the page fits across the view, pinching with the pointer off to
/// the right leaves it centred, step after step.
#[test]
fn a_page_that_fits_stays_centred_while_it_zooms() {
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        let (_dir, mut viewer) = fitted(mode);
        let anchor = pointer(&viewer);
        let mut steps = 0;
        loop {
            pinch(&mut viewer, 1.01, anchor);
            if !viewer.fits_across() {
                break;
            }
            steps += 1;
            assert_eq!(viewer.view.x, 0.0, "{mode:?} step {steps}");
            assert!(
                off_centre(&viewer).abs() <= 0.5,
                "{mode:?} step {steps}: the page is {} px off centre",
                off_centre(&viewer)
            );
        }
        assert!(steps > 5, "{mode:?}: the pinch fitted for {steps} steps");
    }
}

/// Once the page is wider than the view, the point under the pointer stays
/// under it, across and down, through every step of the pinch.
#[test]
fn a_page_wider_than_the_view_zooms_around_the_pointer() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(2.0)));
    let _ = viewer.update(PdfMessage::ScrollBy {
        dx: 120.0,
        dy: 300.0,
    });
    assert!(!viewer.fits_across());
    let anchor = pointer(&viewer);
    let held = under(&viewer, 0, anchor);
    for step in 0..20 {
        let factor = if step < 12 { 1.08 } else { 0.95 };
        pinch(&mut viewer, factor, anchor);
        let now = under(&viewer, 0, anchor);
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        assert!(
            (now.x - held.x).abs() * scale <= 0.5 && (now.y - held.y).abs() * scale <= 0.5,
            "step {step}: the pointer was over {held:?} and is now over {now:?}"
        );
    }
}

/// Pinching slowly from a fitted page to well past the view's width, the
/// page's edges move a little each step and never jump, and once it no
/// longer fits, the point that was under the pointer as it filled the view
/// stays under the pointer.
#[test]
fn a_page_leaves_the_centre_with_no_jump() {
    for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
        let (_dir, mut viewer) = fitted(mode);
        let anchor = pointer(&viewer);
        let mut last = edges(&viewer);
        let mut filled = None;
        for step in 0..800 {
            let fitted = viewer.fits_across();
            pinch(&mut viewer, 1.002, anchor);
            let now = edges(&viewer);
            // Each step widens the page by 0.2%: no edge moves farther.
            let moved = (now.0 - last.0).abs().max((now.1 - last.1).abs());
            let limit = step_limit(&viewer, 1.002);
            assert!(
                moved <= limit,
                "{mode:?} step {step}: an edge moved {moved} px of {limit}"
            );
            last = now;
            if fitted && !viewer.fits_across() {
                // In Two Pages the pointer is over the right-hand page.
                filled = viewer
                    .layout
                    .anchor_nearest(viewer.view.x + anchor.0, viewer.view.y + anchor.1);
            }
        }
        let (page, filled) = filled.expect("the pinch passed the view's width");
        assert_eq!(page, if mode == ViewMode::TwoPages { 1 } else { 0 });
        assert!(viewer.layout.content.width > viewer.view.width * 1.5);
        let now = under(&viewer, page, anchor);
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        assert!(
            (now.x - filled.x).abs() * scale <= 1.0,
            "{mode:?}: the point under the pointer moved by {} px",
            (now.x - filled.x) * scale
        );
    }
}

/// Where the steps of a pinch fall makes no difference: one step from a
/// fitted page to past the view's width ends where many small ones do,
/// the same as two steps split exactly where the page fills the view.
#[test]
fn one_step_past_the_view_lands_where_small_steps_do() {
    for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
        let (_dir, mut small) = fitted(mode);
        let (_dir2, mut large) = fitted(mode);
        let anchor = pointer(&small);
        let start = small.layout.zoom;
        for _ in 0..150 {
            pinch(&mut small, 1.01, anchor);
        }
        assert!(
            !small.fits_across(),
            "{mode:?}: the small steps passed the view's width"
        );
        pinch(&mut large, small.layout.zoom / start, anchor);
        assert!((large.layout.zoom - small.layout.zoom).abs() < 1e-3);
        assert!(
            (large.view.x - small.view.x).abs() <= 1.0,
            "{mode:?}: one step ended at {} and small steps at {}",
            large.view.x,
            small.view.x
        );
        assert!(
            (large.view.y - small.view.y).abs() <= 1.0,
            "{mode:?}: one step ended at {} down and small steps at {}",
            large.view.y,
            small.view.y
        );
    }
}

/// Pinching back out from a page scrolled to its right edge, the page
/// slides back to the middle a little at a time and ends centred.
#[test]
fn zooming_out_returns_smoothly_to_a_centred_page() {
    for mode in [ViewMode::Continuous, ViewMode::TwoPages] {
        let (_dir, mut viewer) = fitted(mode);
        let _ = viewer.update(PdfMessage::Zoom(Zoom::To(viewer.layout.zoom * 4.0)));
        let _ = viewer.update(PdfMessage::ScrollBy {
            dx: 10_000.0,
            dy: 0.0,
        });
        assert!(
            viewer.view.x > 100.0,
            "{mode:?}: scrolled to the right edge"
        );
        // The pointer near the left, so zooming out around it pulls the
        // page's right edge in, and the view is held at that edge.
        let anchor = (viewer.view.width * 0.15, viewer.view.height * 0.5);
        let mut last = edges(&viewer);
        let mut steps = 0;
        while !viewer.fits_across() {
            let limit = step_limit(&viewer, 0.998);
            pinch(&mut viewer, 0.998, anchor);
            let now = edges(&viewer);
            let moved = (now.0 - last.0).abs().max((now.1 - last.1).abs());
            assert!(
                moved <= limit,
                "{mode:?} step {steps}: an edge moved {moved} px of {limit}"
            );
            last = now;
            steps += 1;
            assert!(steps < 1000, "{mode:?}: the page never came to fit");
        }
        for _ in 0..5 {
            pinch(&mut viewer, 0.99, anchor);
        }
        assert_eq!(viewer.view.x, 0.0, "{mode:?}");
        assert!(
            off_centre(&viewer).abs() <= 0.5,
            "{mode:?}: the page ended {} px off centre",
            off_centre(&viewer)
        );
    }
}

/// After a pinch out has held the view at an edge, pinching back in with
/// the pointer where it was zooms around the point now under it, rather
/// than sliding the page until a point the pointer has left comes back.
#[test]
fn pinching_back_in_follows_the_pointer_from_where_the_page_is() {
    let (_dir, mut viewer) = navigation_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(2.5)));
    let _ = viewer.update(PdfMessage::ScrollBy {
        dx: 10_000.0,
        dy: 400.0,
    });
    let anchor = (viewer.view.width * 0.15, viewer.view.height * 0.5);
    for _ in 0..6 {
        pinch(&mut viewer, 0.95, anchor);
    }
    assert!(!viewer.fits_across(), "still wider than the view");
    let held = under(&viewer, 0, anchor);
    for step in 0..6 {
        pinch(&mut viewer, 1.05, anchor);
        let now = under(&viewer, 0, anchor);
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        assert!(
            (now.x - held.x).abs() * scale <= 0.5,
            "step {step}: the pointer was over {held:?} and is now over {now:?}"
        );
    }
}

/// The keyboard and the zoom buttons have no pointer: a page that fits
/// stays centred, and one wider than the view keeps the point in the
/// middle of the view where it is.
#[test]
fn keyboard_and_button_zoom_keep_the_middle() {
    let (_dir, mut viewer) = fitted(ViewMode::Continuous);
    while viewer.fits_across() {
        let _ = viewer.update(PdfMessage::Zoom(Zoom::In));
        if viewer.fits_across() {
            assert!(off_centre(&viewer).abs() <= 0.5);
        }
    }
    let _ = viewer.update(PdfMessage::ScrollBy {
        dx: -40.0,
        dy: 250.0,
    });
    let middle = (viewer.view.width / 2.0, viewer.view.height / 2.0);
    let (page, held) = viewer
        .layout
        .anchor_nearest(viewer.view.x + middle.0, viewer.view.y + middle.1)
        .unwrap();
    for zoom in [Zoom::In, Zoom::Out, Zoom::In, Zoom::In] {
        let _ = viewer.update(PdfMessage::Zoom(zoom));
        if !viewer.fits_across() {
            let now = under(&viewer, page, middle);
            let scale = layout::points_to_pixels(viewer.layout.zoom);
            assert!(
                (now.x - held.x).abs() * scale <= 0.5 && (now.y - held.y).abs() * scale <= 0.5,
                "{zoom:?}: the middle was over {held:?} and is now over {now:?}"
            );
        }
    }
}

/// A page short enough to fit down the view, alone in Single Page, stays
/// where it is down the view until it fills it, then follows the pointer
/// down too, with no jump.
#[test]
fn a_page_that_fits_down_follows_the_pointer_once_it_fills_the_view() {
    let (_dir, mut small) = fitted(ViewMode::SinglePage);
    let (_dir2, mut large) = fitted(ViewMode::SinglePage);
    assert!(small.fits_down());
    let anchor = (small.view.width * 0.5, small.view.height * 0.8);
    let start = small.layout.zoom;
    let mut last = small.layout.page_area(0).unwrap().y - small.view.y;
    for step in 0..120 {
        pinch(&mut small, 1.01, anchor);
        let area = small.layout.page_area(0).unwrap();
        let top = area.y - small.view.y;
        let limit = 0.01 * area.height + 0.5;
        assert!(
            (top - last).abs() <= limit,
            "step {step}: the top moved {} px",
            top - last
        );
        last = top;
    }
    assert!(!small.fits_down());
    pinch(&mut large, small.layout.zoom / start, anchor);
    assert!(
        (large.view.y - small.view.y).abs() <= 1.0,
        "one step ended at {} down and small steps at {}",
        large.view.y,
        small.view.y
    );
}

#[test]
fn walkthrough_restoring_fit_page_and_fixed_zoom_at_a_new_pane_size() {
    let (_dir, mut viewer) = navigation_pdf();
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
    let _ = viewer.update(PdfMessage::ViewChanged(full));
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    let fitted = viewer.layout.zoom;
    let mut old = viewer.reading_place().unwrap();
    old.fit = None;
    viewer.restore_place(old);
    assert_eq!(viewer.fit, Fit::Width);
    for zoom in [Zoom::FitPage, Zoom::To(fitted), Zoom::To(1.5)] {
        let _ = viewer.update(PdfMessage::ViewChanged(full));
        let _ = viewer.update(PdfMessage::Zoom(zoom));
        let fit = viewer.fit;
        viewer.place_to_restore = viewer.reading_place();
        let _ = viewer.update(PdfMessage::ViewChanged(narrow));
        assert_eq!(viewer.fit, fit);
        match fit {
            Fit::Zoom(value) => assert_eq!(viewer.layout.zoom, value),
            Fit::Page => {
                let page = viewer.layout.page_area(viewer.current).unwrap();
                assert!(page.width <= narrow.width && page.height <= narrow.height);
                assert_eq!(viewer.view.x, 0.);
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn walkthrough_locked_search_only_pans_for_a_word_outside_the_visible_width() {
    use crate::ui::reading::controls::ViewLocks;
    let (_dir, mut viewer) = navigation_pdf();
    let full = Area {
        x: 0.,
        y: 0.,
        width: 900.,
        height: 614.,
    };
    let _ = viewer.update(PdfMessage::ViewChanged(full));
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    let zoom = viewer.layout.zoom;
    viewer.set_locks(ViewLocks {
        zoom: true,
        horizontal: true,
        vertical: true,
    });
    let _ = viewer.update(PdfMessage::ViewChanged(Area {
        width: 668.,
        ..full
    }));
    viewer.search.matches = [
        (1, Rect::new(305., 200., 360., 214.).into()),
        (2, Rect::new(520., 200., 570., 214.).into()),
    ]
    .into();
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 1);
    assert_eq!(viewer.view.x, 0.);
    let _ = viewer.update(PdfMessage::NextMatch);
    assert_eq!(viewer.current, 2);
    let right = viewer
        .layout
        .to_document(2, Point::new(570., 214.))
        .unwrap()
        .0;
    assert!(viewer.view.x > 0. && right <= viewer.view.right() - layout::BAR_RESERVE);
    assert_eq!(viewer.layout.zoom, zoom);
    let _ = viewer.update(PdfMessage::ViewChanged(full));
    assert_eq!(viewer.view.x, 0.);
}
