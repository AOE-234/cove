use super::*;

const LETTER: Size = Size::new(612.0, 792.0);
const LANDSCAPE: Size = Size::new(792.0, 612.0);

fn spread_edges(
    placement: Placement,
    mode: ViewMode,
    sizes: &[Size],
    zoom: f32,
    viewport: Size,
) -> (f32, f32, f32) {
    let l = layout_for(placement, mode, sizes, 0, zoom, viewport);
    let left = l.page_area(0).unwrap();
    let right = if mode == ViewMode::TwoPages {
        l.page_area(1).unwrap()
    } else {
        left
    };
    (left.x, right.right(), l.content.width)
}

#[test]
fn visible_pages_reading_line_visibility_and_hit_search() {
    // 1. Visible pages match paper intersection at every edge/gap across modes and placements.
    let sizes = [LETTER, LANDSCAPE, LANDSCAPE, LETTER, Size::new(80.0, 54.0)];
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        for placement in [Placement::Centered, Placement::Reading] {
            let book = layout_for(placement, mode, &sizes, 4, 0.83, Size::new(900., 700.));
            for page in book.pages.iter().flatten() {
                for y in [page.y - 1., page.y, page.bottom() - 0.25, page.bottom()] {
                    for x in [0., page.x, page.right()] {
                        let view = Area {
                            x,
                            y,
                            width: 900.,
                            height: 1.,
                        };
                        let mut expected: Vec<_> = book
                            .pages
                            .iter()
                            .enumerate()
                            .filter_map(|(i, a)| a.filter(|a| a.intersects(&view)).map(|_| i))
                            .collect();
                        expected.sort_by(|&a, &b| {
                            let dist = |i| {
                                (book.page_area(i).unwrap().y
                                    + book.page_area(i).unwrap().height / 2.
                                    - (y + 0.5))
                                    .abs()
                            };
                            dist(a).total_cmp(&dist(b))
                        });
                        assert_eq!(book.visible_pages(&view), expected, "{mode:?} {view:?}");
                        assert_eq!(book.current_page(&view).is_none(), expected.is_empty());
                    }
                }
            }
        }
    }

    // 2. Reading line sweeps mixed packets monotonically from 0 to content height.
    let view = Area {
        width: 900.0,
        height: 616.0,
        ..Area::default()
    };
    for heights in [
        &[1800, 200][..],
        &[200, 1800],
        &[1800, 85, 65],
        &[240, 240],
        &[350, 400],
        &[85, 85],
    ] {
        let sizes: Vec<_> = heights
            .iter()
            .map(|&h| Size::new(600.0, h as f32))
            .collect();
        let l = layout(
            ViewMode::Continuous,
            &sizes,
            0,
            1.0,
            Size::new(view.width, view.height),
        );
        let range = l.content.height - view.height;
        if range == 0.0 {
            assert_eq!(
                l.current_page(&view),
                l.visible_pages(&view).first().copied()
            );
            continue;
        }
        let (mut last_line, mut visited) = (-1.0, Vec::new());
        for y in 0..=range.ceil() as usize {
            let v = Area {
                y: (y as f32).min(range),
                ..view
            };
            let line = l.reading_line(&v);
            assert!(line > last_line, "{heights:?} at {y}");
            last_line = line;
            let page = l.current_page(&v).unwrap();
            if visited.last() != Some(&page) {
                assert!(visited.last().is_none_or(|&last| last < page));
                visited.push(page);
            }
            let paper = l.page_area(page).unwrap();
            if !paper.meaningfully_visible(&v) {
                assert!(l.pages.iter().flatten().all(|o| !o.meaningfully_visible(&v)
                    && o.visible_height(&v) <= paper.visible_height(&v)));
            }
        }
        assert!(
            l.reading_line(&view) == 0.0
                && (last_line - l.content.height).abs() < 0.001
                && visited == (0..heights.len()).collect::<Vec<_>>()
        );
    }

    // 3. Meaningfully visible thresholds, drawn() rounding, and row search vs full scan.
    let unit = Area {
        x: 0.0,
        y: 0.0,
        width: 100.0,
        height: 100.0,
    };
    for (height, threshold) in [(40.0, 20.0), (100.0, 50.0), (160.0, 50.0)] {
        for (delta, meaningful) in [(-0.01, false), (0.0, true), (0.01, true)] {
            for y in [
                unit.bottom() - (threshold + delta),
                (threshold + delta) - height,
            ] {
                assert_eq!(
                    Area { y, height, ..unit }.meaningfully_visible(&unit),
                    meaningful
                );
            }
        }
    }
    assert!(!Area { x: 100.0, ..unit }.meaningfully_visible(&unit));
    let drawn = Area {
        x: 20.67,
        y: 813.33,
        ..unit
    }
    .drawn();
    assert_eq!(
        (drawn.x, drawn.y, drawn.width, drawn.height),
        (21.0, 813.0, unit.width, unit.height)
    );

    let mixed = [
        LETTER,
        Size::new(110., 120.),
        Size::new(900., 130.),
        LETTER,
        Size::new(90., 750.),
    ];
    for mode in [
        ViewMode::Continuous,
        ViewMode::TwoPages,
        ViewMode::SinglePage,
    ] {
        let l = layout(mode, &mixed, 1, 1., Size::new(900., 600.));
        for x in [-500., 0., 50., 400., 1100., 1900.] {
            for y in (-200..4300).step_by(17) {
                let y = y as f32;
                let pages = l
                    .pages
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| Some((i, p.as_ref()?)));
                let expected = pages
                    .clone()
                    .min_by(|(_, a), (_, b)| distance_to(a, x, y).total_cmp(&distance_to(b, x, y)))
                    .map(|(i, _)| i);
                assert_eq!(
                    (
                        l.hit_nearest(x, y).map(|p| p.0),
                        l.anchor_nearest(x, y).map(|p| p.0)
                    ),
                    (expected, expected)
                );
                assert_eq!(
                    l.hit(x, y).map(|p| p.0),
                    pages
                        .clone()
                        .find_map(|(i, a)| a.contains(x, y).then_some(i))
                );
            }
        }
    }

    // 4. Coordinate round-trip hits and visible tile coverage.
    let ten = layout(
        ViewMode::Continuous,
        &[LETTER; 10],
        0,
        1.0,
        Size::new(900.0, 700.0),
    );
    let second = ten.page_area(1).unwrap();
    let v = Area {
        x: 0.0,
        y: second.y + 500.0,
        width: 900.0,
        height: 700.0,
    };
    assert!(
        ten.current_page(&v) == Some(1)
            && ten.visible_pages(&v).contains(&1)
            && ten.visible_pages(&v).contains(&2)
            && !ten.visible_pages(&v).contains(&0)
    );
    let (page, pt) = ten.hit(second.x + 96.0, second.y + 48.0).unwrap();
    assert!(page == 1 && (pt.x - 72.0).abs() < 0.01 && (pt.y - 36.0).abs() < 0.01);
    assert!(
        ten.hit(second.x - 5.0, second.y).is_none()
            && ten
                .hit_nearest(second.x - 5.0, second.y + 48.0)
                .map(|(p, pt)| (p, pt.x))
                == Some((1, 0.0))
    );
    let (dx, dy) = ten.to_document(1, Point::new(72.0, 36.0)).unwrap();
    assert!((dx - (second.x + 96.0)).abs() < 0.01 && (dy - (second.y + 48.0)).abs() < 0.01);

    let tile_page = Area {
        x: 16.0,
        y: 16.0,
        width: 816.0,
        height: 1056.0,
    };
    let tiles = visible_tiles(
        &tile_page,
        &Area {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0,
        },
        2.0,
    );
    assert!(
        tiles.len() == 12
            && tiles.iter().map(|t| t.x).max() == Some(1536)
            && tiles.iter().all(|t| t.x as u32 + t.width <= 1632)
    );
    assert!(
        visible_tiles(
            &tile_page,
            &Area {
                x: 0.0,
                y: 5000.0,
                width: 10.0,
                height: 10.0
            },
            1.0
        )
        .is_empty()
    );
}

