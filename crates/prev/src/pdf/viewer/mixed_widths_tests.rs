//! Wish 155, The reader with a long textbook open at page 3970:
//! "so even if the pdf is fully zoomed out why do i still have a sideways
//! scroll bar? ... if it does then it follows the cursor when it should
//! still becentered". The book has 6,129 pages 612 points wide and 4 that
//! are 960 wide. The pages' width used to be the widest page's, so a
//! portrait page that fitted was laid out as if it did not.
//!
//! Done when: zoomed so the portrait pages fit, there is no sideways scroll
//! bar, the page is centred between the sidebar and the scroll bar, zoom
//! stays centred until the page on screen fills the space, scrolling to a
//! wide page centres it too, and a sideways bar appears only while a page
//! on screen is wider than the space.

use super::*;
use iced::futures::executor::block_on;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};

const PORTRAIT: Size = Size::new(612.0, 792.0);
const WIDE: Size = Size::new(960.0, 792.0);
/// Where the wide pages are, as in the book: a few, far apart.
const WIDE_PAGES: [usize; 2] = [5, 12];
const PAGES: usize = 18;
/// The reader's reading pane: his 1512 point screen less the 232 point sidebar,
/// under the top bar.
const PANE: Size = Size::new(1512.0 - 232.0, 860.0);

fn mixed_pdf() -> (tempfile::TempDir, PdfViewer) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mixed widths.pdf");
    let pixel = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![255; 4],
    };
    let mut pdf = prev_pdf::PictureDocument::new();
    for page in 0..PAGES {
        let size = if WIDE_PAGES.contains(&page) {
            WIDE
        } else {
            PORTRAIT
        };
        pdf.add(&pixel, size, Rect::new(0.0, 0.0, 1.0, 1.0))
            .unwrap();
    }
    std::fs::write(&path, pdf.finish().unwrap()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected an unlocked PDF")
    };
    assert_eq!(info.page_sizes[WIDE_PAGES[0]], WIDE);
    let mut viewer = PdfViewer::new(handle, info, RenderPool::new(1));
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        x: 0.0,
        y: 0.0,
        width: PANE.width,
        height: PANE.height,
    }));
    (dir, viewer)
}

/// The width pages centre in and fit: the pane less the side margins and
/// the scroll bar's resting track (wish 154).
fn reading_width() -> f32 {
    layout::Placement::Reading.reading_width(PANE.width)
}

/// A zoom at which a portrait page is `share` of the reading width.
fn portrait_at(share: f32) -> f32 {
    share * reading_width() / layout::points_to_pixels(1.0) / PORTRAIT.width
}

/// How far `page`'s middle is, on screen, from the middle of the space
/// between the pane's left edge and the scroll bar's track.
fn off_centre(viewer: &PdfViewer, page: usize) -> f32 {
    let area = viewer.layout.page_area(page).unwrap();
    let reading = viewer.view.width - layout::BAR_RESERVE;
    area.x + area.width / 2.0 - viewer.view.x - reading / 2.0
}

/// Whether the view can scroll sideways: iced shows its sideways bar then.
fn scrolls_sideways(viewer: &PdfViewer) -> bool {
    viewer.layout.content.width > viewer.view.width + 0.01
}

/// The pages the view shows.
fn on_screen(viewer: &PdfViewer) -> Vec<usize> {
    viewer.layout.visible_pages(&viewer.view)
}

fn wide_on_screen(viewer: &PdfViewer) -> bool {
    on_screen(viewer)
        .iter()
        .any(|page| WIDE_PAGES.contains(page))
}

/// Opened where only portrait pages show, zoomed so they fit with room to
/// spare and the wide pages would not: no sideways bar, and the page is
/// centred between the sidebar and the scroll bar.
#[test]
fn portrait_pages_that_fit_have_no_sideways_bar_and_sit_centred() {
    let (_dir, mut viewer) = mixed_pdf();
    let zoom = portrait_at(0.8);
    assert!(
        WIDE.width * layout::points_to_pixels(zoom) > reading_width(),
        "the wide pages do not fit at this zoom"
    );
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(zoom)));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 2,
        point: None,
    });
    assert!(!wide_on_screen(&viewer), "{:?}", on_screen(&viewer));
    assert!(
        !scrolls_sideways(&viewer),
        "only portrait pages show, yet the pages are {} wide in a {} view",
        viewer.layout.content.width,
        viewer.view.width
    );
    assert!(
        off_centre(&viewer, 2).abs() <= 0.5,
        "the page is {} off centre",
        off_centre(&viewer, 2)
    );
}

