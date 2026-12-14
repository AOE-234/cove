//! Pins Find's look (wish 185). The reader, 10 Dec: "okay this sucks... we need to
//! drastically improve finding and never have these", then "also i want to
//! make the highlights look very cool and openai claude modern highlight
//! finding please". The marks below are the look built for that: soft
//! rounded tints, the current match set apart in amber with a ring and a
//! glow that draws in. Change these numbers only when the reader asks for a
//! different look.

use std::time::{Duration, Instant};

use iced::{Color, Rectangle};

use super::find_marks::{self, CURRENT, FOCUS_REACH, FOCUS_TIME, GLOW, GLOW_BLUR, MATCH, RING};
use super::{search_match, search_match_ink, search_match_ring, tone};

fn rgba(color: Color) -> (u8, u8, u8, u8) {
    let [r, g, b, a] = color.into_rgba8();
    (r, g, b, a)
}

fn over(top: Color, below: Color) -> Color {
    Color::from_rgb(
        top.r * top.a + below.r * (1.0 - top.a),
        top.g * top.a + below.g * (1.0 - top.a),
        top.b * top.a + below.b * (1.0 - top.a),
    )
}

fn luminance(color: Color) -> f64 {
    let linear = |channel: f32| {
        let c = f64::from(channel);
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn theme(dark: bool) -> iced::Theme {
    crate::ui::scheme::theme("Find".into(), Color::from_rgb8(184, 87, 59), dark, true)
}

#[test]
fn pdf_marks_keep_their_colours() {
    assert_eq!(rgba(MATCH), (245, 165, 36, 112));
    assert_eq!(rgba(CURRENT), (224, 79, 46, 117));
    assert_eq!(rgba(RING), (184, 58, 29, 242));
    assert_eq!(rgba(GLOW), (224, 79, 46, 97));
    assert_eq!(find_marks::RING_WIDTH, 1.5);
    assert_eq!(GLOW_BLUR, 10.0);
    assert_eq!(FOCUS_REACH, 6.0);
    assert_eq!(FOCUS_TIME, Duration::from_millis(320));
}

#[test]
fn pdf_marks_sit_snugly_round_the_words_with_soft_ends() {
    // Wish #213: a tiny sub-pixel horizontal cushion (<= 0.75 pt) keeps the
    // box from clipping its own letter edges without reaching neighboring
    // letters; vertical bounds stay flush and the current ring sits outside
    // the fill so its border never cuts into the matched word.
    let (mark, radius) = find_marks::mark(Rectangle::new(
        iced::Point::new(100.0, 200.0),
        iced::Size::new(60.0, 12.0),
    ));
    assert_eq!((mark.x, mark.y), (99.25, 200.0));
    assert_eq!((mark.width, mark.height), (61.5, 12.0));
    assert!((radius - 2.4).abs() < 1e-4, "{radius}");
    let (ring, ring_radius) = find_marks::ring_bounds(mark, radius, 0.0);
    assert_eq!(ring.x + find_marks::RING_WIDTH, mark.x);
    assert_eq!(ring.width - 2.0 * find_marks::RING_WIDTH, mark.width);
    assert!((ring_radius - (radius + find_marks::RING_WIDTH)).abs() < 1e-4);
    // Skinny single-letter match gets at most 0.25 pt cushion and stays clear.
    let (thin, thin_radius) = find_marks::mark(Rectangle::new(
        iced::Point::new(50.0, 100.0),
        iced::Size::new(6.0, 16.0),
    ));
    assert_eq!((thin.x, thin.y, thin.width, thin.height), (49.75, 100.0, 6.5, 16.0));
    assert!((thin_radius - 2.275).abs() < 1e-4, "{thin_radius}");
    // At high zoom horizontal cushion caps at 0.75 pt (not 4 pt) and rounding caps at 5 pt.
    let (mark, radius) = find_marks::mark(Rectangle::new(
        iced::Point::ORIGIN,
        iced::Size::new(400.0, 80.0),
    ));
    assert_eq!((mark.x, mark.y, mark.width, mark.height), (-0.75, 0.0, 401.5, 80.0));
    assert_eq!(radius, 5.0);
}

#[test]
fn pdf_marks_leave_words_legible_on_white_and_black_pages() {
    for page in [Color::WHITE, Color::BLACK] {
        let ink = if page == Color::WHITE {
            Color::BLACK
        } else {
            Color::WHITE
        };
        for tint in [MATCH, CURRENT] {
            let ratio = contrast(over(tint, ink), over(tint, page));
            assert!(ratio >= 4.5, "words under {tint:?} on {page:?}: {ratio:.2}");
        }
        let ring = contrast(over(RING, page), page);
        assert!(ring >= 3.0, "ring on {page:?}: {ring:.2}");
    }
    // The current match stands apart from the others on white paper.
    let apart = contrast(over(CURRENT, Color::WHITE), over(MATCH, Color::WHITE));
    assert!(apart >= 1.15, "{apart:.3}");
}

#[test]
fn the_focus_draws_in_quickly_then_settles_and_holds_still_when_motion_is_reduced() {
    let start = Instant::now();
    assert_eq!(find_marks::focus(Some(start), start, false), 0.0);
    let half = find_marks::focus(Some(start), start + FOCUS_TIME / 2, false);
    assert!((half - 0.875).abs() < 1e-3, "{half}");
    assert_eq!(find_marks::focus(Some(start), start + FOCUS_TIME, false), 1.0);
    assert_eq!(find_marks::focus(Some(start), start, true), 1.0);
    assert_eq!(find_marks::focus(None, start, false), 1.0);
}

#[test]
fn markdown_marks_keep_their_colours_and_contrast() {
    let light = theme(false);
    let dark = theme(true);
    assert_eq!(search_match(&light, false), tone(&light, 0xfde09a, 0));
    assert_eq!(search_match(&light, true), tone(&light, 0xf7b199, 0));
    assert_eq!(search_match_ring(&light), tone(&light, 0xb83a1d, 0));
    assert_eq!(search_match(&dark, false), tone(&dark, 0, 0x694a14));
    assert_eq!(search_match(&dark, true), tone(&dark, 0, 0x993b24));
    assert_eq!(search_match_ring(&dark), tone(&dark, 0, 0xff8c69));
    assert_eq!(crate::markdown::find::MARK_RADIUS, 3.0);
    assert_eq!(crate::markdown::find::RING_WIDTH, 1.0);
    for theme in [&light, &dark] {
        let scheme = crate::ui::Scheme::of(theme);
        let current = search_match(theme, true);
        let ink = contrast(search_match_ink(theme), current);
        assert!(ink >= 4.5, "current match text: {ink:.2}");
        for page in [scheme.surface, scheme.surface_container_low] {
            let ring = contrast(search_match_ring(theme), page);
            assert!(ring >= 3.0, "ring against the page: {ring:.2}");
        }
    }
}
