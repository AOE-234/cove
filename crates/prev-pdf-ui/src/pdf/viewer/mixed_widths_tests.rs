//! Mixed portrait/wide PDFs stay centred with no stray
//! sideways bar on portrait pages, centre wide pages as they scroll in, and
//! Fit Width fits the page in view without changing zoom while scrolling.

use super::*;
use iced::futures::{StreamExt, executor::block_on};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Opened, flatten};

const PORTRAIT: Size = Size::new(612.0, 792.0);
const WIDE: Size = Size::new(960.0, 792.0);
const WIDE_PAGES: [usize; 2] = [5, 12];
const PAGES: usize = 18;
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
        pdf.add(
            &pixel,
            if WIDE_PAGES.contains(&page) {
                WIDE
            } else {
                PORTRAIT
            },
            Rect::new(0.0, 0.0, 1.0, 1.0),
        )
        .unwrap();
    }
    std::fs::write(&path, pdf.finish().unwrap()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
    let Opened::Ready(info) = flatten(block_on(opened)).unwrap() else {
        panic!("expected unlocked PDF")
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

fn reading_width(v: &PdfViewer) -> f32 {
    layout::Placement::Reading.reading_width(v.view.width)
}

fn portrait_at(share: f32) -> f32 {
    share * layout::Placement::Reading.reading_width(PANE.width)
        / layout::points_to_pixels(1.0)
        / PORTRAIT.width
}

fn off_centre(v: &PdfViewer, page: usize) -> f32 {
    let area = v.layout.page_area(page).unwrap();
    area.x + area.width / 2.0 - v.view.x - (v.view.width - layout::BAR_RESERVE) / 2.0
}

fn scrolls_sideways(v: &PdfViewer) -> bool {
    v.layout.content.width > v.view.width + 0.01
}

fn wide_on_screen(v: &PdfViewer) -> bool {
    v.layout
        .visible_pages(&v.view)
        .iter()
        .any(|p| WIDE_PAGES.contains(p))
}

fn row_width(v: &PdfViewer, page: usize) -> f32 {
    let y = v.layout.page_area(page).unwrap().y;
    let (l, r) = v
        .layout
        .pages
        .iter()
        .flatten()
        .filter(|o| o.y == y)
        .fold((f32::MAX, f32::MIN), |(l, r), o| {
            (l.min(o.x), r.max(o.right()))
        });
    r - l
}

fn fills_space(v: &PdfViewer, page: usize) -> bool {
    (row_width(v, page) - reading_width(v)).abs() <= 1.0
}

fn go_to(v: &mut PdfViewer, page: usize) {
    let _ = v.update(PdfMessage::GoTo { page, point: None });
    assert_eq!(v.current, page);
}

#[test]
fn portrait_and_wide_scroll_centring_and_queued_scroll_reports() {
    // 1. Portrait page has no sideways bar and sits centred even when wide pages exist.
    let (_d1, mut v) = mixed_pdf();
    let zoom = portrait_at(0.8);
    assert!(WIDE.width * layout::points_to_pixels(zoom) > reading_width(&v));
    let _ = v.update(PdfMessage::Zoom(Zoom::To(zoom)));
    go_to(&mut v, 2);
    assert!(!wide_on_screen(&v) && !scrolls_sideways(&v) && off_centre(&v, 2).abs() <= 0.5);

    // 2. Scrolling through the entire mixed book keeps portrait x steady and centres wide pages.
    go_to(&mut v, 0);
    let (mut portrait_x, mut with_wide, mut without_wide) = (None::<f32>, 0, 0);
    let (_dir, mut restored) = mixed_pdf();
    let _ = restored.restore_live_place(v.live_place());
    assert_eq!(
        (restored.current, restored.layout.zoom, restored.view),
        (v.current, zoom, v.view)
    );
    let bottom = v.layout.content.height - v.view.height;
    while v.view.y < bottom {
        let _ = v.update(PdfMessage::CanvasView(Area {
            y: (v.view.y + 37.0).min(bottom),
            ..v.view
        }));
        let shown = v.layout.visible_pages(&v.view);
        if let Some(p) = shown.iter().copied().find(|p| !WIDE_PAGES.contains(p)) {
            let x = v.layout.page_area(p).unwrap().x - v.view.x;
            if let Some(before) = portrait_x {
                assert!(
                    (x - before).abs() <= 0.01,
                    "portrait shifted {before} -> {x}"
                );
            }
            portrait_x = Some(x);
            assert!(off_centre(&v, p).abs() <= 0.5);
        }
        if wide_on_screen(&v) {
            with_wide += 1;
            assert!(scrolls_sideways(&v));
            for p in shown.iter().filter(|p| WIDE_PAGES.contains(p)) {
                assert!(off_centre(&v, *p).abs() <= 0.5);
            }
        } else {
            without_wide += 1;
            assert!(!scrolls_sideways(&v));
        }
    }
    assert!(with_wide > 10 && without_wide > 10);

    // 3. Stale queued scroll report before recentring move does not revert x.
    let (_d2, mut v) = mixed_pdf();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.8))));
    let wide = v.layout.page_area(WIDE_PAGES[0]).unwrap();
    let above = Area {
        y: wide.y - v.view.height - 30.0,
        ..v.view
    };
    let _ = v.update(PdfMessage::CanvasView(above));
    let _ = v.take_requests();
    assert_eq!(v.view.x, 0.0);
    let _ = v.update(PdfMessage::CanvasView(Area {
        y: above.y + 60.0,
        ..above
    }));
    let moved = v.view.x;
    assert!(
        moved > 0.0
            && v.take_requests()
                .iter()
                .any(|r| matches!(r, Request::ScrollTo { x, .. } if *x == moved))
    );
    let _ = v.update(PdfMessage::CanvasView(Area {
        y: above.y + 70.0,
        ..above
    }));
    assert_eq!(v.view.x, moved);
    let _ = v.update(PdfMessage::CanvasView(Area {
        x: moved,
        y: above.y + 80.0,
        ..above
    }));
    assert_eq!(v.view.x, moved);
}

