//! Pins Find's modern amber/coral highlight look.

use super::find_marks::{self, CURRENT, FOCUS_REACH, FOCUS_TIME, GLOW, GLOW_BLUR, MATCH, RING};
use super::{search_match, search_match_ring, tone};
use crate::ui::scheme::contrast_ratio;
use iced::{Color, Rectangle};
use std::time::{Duration, Instant};

fn over(top: Color, below: Color) -> Color {
    Color::from_rgb(
        top.r * top.a + below.r * (1.0 - top.a),
        top.g * top.a + below.g * (1.0 - top.a),
        top.b * top.a + below.b * (1.0 - top.a),
    )
}

#[test]
fn pdf_find_marks_colours_geometry_contrast_and_focus() {
    // 1. Pinned colors, ring, glow, and focus timing.
    assert_eq!(MATCH.into_rgba8(), [245, 165, 36, 112]);
    assert_eq!(CURRENT.into_rgba8(), [224, 79, 46, 117]);
    assert_eq!(RING.into_rgba8(), [184, 58, 29, 242]);
    assert_eq!(GLOW.into_rgba8(), [224, 79, 46, 97]);
    assert_eq!(
        (find_marks::RING_WIDTH, GLOW_BLUR, FOCUS_REACH, FOCUS_TIME),
        (1.5, 10.0, 6.0, Duration::from_millis(200))
    );

    // 2. Snug horizontal cushions & corner rounding (normal, skinny single-letter, high zoom).
    for (input, expect_box, expect_r) in [
        ((100., 200., 60., 12.), (99.25, 200., 61.5, 12.), 2.4),
        ((50., 100., 6., 16.), (49.75, 100., 6.5, 16.), 2.275),
        ((0., 0., 400., 80.), (-0.75, 0., 401.5, 80.), 5.0),
    ] {
        let (m, r) = find_marks::mark(Rectangle::new(
            iced::Point::new(input.0, input.1),
            iced::Size::new(input.2, input.3),
        ));
        assert_eq!((m.x, m.y, m.width, m.height), expect_box);
        assert!((r - expect_r).abs() < 1e-4, "{r} vs {expect_r}");
        if input.2 == 60. {
            let (ring, rr) = find_marks::ring_bounds(m, r, 0.0);
            assert_eq!(
                (
                    ring.x + find_marks::RING_WIDTH,
                    ring.width - 2.0 * find_marks::RING_WIDTH
                ),
                (m.x, m.width)
            );
            assert!((rr - (r + find_marks::RING_WIDTH)).abs() < 1e-4);
        }
    }

    // 3. Legible contrast on white & black pages, with current match distinct from others.
    for (page, ink) in [(Color::WHITE, Color::BLACK), (Color::BLACK, Color::WHITE)] {
        for tint in [MATCH, CURRENT] {
            assert!(contrast_ratio(over(tint, ink), over(tint, page)) >= 4.5);
        }
        assert!(contrast_ratio(over(RING, page), page) >= 3.0);
    }
    assert!(contrast_ratio(over(CURRENT, Color::WHITE), over(MATCH, Color::WHITE)) >= 1.15);

    // 4. Focus animation draws in quickly, settles at 1.0, and holds still under Reduce Motion.
    let start = Instant::now();
    assert_eq!(find_marks::focus(Some(start), start, false), 0.0);
    assert!((find_marks::focus(Some(start), start + FOCUS_TIME / 2, false) - 0.875).abs() < 1e-3);
    assert_eq!(
        find_marks::focus(Some(start), start + FOCUS_TIME, false),
        1.0
    );
    assert_eq!(find_marks::focus(Some(start), start, true), 1.0);
    assert_eq!(find_marks::focus(None, start, false), 1.0);
}

#[test]
fn markdown_find_marks_colours_and_contrast() {
    for (dark, m_hex, c_hex, r_hex) in [
        (false, (0xfde09a, 0), (0xf7b199, 0), (0xb83a1d, 0)),
        (true, (0, 0x694a14), (0, 0x993b24), (0, 0xff8c69)),
    ] {
        let theme =
            crate::ui::scheme::theme("Find".into(), Color::from_rgb8(184, 87, 59), dark, true);
        let scheme = crate::ui::Scheme::of(&theme);
        assert_eq!(search_match(&theme, false), tone(&theme, m_hex.0, m_hex.1));
        assert_eq!(search_match(&theme, true), tone(&theme, c_hex.0, c_hex.1));
        assert_eq!(search_match_ring(&theme), tone(&theme, r_hex.0, r_hex.1));
        let body = tone(&theme, 0x2e3238, 0xe1e3e8);
        assert!(contrast_ratio(body, search_match(&theme, true)) >= 4.5);
        for page in [scheme.surface, scheme.surface_container_low] {
            assert!(contrast_ratio(search_match_ring(&theme), page) >= 3.0);
        }
    }
}