#[test]
fn centring_fit_width_zoom_thresholds_and_floating_bar() {
    use crate::ui::reading::reading_scroll::Kind;
    assert_eq!(
        Kind::Page.margin() + Kind::Page.rest(),
        crate::pdf::layout::BAR_RESERVE
    );

    // 1. Fit Width: each choice is an equal 1.25% step of the width per
    // side of the space before the scroll bar's rail, and both gaps match.
    for (placement, share) in [
        (Placement::Edge, 0.),
        (Placement::Small, 0.0125),
        (Placement::Reading, 0.025),
        (Placement::Wide, 0.0375),
        (Placement::ExtraWide, 0.05),
    ] {
        for width in [1000., 1728., 208.] {
            let margin = (width - placement.bar_reserve()) * share;
            let vp = Size::new(width, 720.);
            let z = zoom_for(
                placement,
                Fit::Width,
                ViewMode::Continuous,
                &[LETTER],
                0,
                None,
                vp,
            );
            let l = layout_for(placement, ViewMode::Continuous, &[LETTER], 0, z, vp);
            let page = l.page_area(0).unwrap();
            let slack = if margin == 0. { 0. } else { 0.25 };
            assert!(
                (page.x - margin - slack).abs() < 0.01
                    && ((width - page.right() - placement.bar_reserve()) - page.x).abs() < 0.01
            );
            assert!((l.content.width - width).abs() < 0.01 && page.width >= 179.);
        }
        assert!(
            [0., 1., 8., 16., 64., 128.]
                .into_iter()
                .all(|w| placement.reading_width(w) > 0.)
        );
    }

    let vp = Size::new(1000.0, 800.0);
    let w_zoom = resolve_zoom(Fit::Width, ViewMode::Continuous, &[LETTER, LETTER], 0, vp);
    let p_zoom = resolve_zoom(Fit::Page, ViewMode::Continuous, &[LETTER, LETTER], 0, vp);
    let fitted_w = layout(ViewMode::Continuous, &[LETTER, LETTER], 0, w_zoom, vp);
    let fitted_p = layout(ViewMode::Continuous, &[LETTER, LETTER], 0, p_zoom, vp);
    assert!(
        (fitted_w.page_area(0).unwrap().width - ((1000.0 - BAR_RESERVE) * 0.95 - FIT_SLACK)).abs()
            < 0.01
    );
    assert!(
        fitted_p.page_area(0).unwrap().height <= 800.0 - MARGIN - MARGIN + 0.5 && p_zoom < w_zoom
    );
    assert_eq!(
        resolve_zoom(
            Fit::Zoom(100.0),
            ViewMode::Continuous,
            &[LETTER, LETTER],
            0,
            vp
        ),
        MAX_ZOOM
    );

    // 2. fits_across_until and fits_down_until match exact viewport boundary across all modes.
    let mixed = [LETTER, LANDSCAPE, LETTER, Size::new(300.0, 500.0), LETTER];
    for (placement, vp) in [
        (Placement::Reading, Size::new(1100., 760.)),
        (Placement::Centered, Size::new(1100., 760.)),
        (Placement::Reading, Size::new(600., 1200.)),
    ] {
        for mode in [
            ViewMode::Continuous,
            ViewMode::TwoPages,
            ViewMode::SinglePage,
        ] {
            for current in [0, 1, 3, 4] {
                let at = |z| layout_for(placement, mode, &mixed, current, z, vp);
                let across =
                    fits_across_until(placement, mode, &mixed, current, vp.width, None).unwrap();
                assert!(
                    at(across * 0.999).content.width <= vp.width + 0.01
                        && (at(across).content.width - vp.width).abs() < 0.01
                        && at(across * 1.001).content.width > vp.width + 0.01
                );
                let down = fits_down_until(placement, mode, &mixed, current, vp).unwrap();
                assert!(
                    at(down * 0.999).content.height <= vp.height + 0.01
                        && (at(down).content.height - vp.height).abs() < 0.01
                        && at(down * 1.001).content.height > vp.height + 0.01
                );
            }
        }
    }
    assert_eq!(
        fits_across_until(
            Placement::Reading,
            ViewMode::Continuous,
            &[],
            0,
            900.0,
            None
        ),
        None
    );
    assert_eq!(
        fits_down_until(
            Placement::Reading,
            ViewMode::SinglePage,
            &[],
            0,
            Size::new(900., 700.)
        ),
        None
    );

    // 3. Narrow pages and Fit Width centre between the sidebar (or left edge) and the scroll bar's rail, smooth zoom.
    let sizes = [LETTER; 4];
    for window in [1200.0_f32, 1512.0] {
        for pane in [window - 232.0, window] {
            let vp = Size::new(pane, 860.0);
            let track = pane - BAR_RESERVE;
            for mode in [
                ViewMode::Continuous,
                ViewMode::SinglePage,
                ViewMode::TwoPages,
            ] {
                let narrow_z = 0.15 * window / points_to_pixels(1.0) / LETTER.width;
                let (x, right, cw) = spread_edges(Placement::Reading, mode, &sizes, narrow_z, vp);
                assert!((x - (track - right)).abs() < 0.01 && cw == pane);

                let fit = zoom_for(Placement::Reading, Fit::Width, mode, &sizes, 0, Some(0), vp);
                let (fx, fright, fcw) = spread_edges(Placement::Reading, mode, &sizes, fit, vp);
                assert!(
                    (fx - (track - fright)).abs() < 0.01
                        && (fx - (track * 0.025 + 0.25)).abs() < 0.01
                        && fcw == pane
                );
                let mut before = spread_edges(Placement::Reading, mode, &sizes, fit * 0.5, vp);
                for step in 1..=400 {
                    let now = spread_edges(
                        Placement::Reading,
                        mode,
                        &sizes,
                        fit * (0.5 + 0.6 * step as f32 / 400.0),
                        vp,
                    );
                    let grew = (now.1 - now.0) - (before.1 - before.0);
                    assert!((now.0 - before.0).abs() <= grew / 2.0 + 0.001);
                    before = now;
                }
            }
        }
    }

    // A wide page scrolled to its right end keeps the same gap as its left; Centered stays symmetric.
    let wide_l = layout(
        ViewMode::Continuous,
        &[LETTER],
        0,
        2.0,
        Size::new(900.0, 700.0),
    );
    let wp = wide_l.page_area(0).unwrap();
    let gap = wp.width * 0.025 / 0.95;
    assert!((wp.x - gap).abs() < 0.01);
    assert!((wide_l.content.width - BAR_RESERVE - wp.right() - gap).abs() < 0.01);
    let centered_p = layout_for(
        Placement::Centered,
        ViewMode::SinglePage,
        &[LETTER],
        0,
        0.3,
        Size::new(1000.0, 700.0),
    )
    .page_area(0)
    .unwrap();
    assert!((centered_p.x - (1000.0 - centered_p.right())).abs() < 0.01);
}

