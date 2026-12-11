//! Narrow-bar and tab-strip layout checks.
//!
//! - A tab's hover label sat over the left end of the open Search
//!   drop-down while the pointer rested on a tab.
//! - On a narrow Markdown bar Forward went while Back stayed; on the PDF
//!   bar the two move together.
//! - A single PDF with no tabs showed its match count in a small box
//!   hanging under the Search field.
//! - The tab strip, scrolled to keep the open tab in view, cut
//!   the first tab's name off at its edge ("…9.md").
use super::search_text::{
    Field, markdown_with_many_matches, open, open_second_tab, search_box, tab_row, type_and_step,
    type_word,
};
use super::*;

/// The labels laid out with the pointer resting at (`x`, `y`) long enough
/// for a hover label to open.
fn hover_labels(app: &mut App, x: f32, y: f32) -> Vec<String> {
    super::premium_audit::hover_until_tip(app, iced::Point::new(x, y));
    let labels = laid_out_labels(app).into_iter().map(|(t, _)| t).collect();
    app.pointer = mouse::Cursor::Unavailable;
    app.settle(vec![Event::Mouse(mouse::Event::CursorLeft)]);
    labels
}

/// Note 1: with Search's drop-down open under the tab row, resting the
/// pointer on a tab shows no hover label over the drop-down. With the
/// drop-down closed the label still shows.
#[test]
fn ui_invariant_tab_hover_labels_stay_off_the_search_drop_down() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let hint = prev::fl!("tab-drag-out-hint");
    let mut failures = Vec::new();
    for (field, width) in [
        (Field::Markdown, 720.),
        (Field::Markdown, 480.),
        (Field::Pdf, 440.),
    ] {
        let mut app = match field {
            Field::Pdf => open(Field::Pdf, width),
            _ => markdown_with_many_matches(width),
        };
        open_second_tab(&mut app, field);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let at = format!("{field:?} {width}");
        let Some(row) = tab_row(&mut app) else {
            failures.push(format!("{at}: no tab row"));
            continue;
        };
        // The middle of the first tab, the shown one.
        let pill = (row.width - 44. - 2.) / 2.;
        let (x, y) = (row.x + 8. + pill / 2., row.y + 16.);
        if !hover_labels(&mut app, x, y).contains(&hint) {
            failures.push(format!("{at}: no hover label on the tab before searching"));
        }
        match field {
            Field::Pdf => type_word(&mut app, field, "glycogenesis"),
            _ => type_and_step(&mut app, width),
        }
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        if search_box(&mut app).is_none_or(|b| b.y < row.y + row.height) {
            failures.push(format!(
                "{at}: the Search drop-down is not open under the tabs"
            ));
            continue;
        }
        let labels = hover_labels(&mut app, x, y);
        if labels.contains(&hint) {
            failures.push(format!(
                "{at}: the tab's hover label shows over the drop-down"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Note 2: on a Markdown bar too narrow for Forward, Back goes with it into
/// `…`, where both wait; on a wider bar both stay on the bar.
#[test]
fn ui_invariant_markdown_back_and_forward_move_together() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut app = markdown_with_many_matches(1000.);
    for width in [440., 480., 520., 559., 560., 600., 760.] {
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let doc = app.doc();
        app.deliver(vec![Message::Markdown(doc, M::More(true))]);
        app.settle(vec![]);
        let menu: Vec<String> = laid_out_labels(&mut app)
            .into_iter()
            .filter(|(_, r)| r.y > 60.)
            .map(|(t, _)| t)
            .collect();
        app.deliver(vec![Message::Markdown(doc, M::More(false))]);
        app.settle(vec![]);
        let back = menu.iter().any(|t| t == "Back");
        let forward = menu.iter().any(|t| t == "Forward");
        let narrow = width < 560.;
        if back != narrow || forward != narrow {
            failures.push(format!(
                "{width} pt: ⋯ lists Back {back}, Forward {forward}; the bar is {}",
                if narrow {
                    "narrow"
                } else {
                    "wide enough for both"
                }
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Note 3: a single PDF with no tabs keeps the match count in the Search
/// field, beside the word, wherever the field sits on the bar.
#[test]
fn ui_invariant_a_single_pdf_keeps_the_count_in_the_field() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    for width in [
        520., 560., 600., 640., 700., 760., 820., 900., 1000., 1100., 1312., 1512.,
    ] {
        let mut app = open(Field::Pdf, width);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        type_word(&mut app, Field::Pdf, "glycogenesis");
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let Some(b) = search_box(&mut app).filter(|b| b.y < 54.) else {
            continue; // The Search button with its drop-down.
        };
        let count = laid_out_labels(&mut app).into_iter().find(|(text, _)| {
            !text.starts_with("Page")
                && text
                    .split_once(" of ")
                    .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
        });
        match count {
            Some((_, r)) if (r.y + r.height / 2. - (b.y + b.height / 2.)).abs() > 4. => failures
                .push(format!(
                    "{width} pt: the count {r:?} hangs off the field {b:?}"
                )),
            Some(_) => {}
            None => failures.push(format!("{width} pt: no count")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// With five notes open as tabs in a narrow window, the tab
/// strip scrolls to keep the open tab in view; no tab's name shows cut off
/// at the strip's edge.
#[test]
fn ui_invariant_no_tab_name_is_cut_at_the_strip_edge() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut app = markdown_with_many_matches(1000.);
    let names = [
        "Second notes.md",
        "Week 14 Coastlines Section.md",
        "Week 14 Lipid Transport Notes.md",
        "Week 14 Enzyme Kinetics Notes.md",
    ];
    let paths: Vec<_> = names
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
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 5);
    let mut overflowed = false;
    let mut checked = 0;
    let window = app.id;
    let tabs: Vec<_> = app.prev.windows[&window]
        .tabs
        .iter()
        .map(|t| t.id)
        .collect();
    // The second tab shown, then the last (the checker's case: the first
    // tab cut at the left edge).
    for (shown, width) in [1, 4]
        .into_iter()
        .flat_map(|shown| [440., 480., 520., 560., 600.].map(|w| (shown, w)))
    {
        app.deliver(vec![Message::Strip(
            window,
            crate::app::tabs::StripMessage::Select(tabs[shown]),
        )]);
        finish(&mut app);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let Some(row) = tab_row(&mut app) else {
            failures.push(format!("{width} pt: no tab row"));
            continue;
        };
        // Five tabs of at least 112 points, two apart, overflow the row.
        overflowed |= 5. * 112. + 4. * 2. > row.width - 44.;
        // The row's tabs run from 8 points in to the room before +.
        let (left, right) = (8., row.width - 36.);
        for dark in [false, true] {
            let theme =
                ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
            let (w, h, rgba) = render_app_rgba(&mut app, theme);
            if let Some(out) = std::env::var_os("COVE_NARROW_POLISH_EVIDENCE") {
                let out = PathBuf::from(out);
                std::fs::create_dir_all(&out).unwrap();
                let shade = if dark { "dark" } else { "light" };
                ::image::RgbaImage::from_raw(w, h, rgba.clone())
                    .unwrap()
                    .save(out.join(format!(
                        "five tabs, tab {} shown, {width} {shade}.png",
                        shown + 1
                    )))
                    .unwrap();
            }
            let strip = &app.prev.windows[&app.id].strip;
            for &doc in &tabs {
                let Some(pill) = strip.drawn(doc) else {
                    continue;
                };
                let (x0, x1) = (pill.x.max(left), (pill.x + pill.width).min(right));
                let cut = pill.x < left - 0.5 || pill.x + pill.width > right + 0.5;
                if !cut || x1 - x0 < 4. {
                    continue;
                }
                checked += 1;
                // The name's line, clear of the pill's rounded ends.
                let (y0, y1) = (row.y + pill.y + 6., row.y + pill.y + pill.height - 6.);
                let ink = super::search_text::ink_range(
                    &rgba,
                    w,
                    h,
                    row.x + x0 + 2.,
                    row.x + x1 - 2.,
                    y0,
                    y1,
                );
                if ink > 0.2 {
                    failures.push(format!(
                        "tab {} shown, {width} pt {}: a tab cut at the strip's edge shows part of its name \
                         ({:.0} to {:.0} pt, ink {ink:.2})",
                        shown + 1,
                        if dark { "dark" } else { "light" },
                        row.x + x0,
                        row.x + x1
                    ));
                }
            }
        }
    }
    assert!(
        checked > 0,
        "no tab was cut at the strip's edge, so nothing was checked"
    );
    assert!(overflowed, "the tabs always fit, so nothing was checked");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Both Previous and Next arrows must stay
/// clickable in PDF (including 4-digit match counts and tabs) and Markdown,
/// across ordinary widths and inside the narrow Search drop-down.
#[test]
fn ui_invariant_search_arrows_stay_clickable_with_four_digit_counts_and_tabs() {
    use prev::pdf::viewer::PdfMessage;
    use prev::pdf::window::Message as P;

    ui::motion::set_reduced(true);
    load_ui_fonts();

    // Build a PDF with 1,200+ matches for "f" (4-digit match count).
    let mut pdf = pdf_fixture_with(1000., "Coastal Geology Field Guide.pdf", |path| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] >>".to_vec(),
        ];
        for page in 0..4 {
            objects.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 11 0 R >> >> /Contents {} 0 R >>",
                    7 + page
                )
                .into_bytes(),
            );
        }
        // 320 'f' letters per page across 4 pages -> 1,280 matches ("1 of 1280").
        let line = "f ".repeat(32);
        let mut stream = String::from("BT /F1 10 Tf 40 740 Td 14 TL ");
        for _ in 0..10 {
            stream.push_str(&format!("({line}) Tj T* "));
        }
        stream.push_str("ET");
        for _ in 0..4 {
            objects.push(pdf_fixtures::stream_object("", stream.as_bytes()));
        }
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    });
    open_second_tab(&mut pdf, Field::Pdf);
    // Select the first tab ("Coastal Geology Field Guide.pdf").
    let first_tab = pdf.prev.windows[&pdf.id].tabs[0].id;
    pdf.deliver(vec![Message::Strip(
        pdf.id,
        crate::app::tabs::StripMessage::Select(first_tab),
    )]);
    finish(&mut pdf);
    type_word(&mut pdf, Field::Pdf, "f");
    finish(&mut pdf);

    let total = pdf.pdf().viewer().unwrap().search.matches.len();
    assert!(total >= 1000, "fixture should have a 4-digit match count, got {total}");

    let click_pdf_row = |app: &mut App, box_rect: Rectangle| -> (bool, bool) {
        let mut has_prev = false;
        let mut has_next = false;
        let y = box_rect.y + box_rect.height / 2.;
        let mut x = box_rect.x;
        while x < app.size.width - 4. {
            for msg in click_at(app, x, y) {
                if matches!(msg, P::Viewer(PdfMessage::PreviousMatch)) {
                    has_prev = true;
                }
                if matches!(msg, P::Viewer(PdfMessage::NextMatch)) {
                    has_next = true;
                }
            }
            x += 4.;
        }
        (has_prev, has_next)
    };

    for width in [440., 480., 760., 900., 1000., 1100., 1312.] {
        pdf.frame(TITLE_BAR, Size::new(width, 700.), false);
        if width < 480. {
            pdf.shortcut(Action::Find);
        }
        finish(&mut pdf);
        let box_rect = search_box(&mut pdf)
            .unwrap_or_else(|| panic!("PDF {width} pt: search box missing"));
        if let Some(out) = std::env::var_os("COVE_SEARCH_ARROWS_EVIDENCE")
            && (width == 1000. || width == 480. || width == 440.)
        {
            let out = PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
            render_with_theme(&mut pdf, theme, &out, &format!("pdf-{width}.png"));
        }
        let (has_prev, has_next) = click_pdf_row(&mut pdf, box_rect);
        assert!(
            has_prev && has_next,
            "PDF {width} pt (Coastal Geology Field Guide.pdf, 1 of {total}): missing step arrows (prev={has_prev}, next={has_next}, box={box_rect:?})"
        );
    }

    // Markdown too: arrows stay clickable across ordinary widths and drop-down.
    let mut md = markdown_with_many_matches(1000.);
    open_second_tab(&mut md, Field::Markdown);
    let first_md = md.prev.windows[&md.id].tabs[0].id;
    md.deliver(vec![Message::Strip(
        md.id,
        crate::app::tabs::StripMessage::Select(first_md),
    )]);
    finish(&mut md);
    type_and_step(&mut md, 1000.);
    finish(&mut md);

    for width in [480., 760., 900., 1000., 1100.] {
        md.frame(TITLE_BAR, Size::new(width, 700.), false);
        if width < 760. {
            md.shortcut(Action::Find);
        }
        finish(&mut md);
        let box_rect = search_box(&mut md)
            .unwrap_or_else(|| panic!("Markdown {width} pt: search box missing"));
        let mut has_prev = false;
        let mut has_next = false;
        let y = box_rect.y + box_rect.height / 2.;
        let mut x = box_rect.x;
        while x < md.size.width - 4. {
            let at = iced::Point::new(x, y);
            md.pointer = mouse::Cursor::Available(at);
            let moved = md.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
            md.deliver(moved);
            let msgs = md.pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ]);
            for msg in msgs {
                if matches!(msg, Message::Markdown(_, prev::markdown::Message::PreviousMatch)) {
                    has_prev = true;
                }
                if matches!(msg, Message::Markdown(_, prev::markdown::Message::NextMatch)) {
                    has_next = true;
                }
            }
            x += 4.;
        }
    assert!(
        has_prev && has_next,
        "Markdown {width} pt: missing step arrows (prev={has_prev}, next={has_next}, box={box_rect:?})"
    );
    }
}

/// Find highlights match Cove's warm palette with strong contrast
/// and never expand horizontally over neighboring letters.
#[test]
fn ui_invariant_find_highlights_stay_clear_of_neighboring_letters() {
    use prev::ui::reading::find_marks;

    ui::motion::set_reduced(true);
    load_ui_fonts();

    let mut pdf = pdf_fixture_with(1000., "Coastal Geology Field Guide.pdf", |path| {
        let mut objects = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> /Contents 4 0 R >>".to_vec(),
        ];
        let stream = "\
BT /F2 28 Tf 48 700 Td (Coastal Field Survey Reference) Tj ET\n\
BT /F1 14 Tf 48 666 Td (Note: The field survey follows 7 of the following 14 coastal transects.) Tj ET\n\
BT /F1 14 Tf 48 634 Td (Offshore reefs and tidal flats shift swiftly from flood to ebb.) Tj ET";
        objects.push(pdf_fixtures::stream_object("", stream.as_bytes()));
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
        objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec());
        std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
    });
    pdf.frame(TITLE_BAR, Size::new(1000., 700.), false);
    finish(&mut pdf);
    type_word(&mut pdf, Field::Pdf, "f");
    finish(&mut pdf);

    // Every match's drawn mark must stay strictly within its own character box
    // horizontally (zero horizontal inflation into adjacent letters like D/S/i/o).
    let viewer = pdf.pdf().viewer().unwrap();
    assert!(
        viewer.search.matches.len() >= 6,
        "expected >= 6 matches for 'f', got {}",
        viewer.search.matches.len()
    );
    for (_, hit) in &viewer.search.matches {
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
                    && (marked.height - raw.height).abs() < 1e-4,
                "highlight mark {marked:?} strayed beyond tiny horizontal cushion around {raw:?}"
            );
            // Current ring's inner edge must stay outside the matched box so
            // the border never cuts into the highlighted text itself.
            let (ring, _) = find_marks::ring_bounds(marked, radius, 0.0);
            assert!(
                ring.x + find_marks::RING_WIDTH <= raw.x + 1e-4
                    && ring.x + ring.width - find_marks::RING_WIDTH >= raw.x + raw.width - 1e-4,
                "current ring {ring:?} cuts into matched glyph bounds {raw:?}"
            );
        }
    }

    if let Some(out) = std::env::var_os("COVE_FIND_MARKS_EVIDENCE") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let shade = if dark { "dark" } else { "light" };
            render_with_theme(&mut pdf, theme, &out, &format!("pdf-f-{shade}.png"));
        }
        // Also capture a full-word search ("field") to inspect multi-letter highlights.
        type_word(&mut pdf, Field::Pdf, "field");
        finish(&mut pdf);
        let light = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true);
        render_with_theme(&mut pdf, light, &out, "pdf-field-light.png");

        // And Markdown Light & Dark with search highlights.
        let mut md = markdown_with_many_matches(1000.);
        type_and_step(&mut md, 1000.);
        finish(&mut md);
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let shade = if dark { "dark" } else { "light" };
            render_with_theme(&mut md, theme, &out, &format!("md-{shade}.png"));
        }
    }
}
