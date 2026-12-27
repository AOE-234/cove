//! Narrow-window polish and  tab hover labels clear
//! search dropdown, Back/Forward move together, inline single-PDF count, no
//! clipped tab names at strip edge, 4-digit Find arrows, and crisp Find marks.
use super::search_text::{
    Field, markdown_with_many_matches, open, open_second_tab, search_box, tab_row, type_and_step,
    type_word,
};
use super::*;

fn hover_labels(app: &mut App, x: f32, y: f32) -> Vec<String> {
    hover_until_tip(app, iced::Point::new(x, y));
    let labels = laid_out_labels(app).into_iter().map(|(t, _)| t).collect();
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
    labels
}

#[test]
fn ui_invariant_narrow_search_dropdown_back_forward_and_single_pdf_count() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let hint = prev::fl!("tab-drag-out-hint");
    let mut failures = Vec::new();

    // 1. Tab hover labels stay off the Search dropdown.
    for (field, width) in [
        (Field::Markdown, 720.),
        (Field::Markdown, 480.),
        (Field::Pdf, 440.),
    ] {
        let mut app = if field == Field::Pdf {
            open(Field::Pdf, width)
        } else {
            markdown_with_many_matches(width)
        };
        open_second_tab(&mut app, field);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let row = tab_row(&mut app).expect("tab row");
        let (x, y) = (row.x + 8. + (row.width - 46.) / 4., row.y + 16.);
        if !hover_labels(&mut app, x, y).contains(&hint) {
            failures.push(format!(
                "{field:?} {width}: no hover label before searching"
            ));
        }
        if field == Field::Pdf {
            type_word(&mut app, field, "glycogenesis");
        } else {
            type_and_step(&mut app, width);
        }
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        if search_box(&mut app).is_none_or(|b| b.y < row.y + row.height) {
            failures.push(format!("{field:?} {width}: dropdown not below tabs"));
        } else if hover_labels(&mut app, x, y).contains(&hint) {
            failures.push(format!("{field:?} {width}: tab hover over dropdown"));
        }
    }

    // 2. Markdown Back & Forward move into More together below 560pt.
    let mut md = markdown_with_many_matches(1000.);
    for width in [440., 480., 520., 559., 560., 600., 760.] {
        md.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut md);
        md.send_markdown(M::More(true));
        let menu: Vec<_> = laid_out_labels(&mut md)
            .into_iter()
            .filter(|(_, r)| r.y > 60.)
            .map(|(t, _)| t)
            .collect();
        md.send_markdown(M::More(false));
        let narrow = width < 560.;
        if menu.iter().any(|t| t == "Back") != narrow
            || menu.iter().any(|t| t == "Forward") != narrow
        {
            failures.push(format!("Back/Forward mismatch at {width} pt"));
        }
    }

    // 3. Single PDF keeps match count inline across all widths.
    let mut app = open(Field::Pdf, 1728.);
    app.frame(TITLE_BAR, Size::new(1728., 700.), false);
    finish(&mut app);
    type_word(&mut app, Field::Pdf, "glycogenesis");
    for width in [
        520., 560., 600., 640., 700., 760., 820., 900., 1000., 1100., 1200., 1220., 1240., 1260.,
        1280., 1312., 1440., 1512., 1600., 1728.,
    ] {
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let Some(b) = search_box(&mut app).filter(|b| b.y < 54.) else {
            failures.push(format!("single PDF {width} pt: no search field in the bar"));
            continue;
        };
        let count = laid_out_labels(&mut app).into_iter().find(|(t, _)| {
            !t.starts_with("Page")
                && t.split_once(" of ")
                    .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
        });
        if !matches!(count, Some((_, r)) if (r.center_y() - b.center_y()).abs() <= 4.) {
            failures.push(format!(
                "single PDF {width} pt: bad count {count:?} vs {b:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn ui_invariant_no_tab_name_is_cut_at_the_strip_edge() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut app = markdown_with_many_matches(1000.);
    let paths: Vec<_> = [
        "Second notes.md",
        "Week 14 Coastlines Section.md",
        "Week 14 Coastal Current Notes.md",
        "Week 14 Sediment Survey Notes.md",
    ]
    .iter()
    .map(|name| {
        let path = app._dir.path().join(name);
        std::fs::write(&path, "# Notes\n\nGlycogenesis.\n").unwrap();
        path
    })
    .collect();
    app.prev.settings.open_in_tabs = true;
    let task = app.prev.open_paths(paths);
    app.absorb(task);
    finish(&mut app);
    assert_eq!(app.window().tabs.len(), 5);
    let (mut overflowed, mut checked) = (false, 0);
    let tabs: Vec<_> = app.window().tabs.iter().map(|t| t.id).collect();
    for (shown, width) in [1, 4]
        .into_iter()
        .flat_map(|s| [440., 480., 520., 560., 600.].map(|w| (s, w)))
    {
        app.deliver(vec![Message::Strip(
            app.id,
            crate::app::tabs::StripMessage::Select(tabs[shown]),
        )]);
        finish(&mut app);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let row = tab_row(&mut app).expect("tab row");
        overflowed |= 5. * 112. + 8. > row.width - 44.;
        let (left, right) = (8., row.width - 36.);
        for dark in [false, true] {
            let theme =
                ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
            let (w, h, rgba) = render_app_rgba(&mut app, theme);
            for &doc in &tabs {
                let Some(pill) = app.window().strip.drawn(doc) else {
                    continue;
                };
                let (x0, x1) = (pill.x.max(left), (pill.x + pill.width).min(right));
                if !(pill.x < left - 0.5 || pill.x + pill.width > right + 0.5) || x1 - x0 < 4. {
                    continue;
                }
                checked += 1;
                let ink = super::search_text::ink_range(
                    &rgba,
                    w,
                    h,
                    row.x + x0 + 2.,
                    row.x + x1 - 2.,
                    row.y + pill.y + 6.,
                    row.y + pill.y + pill.height - 6.,
                );
                if ink > 0.2 {
                    failures.push(format!(
                        "tab {} {width}pt dark={dark}: ink {ink:.2}",
                        shown + 1
                    ));
                }
            }
        }
    }
    assert!(
        checked > 0 && overflowed && failures.is_empty(),
        "{failures:?}"
    );
}

#[test]
fn ui_invariant_and_213_search_arrows_and_highlight_marks() {
    use prev::pdf::viewer::PdfMessage;
    use prev::ui::reading::find_marks;
    ui::motion::set_reduced(true);
    load_ui_fonts();

    // 1. 4-digit match count + tabs keeps Previous/Next arrows clickable across widths.
    let mut pdf = pdf_fixture_with(1000., "Coastal Geology Field Guide.pdf", |path| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] >>".to_vec(),
        ];
        for page in 0..4 {
            objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 11 0 R >> >> /Contents {} 0 R >>", 7 + page).into_bytes());
        }
        let line = "f ".repeat(32);
        let stream = format!(
            "BT /F1 10 Tf 40 740 Td 14 TL {}ET",
            format!("({line}) Tj T* ").repeat(10)
        );
        for _ in 0..4 {
            objects.push(pdf_fixtures::stream_object("", stream.as_bytes()));
        }
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    });
    open_second_tab(&mut pdf, Field::Pdf);
    type_word(&mut pdf, Field::Pdf, "f");
    finish(&mut pdf);
    assert!(pdf.viewer().search.matches.len() >= 1000);

    for width in [
        440., 480., 760., 900., 1000., 1100., 1200., 1220., 1240., 1260., 1280., 1312., 1440.,
        1600., 1728.,
    ] {
        pdf.frame(TITLE_BAR, Size::new(width, 700.), false);
        if width < 480. {
            pdf.shortcut(Action::Find);
        }
        finish(&mut pdf);
        let b = search_box(&mut pdf).unwrap();
        let (mut prev, mut next, mut x) = (false, false, b.x);
        while x < pdf.size.width - 4. && !(prev && next) {
            for m in click_at(&mut pdf, x, b.center_y()) {
                prev |= matches!(m, P::Viewer(PdfMessage::PreviousMatch));
                next |= matches!(m, P::Viewer(PdfMessage::NextMatch));
            }
            x += 4.;
        }
        assert!(prev && next, "PDF {width} pt: prev={prev} next={next}");
    }

    let mut md = markdown_with_many_matches(1000.);
    open_second_tab(&mut md, Field::Markdown);
    type_and_step(&mut md, 1000.);
    finish(&mut md);
    for width in [480., 760., 900., 1000., 1100.] {
        md.frame(TITLE_BAR, Size::new(width, 700.), false);
        if width < 760. {
            md.shortcut(Action::Find);
        }
        finish(&mut md);
        let b = search_box(&mut md).unwrap();
        let (mut prev, mut next, mut x) = (false, false, b.x);
        while x < md.size.width - 4. && !(prev && next) {
            move_pointer(&mut md, iced::Point::new(x, b.center_y()));
            for m in md.pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ]) {
                prev |= matches!(m, Message::Markdown(_, M::PreviousMatch));
                next |= matches!(m, Message::Markdown(_, M::NextMatch));
            }
            x += 4.;
        }
        assert!(prev && next, "Markdown {width} pt: prev={prev} next={next}");
    }

    // 2. Find highlights stay within tight horizontal cushion and ring clears glyph box.
    let mut marks = pdf_fixture_with(1000., "Coastal Geology Field Guide.pdf", |path| {
        let stream = "\
BT /F2 28 Tf 48 700 Td (Coastal Field Survey Reference) Tj ET\n\
BT /F1 14 Tf 48 666 Td (Note: The field survey follows 7 of the following 14 coastal transects.) Tj ET\n\
BT /F1 14 Tf 48 634 Td (Offshore reefs and tidal flats shift swiftly from flood to ebb.) Tj ET";
        std::fs::write(path, pdf_fixtures::assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>".to_vec(),
            pdf_fixtures::stream_object("", stream.as_bytes()),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec(),
        ])).unwrap();
    });
    marks.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut marks);
    type_word(&mut marks, Field::Pdf, "f");
    finish(&mut marks);
    assert!(marks.viewer().search.matches.len() >= 6);
    for (_, hit) in &marks.viewer().search.matches {
        for quad in &hit.quads {
            let r = quad.bounds();
            let raw = Rectangle::new(
                iced::Point::new(r.x0, r.y0),
                Size::new(r.width(), r.height()),
            );
            let (marked, radius) = find_marks::mark(raw);
            let pad_x = (raw.x - marked.x).max(0.0);
            assert!(
                pad_x <= 0.75 + 1e-4
                    && (marked.width - (raw.width + 2.0 * pad_x)).abs() < 1e-4
                    && (marked.y - raw.y).abs() < 1e-4
                    && (marked.height - raw.height).abs() < 1e-4
            );
            let (ring, _) = find_marks::ring_bounds(marked, radius, 0.0);
            assert!(
                ring.x + find_marks::RING_WIDTH <= raw.x + 1e-4
                    && ring.x + ring.width - find_marks::RING_WIDTH >= raw.x + raw.width - 1e-4
            );
        }
    }
}

/// A name with nothing written under it sits on the 54 pt bar's middle, level
/// with the tools, not above an empty second line.
#[test]
fn ui_invariant_a_photo_name_alone_sits_on_the_bars_middle() {
    const MIDDLE: f32 = 27.;
    let mut wide = photo_app(900.);
    let name = label_bounds(&mut wide, "lab-bench.png").expect("the photo's name");
    let details = label_bounds(&mut wide, "320 × 240 · PNG").expect("its size and format");
    let middle = (name.y + details.y + details.height) / 2.;
    assert!(
        (middle - MIDDLE).abs() <= 1.5,
        "a name over its details is centred on the bar: {name:?} over {details:?}"
    );

    let mut narrow = photo_app(420.);
    assert!(label_bounds(&mut narrow, "320 × 240 · PNG").is_none());
    let name = label_bounds(&mut narrow, "lab-bench.png").expect("the photo's name");
    assert!(
        (name.center_y() - MIDDLE).abs() <= 1.,
        "the name alone sits {:.1} pt from the bar's middle: {name:?}",
        name.center_y() - MIDDLE
    );
}
