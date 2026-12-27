//! Search field fits a 12-letter word
//! across PDF, Markdown and Start at every width, keeps focus while typing,
//! keeps match counts off markup/tab rows, and keeps query across tab switches.
use super::*;
use prev::pdf::viewer::PdfMessage;

const WIDTHS: [f32; 10] = [
    420., 520., 640., 760., 900., 1000., 1100., 1312., 1512., 1920.,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Field {
    Pdf,
    Markdown,
    Start,
}

impl Field {
    fn size(self) -> f32 {
        match self {
            Self::Pdf | Self::Markdown => 15.525,
            Self::Start => 13.,
        }
    }

    fn words(self) -> [&'static str; 2] {
        match self {
            Self::Pdf | Self::Start => ["glycogenesis", "photorespire"],
            Self::Markdown => ["deceleration", "glycogenesis"],
        }
    }
}

pub(super) fn open(field: Field, width: f32) -> App {
    load_ui_fonts();
    match field {
        Field::Pdf => pdf_fixture_with(width, "Week 9 Lab Report - Student 14.pdf", |path| {
            let mut objects = vec![
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] >>".to_vec(),
            ];
            for page in 0..3 {
                objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 9 0 R >> >> /Contents {} 0 R >>", 6 + page).into_bytes());
            }
            for page in 1..=3 {
                objects.push(pdf_fixtures::stream_object(
                    "",
                    format!("BT /F1 18 Tf 72 700 Td (Glycogenesis, page {page}.) Tj ET").as_bytes(),
                ));
            }
            objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
            std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
        }),
        Field::Markdown => App::open_with(
            "Reading notes week 9.md",
            |p| std::fs::write(p, SAMPLE_MD).unwrap(),
            held,
        ),
        Field::Start => start_app(width, true),
    }
}

pub(super) fn type_word(app: &mut App, field: Field, word: &str) {
    match field {
        Field::Pdf => {
            app.shortcut(Action::Find);
            app.tell_pdf(PdfMessage::SearchChanged(word.into()));
        }
        Field::Markdown => {
            app.shortcut(Action::Find);
            app.send_markdown(M::SearchChanged(word.into()));
        }
        Field::Start => app.send(Message::StartQuery(app.id, word.into())),
    }
    done(app, field);
}

pub(super) fn done(app: &mut App, field: Field) {
    if field == Field::Start {
        app.settle(vec![]);
    } else {
        finish(app);
    }
}

pub(super) fn measure(content: &str, size: f32) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self as layout, Paragraph as _};
    Paragraph::with_text(layout::Text {
        content,
        bounds: Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font: ui::font::TEXT,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: layout::Shaping::Advanced,
        wrapping: layout::Wrapping::None,
    })
    .min_width()
}

pub(super) fn ink_range(rgba: &[u8], w: u32, h: u32, x0: f32, x1: f32, y0: f32, y1: f32) -> f32 {
    let px = |v: f32, max: u32| ((v * 2.).round().max(0.) as u32).min(max);
    let (mut lo, mut hi) = (1f32, 0f32);
    for y in px(y0, h)..px(y1, h) {
        for x in px(x0, w)..px(x1, w) {
            let i = ((y * w + x) * 4) as usize;
            let l = (0.2126 * f32::from(rgba[i])
                + 0.7152 * f32::from(rgba[i + 1])
                + 0.0722 * f32::from(rgba[i + 2]))
                / 255.;
            lo = lo.min(l);
            hi = hi.max(l);
        }
    }
    (hi - lo).max(0.)
}

pub(super) fn search_box(app: &mut App) -> Option<Rectangle> {
    text_inputs(app).into_iter().rfind(|b| b.y < 140.)
}

pub(super) fn open_second_tab(app: &mut App, field: Field) {
    let second = match field {
        Field::Pdf => {
            let path = app._dir.path().join("Second lab report.pdf");
            std::fs::copy(app.pdf().path(), &path).unwrap();
            path
        }
        _ => {
            let path = app._dir.path().join("Second notes.md");
            std::fs::write(&path, SAMPLE_MD).unwrap();
            path
        }
    };
    app.prev.settings.open_in_tabs = true;
    let task = app.prev.open_paths(vec![second]);
    app.absorb(task);
    finish(app);
    let first = app.prev.windows[&app.id].tabs[0].id;
    app.deliver(vec![Message::Strip(
        app.id,
        crate::app::tabs::StripMessage::Select(first),
    )]);
    finish(app);
}

