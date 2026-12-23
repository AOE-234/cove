use super::*;

#[test]
fn an_unavailable_mac_symbol_draws_the_requested_icon_instead_of_a_blank() {
    use crate::ui::Icon;
    use iced::advanced::renderer::Headless;
    use iced_runtime::user_interface::UserInterface;

    for font in fonts() {
        font_system().write().unwrap().load_font(font);
    }
    let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
        crate::ui::font::TEXT,
        iced::Pixels(16.),
        Some("tiny-skia"),
    ))
    .unwrap();
    let mut render = |name, fallback| {
        let mut ui = UserInterface::build(
            sf_symbol::<()>(name, fallback, 14., 16, false, SymbolTint::Ink),
            Size::new(16., 16.),
            Default::default(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &Theme::Light,
            &renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        renderer.screenshot(Size::new(32, 32), 2., Color::WHITE)
    };
    let missing = "prev.nonexistent.symbol.test";
    let plus = render(missing, Icon::Add);
    let minus = render(missing, Icon::Remove);
    for pixels in [&plus, &minus] {
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] < 180)
                .count()
                > 10
        );
    }
    assert!(plus != minus);
    assert!(render("checkmark", Icon::Add) == render("checkmark", Icon::Remove));
}

fn line(mask: &[u8]) -> f32 {
    let (w, h) = (mask[0] as usize, mask[1] as usize);
    let at = |x: usize, y: usize| mask[2 + y * w + x] as f32;
    let mut runs = vec![];
    let mut scan = |values: &mut dyn Iterator<Item = f32>| {
        let mut sum = 0.;
        for v in values.chain(std::iter::once(0.)) {
            if v > 10. {
                sum += v;
            } else if sum > 0. {
                runs.push(sum / 255.);
                sum = 0.;
            }
        }
    };
    for y in 0..h {
        scan(&mut (0..w).map(|x| at(x, y)));
    }
    for x in 0..w {
        scan(&mut (0..h).map(|y| at(x, y)));
    }
    runs.retain(|&r| r > 0.8);
    runs.sort_by(f32::total_cmp);
    runs[runs.len() * 3 / 10] / 2.
}

fn ink_box(mask: &[u8]) -> (usize, usize, usize) {
    let (w, h) = (mask[0] as usize, mask[1] as usize);
    let solid = |x: usize, y: usize| mask[2 + y * w + x] > 40;
    let rows: Vec<_> = (0..h).filter(|&y| (0..w).any(|x| solid(x, y))).collect();
    let cols: Vec<_> = (0..w).filter(|&x| (0..h).any(|y| solid(x, y))).collect();
    let (top, bottom) = (rows[0], *rows.last().unwrap());
    (
        bottom - top + 1,
        cols.last().unwrap() - cols[0] + 1,
        top + bottom,
    )
}

#[test]
fn window_and_zoom_icons_match_pinned_stroke_weight_size_and_centre() {
    for (glyph, round_five_line, (height, width, centre)) in [
        (Glyph::Sidebar, 1.72, (33_usize, 41_usize, 68_usize)),
        (Glyph::Back, 2.23, (31, 18, 68)),
        (Glyph::Forward, 2.25, (32, 18, 69)),
        (Glyph::Search, 1.20, (28, 27, 69)),
        (Glyph::Assistant, 1.49, (39, 41, 66)),
        (Glyph::Width, 1.45, (35, 34, 70)),
        (Glyph::Page, 1.45, (35, 34, 70)),
        (Glyph::Rotate, 1.94, (39, 33, 64)),
        (Glyph::RotateLeft, 1.94, (39, 33, 64)),
        (Glyph::Pen, 2.42, (36, 36, 69)),
        (Glyph::Info, 1.59, (38, 38, 67)),
        (Glyph::Share, 1.48, (42, 34, 63)),
        (Glyph::Bookmark, 1.49, (42, 26, 67)),
        (Glyph::Undo, 1.74, (36, 36, 69)),
        (Glyph::Redo, 1.74, (36, 36, 69)),
    ] {
        let mask = glyph.mask(BarScale::Windowed).expect("window mask");
        let now = line(mask);
        assert!(
            now <= 0.85 * round_five_line,
            "{glyph:?}: {now} vs {round_five_line}"
        );
        assert!(
            (0.90..=1.45).contains(&now)
                || matches!(glyph, Glyph::Back | Glyph::Forward | Glyph::Pen),
            "{glyph:?}: {now} pt"
        );
        let (h, w, c) = ink_box(mask);
        assert!(
            height.abs_diff(h) <= 3 && width.abs_diff(w) <= 3 && centre.abs_diff(c) <= 3,
            "{glyph:?}"
        );
    }
    assert!(ink_box(Glyph::More.mask(BarScale::Windowed).unwrap()).0 < 9);
    for glyph in [Glyph::ZoomOut, Glyph::ZoomIn] {
        let mask = glyph.mask(BarScale::Windowed).expect("window mask");
        let (h, _, c) = ink_box(mask);
        assert!(
            h.abs_diff(40) <= 2 && c.abs_diff(67) <= 2 && (1.0..=1.55).contains(&line(mask)),
            "{glyph:?}"
        );
    }
}

#[test]
fn document_reading_text_controls_hints_and_muted_tones_meet_design_contrast() {
    for dark in [false, true] {
        let theme =
            crate::ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
        let scheme = crate::ui::Scheme::of(&theme);
        let (bar_bg, page_bg, code, well, menu) = (
            scheme.chrome,
            scheme.surface_container_low,
            scheme.surface_container_highest,
            field(&theme),
            menu_fill(&theme),
        );
        let body = tone(&theme, 0x2e3238, 0xe1e3e8);
        for (label, fg, bg) in [
            ("body", body, page_bg),
            ("heading", title(&theme), bar_bg),
            ("subtitle", paper_hint(&theme), bar_bg),
            ("outline", ink(&theme), bar_bg),
            (
                "selected outline",
                document::link(&theme),
                document::selected(&theme),
            ),
            ("link", document::link(&theme), page_bg),
            ("search", field_hint(&theme), well),
            ("code", body, code),
            ("code comments", field_hint(&theme), code),
            (
                "primary cta",
                cta_ink(&theme),
                cta_fill(&theme, button::Status::Active),
            ),
            ("accent badge", scheme.on_primary, accent(&theme)),
            (
                "current match",
                search_match_ink(&theme),
                search_match(&theme, true),
            ),
            ("other matches", body, search_match(&theme, false)),
            ("table header", title(&theme), well),
            ("menu item", ink(&theme), menu),
            ("menu labels", document::menu_hint(&theme), menu),
            ("stepper", title(&theme), well),
            ("selected number", title(&theme), selection_fill(&theme)),
        ] {
            let ratio = crate::ui::scheme::contrast_ratio(fg, bg);
            assert!(ratio >= 4.5, "{label}, dark={dark}: {ratio:.3}");
        }
        assert_eq!(
            muted(&theme),
            if dark {
                Color::from_rgb8(0x65, 0x5e, 0x57)
            } else {
                Color::from_rgb8(0xa2, 0x99, 0x8e)
            }
        );
    }
}