#[test]
fn mixed_pinch_fit_width_resize_two_pages_and_width_margins() {
    use prev_store::settings::WidthMargins;

    // 1. Pinch stays centred until portrait page fills reading width.
    let (_d1, mut v) = mixed_pdf();
    let _ = v.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.6))));
    go_to(&mut v, 8);
    let anchor = (v.view.width * 0.85, v.view.height * 0.3);
    let mut steps = 0;
    while !wide_on_screen(&v) && !scrolls_sideways(&v) {
        for p in v.layout.visible_pages(&v.view) {
            assert!(off_centre(&v, p).abs() <= 0.5, "step {steps}");
        }
        let _ = v.update(PdfMessage::Zoom(Zoom::By {
            factor: 1.01,
            anchor,
        }));
        steps += 1;
        assert!(steps < 200);
    }
    let first_shown = v.layout.visible_pages(&v.view)[0];
    assert!(
        v.layout.page_area(first_shown).unwrap().width >= reading_width(&v) - 1.0 && steps > 20
    );

    // 2. Fit Width fits the page in view, preserves zoom on scroll/jump, and adapts on resize.
    let (_d2, mut v) = mixed_pdf();
    assert!(fills_space(&v, 0));
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_space(&v, 0) && !scrolls_sideways(&v) && off_centre(&v, 0).abs() <= 0.5);
    go_to(&mut v, WIDE_PAGES[0]);
    assert!(scrolls_sideways(&v) && off_centre(&v, WIDE_PAGES[0]).abs() <= 0.5);
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(
        fills_space(&v, WIDE_PAGES[0])
            && !scrolls_sideways(&v)
            && off_centre(&v, WIDE_PAGES[0]).abs() <= 0.5
    );
    let zoom = v.layout.zoom;
    let bottom = v.layout.content.height - v.view.height;
    while v.view.y < bottom {
        let _ = v.update(PdfMessage::CanvasView(Area {
            y: (v.view.y + 211.0).min(bottom),
            ..v.view
        }));
        assert!(v.layout.zoom == zoom && !scrolls_sideways(&v));
    }
    for p in [8, WIDE_PAGES[1], 0] {
        go_to(&mut v, p);
        assert_eq!(v.layout.zoom, zoom);
    }
    go_to(&mut v, 8);
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_space(&v, 8) && !scrolls_sideways(&v));
    let z8 = v.layout.zoom;
    go_to(&mut v, WIDE_PAGES[1]);
    assert!(
        v.layout.zoom == z8 && scrolls_sideways(&v) && off_centre(&v, WIDE_PAGES[1]).abs() <= 0.5
    );

    // Resize in Fit Width re-fits the active page; manual zoom stays fixed through resize.
    go_to(&mut v, WIDE_PAGES[0]);
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    for (page, width) in [
        (WIDE_PAGES[0], 1512.0),
        (WIDE_PAGES[0], PANE.width),
        (8, 1512.0),
        (8, PANE.width),
    ] {
        if v.current != page {
            go_to(&mut v, page);
        }
        let _ = v.update(PdfMessage::UserViewChanged(Area { width, ..v.view }));
        assert!(v.current == page && fills_space(&v, page) && !scrolls_sideways(&v));
    }
    let _ = v.update(PdfMessage::Zoom(Zoom::To(0.5)));
    let _ = v.update(PdfMessage::UserViewChanged(Area {
        width: 1512.0,
        ..v.view
    }));
    assert_eq!(v.layout.zoom, 0.5);

    // 3. Two Pages: portrait pair fits cleanly; wide pair centres & fits via Fit Width.
    let (_d3, mut two) = mixed_pdf();
    let _ = two.update(PdfMessage::SetMode(ViewMode::TwoPages));
    let _ = two.update(PdfMessage::Zoom(Zoom::To(portrait_at(0.4))));
    let pair_off = |v: &PdfViewer, left: usize| {
        let (l, r) = (
            v.layout.page_area(left).unwrap(),
            v.layout.page_area(left + 1).unwrap(),
        );
        (l.x + r.right()) / 2.0 - v.view.x - (v.view.width - layout::BAR_RESERVE) / 2.0
    };
    go_to(&mut two, 8);
    assert!(!wide_on_screen(&two) && !scrolls_sideways(&two) && pair_off(&two, 8).abs() <= 0.5);
    go_to(&mut two, 4);
    assert!(wide_on_screen(&two) && scrolls_sideways(&two) && pair_off(&two, 4).abs() <= 0.5);
    let _ = two.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_space(&two, 4) && !scrolls_sideways(&two));
    let z = two.layout.zoom;
    go_to(&mut two, 8);
    assert_eq!(two.layout.zoom, z);
    let _ = two.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_space(&two, 8));

    // 4. Chosen width margins control both Fit Width and the manual-zoom sideways threshold.
    let (_d4, mut v) = mixed_pdf();
    for margins in [
        WidthMargins::Edge,
        WidthMargins::Small,
        WidthMargins::Wide,
        WidthMargins::ExtraWide,
    ] {
        v.placement = layout::Placement::reading(margins);
        for page in [0, WIDE_PAGES[0]] {
            go_to(&mut v, page);
            let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
            let w = v.placement.reading_width(v.view.width);
            assert!((v.layout.page_area(page).unwrap().width - w).abs() <= 0.51);
            let fits = w / layout::points_to_pixels(1.) / v.info.page_sizes[page].width;
            for factor in [1.04, 0.99, 1.05, 0.95] {
                let _ = v.update(PdfMessage::Zoom(Zoom::To(fits * factor)));
                let _ = v.update(PdfMessage::ScrollBy { dx: 80., dy: 0. });
                assert_eq!(
                    scrolls_sideways(&v),
                    factor > 1.,
                    "{margins:?} {page} {factor}"
                );
                if factor < 1. {
                    let a = v.layout.page_area(page).unwrap();
                    assert!(
                        v.view.x == 0.
                            && (a.x * 2. + a.width - v.view.width + v.placement.bar_reserve())
                                .abs()
                                < 0.01
                    );
                } else {
                    assert!(v.view.x > 0.);
                }
            }
        }
    }
}

#[test]
fn fit_width_stays_with_its_page_when_an_earlier_one_is_removed() {
    let (_dir, mut v) = mixed_pdf();
    let remove = |v: &mut PdfViewer, page: usize| {
        v.pick_page(page, Pick::Only);
        let task = v.remove_pages();
        let mut answers = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(answers.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let _ = v.update(message);
            }
        }
    };
    let wide = WIDE_PAGES[0];
    go_to(&mut v, wide);
    let _ = v.update(PdfMessage::Zoom(Zoom::FitWidth));
    assert!(fills_space(&v, wide));

    remove(&mut v, 0);
    assert_eq!(v.info.page_sizes[wide - 1], WIDE);
    assert!(v.fit == Fit::Width && fills_space(&v, wide - 1));

    // Without the page it was fitted to, the usual page width fits.
    remove(&mut v, wide - 1);
    assert_eq!(v.info.page_sizes[wide - 1], PORTRAIT);
    assert!(v.fit == Fit::Width && fills_space(&v, wide - 1));
}