/// Scrolling down through the whole book a little at a time: the portrait
/// pages never move sideways on screen, a sideways bar shows exactly while
/// a wide page is on screen, a wide page comes into view centred, and with
/// only portrait pages on screen they are centred.
#[test]
fn scrolling_past_a_wide_page_centres_it_and_never_moves_the_portrait_pages() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.8))));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 0,
        point: None,
    });
    let mut portrait_x: Option<f32> = None;
    let (mut with_wide, mut without_wide) = (0, 0);
    let bottom = viewer.layout.content.height - viewer.view.height;
    // Scrolled as the reader does, by the trackpad: the scroller reports
    // where it is, and keeps the x it was last asked for.
    while viewer.view.y < bottom {
        let view = Area {
            y: (viewer.view.y + 37.0).min(bottom),
            ..viewer.view
        };
        let _ = viewer.update(PdfMessage::CanvasView(view));
        let shown = on_screen(&viewer);
        let case = format!("at {} with pages {shown:?}", viewer.view.y);
        // Only a wide page may show, when the view is no taller than it.
        if let Some(portrait) = shown
            .iter()
            .copied()
            .find(|page| !WIDE_PAGES.contains(page))
        {
            let x = viewer.layout.page_area(portrait).unwrap().x - viewer.view.x;
            if let Some(before) = portrait_x {
                assert!(
                    (x - before).abs() <= 0.01,
                    "{case}: a portrait page moved sideways from {before} to {x}"
                );
            }
            portrait_x = Some(x);
            assert!(
                off_centre(&viewer, portrait).abs() <= 0.5,
                "{case}: portrait page {portrait} is {} off centre",
                off_centre(&viewer, portrait)
            );
        }
        if wide_on_screen(&viewer) {
            with_wide += 1;
            assert!(scrolls_sideways(&viewer), "{case}: a wide page shows");
            for page in shown.iter().filter(|page| WIDE_PAGES.contains(page)) {
                assert!(
                    off_centre(&viewer, *page).abs() <= 0.5,
                    "{case}: wide page {page} is {} off centre",
                    off_centre(&viewer, *page)
                );
            }
        } else {
            without_wide += 1;
            assert!(
                !scrolls_sideways(&viewer),
                "{case}: only portrait pages show, yet the view scrolls sideways"
            );
        }
    }
    assert!(with_wide > 10 && without_wide > 10);
}

/// A report the scroller queued before it took a move that keeps the
/// pages in place still carries the x from before that move. It must not
/// put the view back there.
#[test]
fn a_report_queued_before_the_recentring_move_keeps_the_view_moved() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.8))));
    let wide = viewer.layout.page_area(WIDE_PAGES[0]).unwrap();
    let above = Area {
        y: wide.y - viewer.view.height - 30.0,
        ..viewer.view
    };
    let _ = viewer.update(PdfMessage::CanvasView(above));
    let _ = viewer.take_requests();
    assert_eq!(viewer.view.x, 0.0);
    let _ = viewer.update(PdfMessage::CanvasView(Area {
        y: above.y + 60.0,
        ..above
    }));
    let moved = viewer.view.x;
    assert!(moved > 0.0, "the wide page coming into view centres it");
    assert!(
        viewer
            .take_requests()
            .iter()
            .any(|request| matches!(request, Request::ScrollTo { x, .. } if *x == moved))
    );
    // Queued in the same batch, before the scroller took the move.
    let _ = viewer.update(PdfMessage::CanvasView(Area {
        y: above.y + 70.0,
        ..above
    }));
    assert_eq!(viewer.view.x, moved);
    // The scroller took it.
    let _ = viewer.update(PdfMessage::CanvasView(Area {
        x: moved,
        y: above.y + 80.0,
        ..above
    }));
    assert_eq!(viewer.view.x, moved);
}

/// Wish 152 in a mixed book: pinching with the pointer off to the right
/// while only portrait pages show keeps them centred until they fill the
/// space themselves, however wide the wide pages elsewhere are.
#[test]
fn zoom_stays_centred_until_the_portrait_page_on_screen_fills_the_space() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.6))));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 8,
        point: None,
    });
    let anchor = (viewer.view.width * 0.85, viewer.view.height * 0.3);
    let mut steps = 0;
    while !wide_on_screen(&viewer) && !scrolls_sideways(&viewer) {
        let shown = on_screen(&viewer);
        for page in &shown {
            assert!(
                off_centre(&viewer, *page).abs() <= 0.5,
                "step {steps}: page {page} is {} off centre",
                off_centre(&viewer, *page)
            );
        }
        let _ = viewer.update(PdfMessage::Zoom(Zoom::By {
            factor: 1.01,
            anchor,
        }));
        steps += 1;
        assert!(steps < 200);
    }
    let width = viewer
        .layout
        .page_area(on_screen(&viewer)[0])
        .unwrap()
        .width;
    assert!(
        width >= reading_width() - 1.0,
        "the pages left the centre at {width} wide, short of the {} space",
        reading_width()
    );
    assert!(steps > 20, "the pinch fitted for {steps} steps");
}