#[test]
fn continuous_two_pages_single_page_and_mixed_column_layout() {
    // 1. Continuous stacking and centring.
    let cont = layout(
        ViewMode::Continuous,
        &[LETTER, LANDSCAPE, LETTER],
        0,
        1.0,
        Size::new(800.0, 600.0),
    );
    let (p0, p1) = (cont.page_area(0).unwrap(), cont.page_area(1).unwrap());
    assert!(
        p0.width == 816.0
            && p1.y == p0.bottom() + PAGE_GAP
            && (p0.x + p0.width / 2.0 - (p1.x + p1.width / 2.0)).abs() < 0.01
    );
    let gap = 16. * 816. / (792. * 0.95);
    assert!((p0.y - gap).abs() < 0.001);
    assert!((cont.content.height - cont.page_area(2).unwrap().bottom() - gap).abs() < 0.001);
    // The column is rounded out to whole pixels on each side.
    let want = 1056.0 / 0.95 + BAR_RESERVE;
    assert!(
        (cont.content.width - want).abs() <= 1.0,
        "{}",
        cont.content.width
    );

    // 2. Two-page Fit Width, pairing, and shorter-sheet vertical centring in spread.
    for width in [600.0, 1000.0, 1360.0, 2400.0] {
        let vp = Size::new(width, 700.0);
        let z = resolve_zoom(Fit::Width, ViewMode::TwoPages, &[LETTER; 4], 0, vp);
        assert!(
            (layout(ViewMode::TwoPages, &[LETTER; 4], 0, z, vp)
                .content
                .width
                - width)
                .abs()
                < 0.5
        );
    }
    let pairs = layout(
        ViewMode::TwoPages,
        &[LETTER; 5],
        0,
        1.0,
        Size::new(800.0, 600.0),
    );
    let a: Vec<Area> = (0..5).map(|i| pairs.page_area(i).unwrap()).collect();
    assert!(
        a[0].y == a[1].y
            && a[1].x > a[0].x
            && a[2].y == a[3].y
            && a[4].y > a[3].y
            && spread_of(ViewMode::TwoPages, 3) == (2, Some(3))
    );

    let tall_short = [Size::new(520.0, 1280.0), Size::new(520.0, 440.0)];
    let vp = Size::new(1512.0, 680.0);
    for mode in [
        ViewMode::Continuous,
        ViewMode::SinglePage,
        ViewMode::TwoPages,
    ] {
        let l = layout(
            mode,
            &tall_short,
            0,
            resolve_zoom(Fit::Page, mode, &tall_short, 0, vp),
            vp,
        );
        let first = l.page_area(0).unwrap();
        if mode == ViewMode::Continuous {
            assert_eq!(first.y, 16.0);
            assert_eq!(l.page_area(1).unwrap().y - first.bottom(), PAGE_GAP);
        } else {
            assert_eq!(l.content.height, vp.height);
            assert!((first.y - (vp.height - first.bottom())).abs() < 0.001);
        }
        if mode == ViewMode::TwoPages {
            let shorter = l.page_area(1).unwrap();
            assert_eq!(shorter.y, first.y + (first.height - shorter.height) / 2.0);
        }
    }

    // 3. Single Page shows only current page; Centered mode centres vertically.
    let single = layout(
        ViewMode::SinglePage,
        &[LETTER; 3],
        1,
        0.5,
        Size::new(800.0, 900.0),
    );
    assert!(
        single.page_area(0).is_none()
            && single.page_area(2).is_none()
            && single.page_area(1).unwrap().y == 186.
    );
    let centered = layout_for(
        Placement::Centered,
        ViewMode::SinglePage,
        &[LETTER; 3],
        1,
        0.5,
        Size::new(800.0, 900.0),
    )
    .page_area(1)
    .unwrap();
    assert!((centered.y - (900.0 - centered.height) / 2.0).abs() < 0.01);

    // 4. A mixed-width column widens and narrows by whole pixels as wide rows enter/leave.
    let wide = Size::new(960.0, 792.0);
    let mut sizes = vec![LETTER; 9];
    sizes[4] = wide;
    let vp = Size::new(1280.0, 860.0);
    let reading = Placement::Reading.reading_width(vp.width);
    let fit = resolve_zoom(Fit::Width, ViewMode::Continuous, &sizes, 0, vp);
    let initial = layout(ViewMode::Continuous, &sizes, 0, fit, vp);
    assert!(
        (initial.page_area(0).unwrap().width - (reading - FIT_SLACK)).abs() < 0.01
            && initial.content.width > vp.width
    );
    for z in [fit, fit * 0.7, fit * 0.85] {
        let mut l = layout(ViewMode::Continuous, &sizes, 0, z, vp);
        let mut v = Area {
            width: vp.width,
            height: vp.height,
            ..Area::default()
        };
        l.centre_across(Some(l.shown(&v)));
        let narrow = l.content.width;
        let left = l.page_area(0).unwrap().x;
        assert_eq!(narrow, vp.width);
        v.y = l.page_area(4).unwrap().y - vp.height / 2.0;
        let moved = l.centre_across(Some(l.shown(&v)));
        let grown = l.content.width - narrow;
        let spare = wide.width * points_to_pixels(z) - reading;
        assert!(
            (l.page_area(0).unwrap().x - left - moved).abs() < 0.001
                && grown == 2.0 * moved
                && grown * 0.95 >= spare - 0.02
                && grown * 0.95 < spare + 2.0
        );
        v.y = l.page_area(7).unwrap().y;
        assert!(l.centre_across(Some(l.shown(&v))) == -moved && l.content.width == narrow);
    }
    let wide = layout(ViewMode::Continuous, &[LETTER; 3], 0, 2.0, vp)
        .content
        .width;
    let want = LETTER.width * points_to_pixels(2.0) / 0.95 + BAR_RESERVE;
    assert!((wide - want).abs() <= 1.0, "{wide} vs {want}");
}