pub(super) fn markdown_with_many_matches(width: f32) -> App {
    load_ui_fonts();
    let notes = format!(
        "# Week 9 notes\n\n{}",
        (1..=31)
            .map(|n| format!("{n}. Glycogenesis stores glucose after a meal.\n"))
            .collect::<String>()
    );
    let mut app = App::open_with(
        "Reading notes week 9.md",
        |p| std::fs::write(p, &notes).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

pub(super) fn type_and_step(app: &mut App, width: f32) {
    type_word(app, Field::Markdown, "glycogenesis");
    app.send_markdown(M::SearchReturn { previous: false });
    finish(app);
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(app);
}

pub(super) fn tab_row(app: &mut App) -> Option<Rectangle> {
    let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), false, true);
    draw_only(app, &theme);
    app.window().strip.bounds.get()
}

fn is_match_count(text: &str) -> bool {
    !text.starts_with("Page")
        && text
            .split_once(" of ")
            .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
}

fn open_tabbed_search(field: Field, width: f32) -> App {
    let mut app = if field == Field::Pdf {
        open(Field::Pdf, width)
    } else {
        markdown_with_many_matches(width)
    };
    open_second_tab(&mut app, field);
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    done(&mut app, field);
    if field == Field::Pdf {
        type_word(&mut app, field, "glycogenesis");
    } else {
        type_and_step(&mut app, width);
    }
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    done(&mut app, field);
    app
}