/// Fit Width fits the book's usual, portrait page, not its widest one, so
/// a few wide pages never shrink every page. A wide page scrolls sideways
/// while it shows.
#[test]
fn fit_width_fits_the_usual_page() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    let page = viewer.layout.page_area(0).unwrap();
    assert!(
        (page.width - reading_width()).abs() <= 1.0,
        "a portrait page is {} wide in a {} space",
        page.width,
        reading_width()
    );
    assert!(!scrolls_sideways(&viewer));
    assert!(off_centre(&viewer, 0).abs() <= 0.5);
    let _ = viewer.update(PdfMessage::GoTo {
        page: WIDE_PAGES[0],
        point: None,
    });
    assert!(scrolls_sideways(&viewer));
    assert!(off_centre(&viewer, WIDE_PAGES[0]).abs() <= 0.5);
}

/// Two Pages: a pair of portrait pages that fits has no sideways bar and
/// sits centred, though a pair elsewhere holds a wide page; that pair
/// comes into view centred.
#[test]
fn two_portrait_pages_fit_beside_a_wide_pair_elsewhere() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::SetMode(ViewMode::TwoPages));
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.4))));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 8,
        point: None,
    });
    assert!(!wide_on_screen(&viewer), "{:?}", on_screen(&viewer));
    assert!(!scrolls_sideways(&viewer));
    let middle = |viewer: &PdfViewer, left: usize| {
        let (left, right) = (
            viewer.layout.page_area(left).unwrap(),
            viewer.layout.page_area(left + 1).unwrap(),
        );
        let reading = viewer.view.width - layout::BAR_RESERVE;
        (left.x + right.right()) / 2.0 - viewer.view.x - reading / 2.0
    };
    assert!(middle(&viewer, 8).abs() <= 0.5, "{}", middle(&viewer, 8));
    let _ = viewer.update(PdfMessage::GoTo {
        page: 4,
        point: None,
    });
    assert!(wide_on_screen(&viewer));
    assert!(scrolls_sideways(&viewer));
    assert!(middle(&viewer, 4).abs() <= 0.5, "{}", middle(&viewer, 4));
}

/// The widest row of pages on screen, as wide as it is drawn.
fn row_width(viewer: &PdfViewer, page: usize) -> f32 {
    let area = viewer.layout.page_area(page).unwrap();
    let row = viewer
        .layout
        .pages
        .iter()
        .flatten()
        .filter(|other| other.y == area.y);
    let (left, right) = row.fold((f32::MAX, f32::MIN), |(left, right), other| {
        (left.min(other.x), right.max(other.right()))
    });
    right - left
}

fn fills_the_space(viewer: &PdfViewer, page: usize) -> bool {
    (row_width(viewer, page) - reading_width_of(viewer)).abs() <= 1.0
}

fn reading_width_of(viewer: &PdfViewer) -> f32 {
    layout::Placement::Reading.reading_width(viewer.view.width)
}

fn go_to(viewer: &mut PdfViewer, page: usize) {
    let _ = viewer.update(PdfMessage::GoTo { page, point: None });
    assert_eq!(viewer.current, page);
}

/// Wish 156, the reader: "for wide pages shouldnt fit to width button fit to
/// width lol does it not do that?". Done when: on a wide page, Fit Width
/// fits the whole wide page between the sidebar and the scroll bar with no
/// sideways bar; on a normal page it fits the normal page; and scrolling
/// afterwards never changes the zoom by itself.
#[test]
fn fit_width_fits_the_page_in_view_and_scrolling_keeps_the_zoom() {
    let (_dir, mut viewer) = mixed_pdf();
    // Before the reader chooses a fit, the book opens at its usual width.
    assert!(fills_the_space(&viewer, 0));

    go_to(&mut viewer, WIDE_PAGES[0]);
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(
        fills_the_space(&viewer, WIDE_PAGES[0]),
        "the wide page is {} wide in a {} space",
        row_width(&viewer, WIDE_PAGES[0]),
        reading_width()
    );
    assert!(!scrolls_sideways(&viewer));
    assert!(off_centre(&viewer, WIDE_PAGES[0]).abs() <= 0.5);

    // Scrolling down the book, and going to other pages, keeps that zoom.
    let zoom = viewer.layout.zoom;
    let bottom = viewer.layout.content.height - viewer.view.height;
    while viewer.view.y < bottom {
        let view = Area {
            y: (viewer.view.y + 211.0).min(bottom),
            ..viewer.view
        };
        let _ = viewer.update(PdfMessage::CanvasView(view));
        assert_eq!(viewer.layout.zoom, zoom, "at {}", viewer.view.y);
        assert!(!scrolls_sideways(&viewer), "every page fits now");
    }
    for page in [8, WIDE_PAGES[1], 0] {
        go_to(&mut viewer, page);
        assert_eq!(viewer.layout.zoom, zoom, "at page {page}");
    }

    // On a normal page, Fit Width fits the normal page, and the wide pages
    // scroll sideways while they show, at that same zoom.
    go_to(&mut viewer, 8);
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_the_space(&viewer, 8), "{}", row_width(&viewer, 8));
    assert!(!scrolls_sideways(&viewer));
    let zoom = viewer.layout.zoom;
    go_to(&mut viewer, WIDE_PAGES[1]);
    assert_eq!(viewer.layout.zoom, zoom);
    assert!(scrolls_sideways(&viewer));
    assert!(off_centre(&viewer, WIDE_PAGES[1]).abs() <= 0.5);
}