#[test]
fn side_margins_scale_only_past_fit() {
    let vp = Size::new(808., 700.);
    for (placement, width, gap) in [
        (Placement::Edge, 808., 0.),
        (Placement::Small, 780., 10.),
        (Placement::Reading, 760., 20.),
        (Placement::Wide, 740., 30.),
        (Placement::ExtraWide, 720., 40.),
        (Placement::Centered, 800., 4.),
    ] {
        for scale in [1., 2., 4.] {
            let zoom = width * scale / (LETTER.width * points_to_pixels(1.));
            let (left, right, total) =
                spread_edges(placement, ViewMode::Continuous, &[LETTER], zoom, vp);
            assert!((left - gap * scale).abs() < 0.001);
            assert!((total - placement.bar_reserve() - right - left).abs() < 0.001);
        }
    }
}

#[test]
fn short_pages_center_together_and_ink_hits_the_visible_paper() {
    let strip = Size::new(600., 120.);
    for count in [1, 2] {
        let pages = [strip; 2];
        let book = layout(
            ViewMode::Continuous,
            &pages[..count],
            0,
            0.75,
            Size::new(800., 700.),
        );
        let top = if count == 1 { 290. } else { 224. };
        assert_eq!(book.page_area(0).unwrap().y, top);
        let last = book.page_area(count - 1).unwrap();
        assert_eq!(last.bottom(), 700. - top);
        let x = last.x + 40.;
        let y = last.bottom() - 10.;
        let ink = Point::new(40., 110.);
        assert_eq!(book.hit(x, y), Some((count - 1, ink)));
        assert_eq!(book.to_document(count - 1, ink), Some((x, y)));
        assert_eq!(book.hit(x, top - 1.), None);
    }
    let tall = layout(
        ViewMode::Continuous,
        &[strip],
        0,
        0.75,
        Size::new(800., 100.),
    );
    let page = tall.page_area(0).unwrap();
    assert_eq!((page.y, tall.content.height - page.bottom()), (16., 16.));
}