fn check_search_word(field: Field) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut app = open(field, 1100.);
    done(&mut app, field);
    for fullscreen in [false, true] {
        for width in WIDTHS {
            if field == Field::Start && width < 560. {
                continue;
            }
            for word in field.words() {
                let needed = measure(word, field.size()).ceil() + 2.;
                let title = if fullscreen { 0. } else { TITLE_BAR };
                app.frame(title, Size::new(width, 240.), fullscreen);
                type_word(&mut app, field, word);
                app.frame(title, Size::new(width, 240.), fullscreen);
                let at = format!("{field:?} fs={fullscreen} {width} {word:?}");
                let Some(b) = search_box(&mut app) else {
                    failures.push(format!("{at}: no search field"));
                    continue;
                };
                if b.width + 0.01 < needed || b.x < 0. || b.x + b.width > width + 0.01 {
                    failures.push(format!("{at}: bad box {b:?} (needs {needed:.1})"));
                }
                let (first, whole) = (
                    measure(&word[..1], field.size()),
                    measure(word, field.size()),
                );
                for dark in [false, true] {
                    let theme = ui::scheme::theme(
                        "Reading".into(),
                        Color::from_rgb8(184, 87, 59),
                        dark,
                        true,
                    );
                    let rows = (b.y + b.height + 2.).min(app.size.height);
                    let (w, h, rgba) = render_top_rgba(&mut app, theme, rows);
                    for (letter, from, to) in [
                        ("first", b.x, b.x + first),
                        ("last", b.x + whole - first, b.x + whole),
                    ] {
                        let ink = ink_range(&rgba, w, h, from, to, b.y, b.y + b.height);
                        if ink < 0.25 {
                            failures
                                .push(format!("{at} dark={dark}: no ink at {letter} ({ink:.2})"));
                        }
                    }
                }
                if field != Field::Start {
                    let status = laid_out_labels(&mut app).into_iter().find(|(t, r)| {
                        r.y < 200. && (t.starts_with("No match") || is_match_count(t))
                    });
                    if !matches!(status, Some((_, r)) if r.x >= 0. && r.x + r.width <= width + 0.01)
                    {
                        failures.push(format!("{at}: missing status ({status:?})"));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn ui_invariant_whole_search_word_pdf() {
    check_search_word(Field::Pdf);
}

#[test]
fn ui_invariant_whole_search_word_markdown() {
    check_search_word(Field::Markdown);
}

#[test]
fn ui_invariant_whole_search_word_start() {
    check_search_word(Field::Start);
}

#[test]
fn ui_invariant_to_202_search_focus_counts_dropdown_and_tab_switch() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();

    // 1. typing keeps keyboard focus while bar makes room.
    for (field, fullscreen, width, tabs) in [
        (Field::Pdf, false, 640., false),
        (Field::Pdf, false, 900., false),
        (Field::Pdf, false, 1100., false),
        (Field::Pdf, false, 1512., false),
        (Field::Pdf, true, 1312., false),
        (Field::Pdf, true, 1512., false),
        (Field::Markdown, false, 760., false),
        (Field::Markdown, false, 900., false),
        (Field::Markdown, false, 1312., false),
        (Field::Pdf, false, 900., true),
        (Field::Markdown, false, 760., true),
        (Field::Markdown, false, 800., true),
    ] {
        let mut app = open(field, width);
        if tabs {
            open_second_tab(&mut app, field);
        }
        let title = if fullscreen { 0. } else { TITLE_BAR };
        app.frame(title, Size::new(width, 700.), fullscreen);
        done(&mut app, field);
        app.shortcut(Action::Find);
        done(&mut app, field);
        let mut query = String::new();
        for letter in ["g", "l", "y", "c", "o"] {
            let msgs = app.pass(&[typed(letter)]);
            for m in &msgs {
                if let Message::Pdf(_, P::Viewer(PdfMessage::SearchChanged(t)))
                | Message::Markdown(_, M::SearchChanged(t)) = m
                {
                    query = t.clone();
                }
            }
            app.deliver(msgs);
            done(&mut app, field);
        }
        if query != "glyco" {
            failures.push(format!(
                "typing {field:?} fs={fullscreen} {width} tabs={tabs}: got {query:?}"
            ));
        }
    }

    // 2. Count stays inline over open Markup row.
    let needed_pdf = measure("glycogenesis", Field::Pdf.size()).ceil() + 2.;
    for (fullscreen, width) in [
        (false, 640.),
        (false, 760.),
        (false, 900.),
        (false, 1100.),
        (false, 1512.),
        (true, 1100.),
        (true, 1312.),
        (true, 1512.),
    ] {
        let mut app = open(Field::Pdf, width);
        let title = if fullscreen { 0. } else { TITLE_BAR };
        app.frame(title, Size::new(width, 700.), fullscreen);
        done(&mut app, Field::Pdf);
        app.send_pdf(P::ToggleMarkupBar);
        done(&mut app, Field::Pdf);
        type_word(&mut app, Field::Pdf, "glycogenesis");
        app.frame(title, Size::new(width, 700.), fullscreen);
        done(&mut app, Field::Pdf);
        let b = search_box(&mut app).unwrap();
        if b.width + 0.01 < needed_pdf {
            failures.push(format!("markup fs={fullscreen} {width}: narrow {b:?}"));
        }
        let status = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, _)| t.ends_with(" of 3") && !t.starts_with("Page"));
        match status {
            Some((_, r)) if (r.center_y() - b.center_y()).abs() <= 4. && r.x >= b.x + b.width => {}
            other => failures.push(format!(
                "markup fs={fullscreen} {width}: count {other:?} vs {b:?}"
            )),
        }
    }

    // 3. Markdown word stays whole across 740..=800pt.
    let needed_md = measure("glycogenesis", Field::Markdown.size()).ceil() + 2.;
    for tabs in [false, true] {
        let mut app = markdown_with_many_matches(740.);
        if tabs {
            open_second_tab(&mut app, Field::Markdown);
        }
        type_and_step(&mut app, 740.);
        for width in (740..=800).map(|w| w as f32) {
            app.frame(TITLE_BAR, Size::new(width, 700.), false);
            app.settle(vec![]);
            let Some(b) = search_box(&mut app) else {
                failures.push(format!("194 {width} tabs={tabs}: missing search box"));
                continue;
            };
            if b.width + 0.01 < needed_md {
                failures.push(format!(
                    "194 {width} tabs={tabs}: box {:.1} < {needed_md:.1}",
                    b.width
                ));
            }
        }
    }

    // 4. Count stays inline off tab row.
    for (field, width) in [
        (Field::Pdf, 640.),
        (Field::Pdf, 760.),
        (Field::Pdf, 900.),
        (Field::Pdf, 1100.),
        (Field::Pdf, 1312.),
        (Field::Pdf, 1512.),
        (Field::Markdown, 760.),
        (Field::Markdown, 780.),
        (Field::Markdown, 900.),
        (Field::Markdown, 1100.),
    ] {
        let mut app = open_tabbed_search(field, width);
        let b = search_box(&mut app).unwrap();
        let needed = measure("glycogenesis", field.size()).ceil() + 2.;
        if b.width + 0.01 < needed {
            failures.push(format!("195 {field:?} {width}: narrow {b:?}"));
        }
        let status = laid_out_labels(&mut app)
            .into_iter()
            .find(|(t, _)| is_match_count(t));
        match status {
            Some((_, r))
                if (r.center_y() - b.center_y()).abs() <= 4.
                    && r.x >= b.x + b.width
                    && r.x + r.width <= width + 0.01 => {}
            other => failures.push(format!("195 {field:?} {width}: count {other:?} vs {b:?}")),
        }
    }

    // 5. Narrow search dropdown stays below tab row.
    for (field, width) in [
        (Field::Markdown, 700.),
        (Field::Markdown, 720.),
        (Field::Markdown, 740.),
        (Field::Markdown, 757.),
        (Field::Pdf, 420.),
        (Field::Pdf, 440.),
    ] {
        let mut app = open_tabbed_search(field, width);
        let (b, row) = (search_box(&mut app).unwrap(), tab_row(&mut app).unwrap());
        if b.y < row.y + row.height + 4. {
            failures.push(format!(
                "201 {field:?} {width}: box {b:?} over tabs {row:?}"
            ));
        }
        if !laid_out_labels(&mut app)
            .into_iter()
            .any(|(t, _)| is_match_count(&t))
        {
            failures.push(format!("201 {field:?} {width}: no count"));
        }
    }

    // 6. Typed word persists after switching tabs and back.
    for width in [900., 1100., 1512.] {
        let mut app = open_tabbed_search(Field::Markdown, width);
        let (first, second) = (app.window().tabs[0].id, app.window().tabs[1].id);
        for tab in [second, first] {
            app.deliver(vec![Message::Strip(
                app.id,
                crate::app::tabs::StripMessage::Select(tab),
            )]);
            finish(&mut app);
        }
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        finish(&mut app);
        let labels: Vec<_> = laid_out_labels(&mut app)
            .into_iter()
            .filter(|(_, r)| r.y < 60.)
            .collect();
        let word = labels.iter().find(|(t, _)| t == "glycogenesis");
        let count = labels.iter().find(|(t, _)| is_match_count(t));
        match (word, count) {
            (Some((_, w)), Some((_, c)))
                if (w.center_y() - c.center_y()).abs() <= 4. && c.x >= w.x => {}
            _ => failures.push(format!("202 {width}: {labels:?}")),
        }
    }

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn ui_invariant_find_arrows_and_clear_answer_over_the_whole_field() {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Control {
        Previous,
        Next,
        Clear,
    }
    const MIDDLE: f32 = 27.;
    let click = |app: &mut App, at: iced::Point| -> Vec<Control> {
        app.pointer = mouse::Cursor::Available(at);
        let _ = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
        let reached = app
            .pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ])
            .iter()
            .filter_map(|message| match message {
                Message::Pdf(_, P::Viewer(PdfMessage::PreviousMatch))
                | Message::Markdown(_, M::PreviousMatch) => Some(Control::Previous),
                Message::Pdf(_, P::Viewer(PdfMessage::NextMatch))
                | Message::Markdown(_, M::NextMatch) => Some(Control::Next),
                Message::Pdf(_, P::ClearSearch) => Some(Control::Clear),
                _ => None,
            })
            .collect();
        app.pointer = mouse::Cursor::Unavailable;
        reached
    };
    let check = |app: &mut App, name: &str, field: f32, expected: &[Control]| {
        let count = laid_out_labels(app)
            .into_iter()
            .find(|(label, _)| label.contains(" of "))
            .map(|(_, bounds)| bounds)
            .unwrap_or_else(|| panic!("{name}: the match count"));
        let mut runs: Vec<(Control, f32, f32)> = Vec::new();
        for step in 0..=180 {
            let x = count.x + count.width + step as f32 * 0.5;
            let reached = click(app, iced::Point::new(x, MIDDLE));
            assert!(reached.len() <= 1, "one click at {x} reached {reached:?}");
            if let Some(&hit) = reached.first() {
                match runs.last_mut() {
                    Some((last, _, end)) if *last == hit && x - *end <= 0.5 => *end = x,
                    _ => runs.push((hit, x, x)),
                }
            }
        }
        let found: Vec<_> = runs.iter().map(|run| run.0).collect();
        assert_eq!(found, expected, "{name}: {runs:?}");
        for (hit, start, end) in runs {
            let x = (start + end) / 2.;
            let (top, bottom) = (MIDDLE - field / 2. + 1.5, MIDDLE + field / 2. - 1.5);
            let mut y = top;
            while y <= bottom {
                assert_eq!(
                    click(app, iced::Point::new(x, y)),
                    vec![hit],
                    "{name}: {hit:?} at {x}, {y}, in a field from {top} to {bottom}"
                );
                y += 1.;
            }
            assert!(
                click(app, iced::Point::new(x, MIDDLE - field / 2. - 4.)).is_empty(),
                "{name}: {hit:?} answers above the field"
            );
        }
    };

    load_ui_fonts();
    let mut pdf = fixture(1100.);
    pdf.deliver(vec![Message::Pdf(
        pdf.doc(),
        P::Viewer(PdfMessage::SearchChanged("1".into())),
    )]);
    finish(&mut pdf);
    check(
        &mut pdf,
        "PDF",
        37.8,
        &[Control::Previous, Control::Next, Control::Clear],
    );

    let mut markdown = markdown_app(1100.);
    type_word(&mut markdown, Field::Markdown, "line");
    check(
        &mut markdown,
        "Markdown",
        37.8,
        &[Control::Previous, Control::Next],
    );
}