/// After Fit Width, a window resize or opening and closing the sidebar
/// fits the page then in view to the new space, as pressing Fit Width
/// there would.
#[test]
fn a_resize_in_fit_width_fits_the_page_then_in_view() {
    let (_dir, mut viewer) = mixed_pdf();
    go_to(&mut viewer, WIDE_PAGES[0]);
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    // The sidebar closes while the wide page is in view: it fills the
    // wider space.
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        width: 1512.0,
        ..viewer.view
    }));
    assert_eq!(viewer.current, WIDE_PAGES[0]);
    assert!(
        fills_the_space(&viewer, WIDE_PAGES[0]),
        "{}",
        row_width(&viewer, WIDE_PAGES[0])
    );
    assert!(!scrolls_sideways(&viewer));
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        width: PANE.width,
        ..viewer.view
    }));
    go_to(&mut viewer, 8);
    // The sidebar closes: the reading pane takes the whole screen width.
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        width: 1512.0,
        ..viewer.view
    }));
    assert_eq!(viewer.current, 8);
    assert!(fills_the_space(&viewer, 8), "{}", row_width(&viewer, 8));
    assert!(!scrolls_sideways(&viewer));
    // And opens again.
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        width: PANE.width,
        ..viewer.view
    }));
    assert!(fills_the_space(&viewer, 8), "{}", row_width(&viewer, 8));
    // A zoom the reader set is kept through a resize.
    let _ = viewer.update(PdfMessage::Zoom(Zoom::To(0.5)));
    let _ = viewer.update(PdfMessage::UserViewChanged(Area {
        width: 1512.0,
        ..viewer.view
    }));
    assert_eq!(viewer.layout.zoom, 0.5);
}

/// Two Pages: Fit Width fits the pair in view, a pair with a wide page in
/// it too, and paging on keeps the zoom.
#[test]
fn two_pages_fit_width_fits_the_pair_in_view() {
    let (_dir, mut viewer) = mixed_pdf();
    let _ = viewer.update(PdfMessage::SetMode(ViewMode::TwoPages));
    go_to(&mut viewer, 4);
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_the_space(&viewer, 4), "{}", row_width(&viewer, 4));
    assert!(!scrolls_sideways(&viewer));
    let zoom = viewer.layout.zoom;
    go_to(&mut viewer, 8);
    assert_eq!(viewer.layout.zoom, zoom);
    let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_the_space(&viewer, 8), "{}", row_width(&viewer, 8));
}

#[test]
fn chosen_width_margins_set_the_manual_zoom_threshold_too() {
    use prev_store::settings::WidthMargins;
    let (_dir, mut viewer) = mixed_pdf();
    for margins in [WidthMargins::Edge, WidthMargins::Small, WidthMargins::Wide, WidthMargins::ExtraWide] {
        viewer.placement = layout::Placement::reading(margins);
        for page in [0, WIDE_PAGES[0]] {
            go_to(&mut viewer, page);
            let _ = viewer.update(PdfMessage::Zoom(Zoom::FitWidth));
            let width = viewer.placement.reading_width(viewer.view.width);
            assert!((viewer.layout.page_area(page).unwrap().width - width).abs() <= 0.51);
            let fits = width / layout::points_to_pixels(1.) / viewer.info.page_sizes[page].width;
            for factor in [1.04, 0.99, 1.05, 0.95] {
                let _ = viewer.update(PdfMessage::Zoom(Zoom::To(fits * factor)));
                let _ = viewer.update(PdfMessage::ScrollBy { dx: 80., dy: 0. });
                assert_eq!(scrolls_sideways(&viewer), factor > 1., "{margins:?} {page} {factor}");
                if factor < 1. {
                    assert_eq!(viewer.view.x, 0.);
                    let area = viewer.layout.page_area(page).unwrap();
                    assert!((area.x * 2. + area.width - viewer.view.width + viewer.placement.bar_reserve()).abs() < 0.01);
                } else {
                    assert!(viewer.view.x > 0.);
                }
            }
        }
    }
}
