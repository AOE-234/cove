//! Wish #188. Found by the wish #185 builder, 10 Dec: in a PDF window 1100
//! points wide, typing "glycogen" into Search showed only "lycogen"; at 640
//! points the typed word was hidden entirely.
//!
//! A 12-letter search term should fit in a normal or narrow PDF window without
//! losing the first letters.
//!
//! Every search field (PDF, Markdown, Start), windowed and full screen, at
//! every width: the typed text's own box is wide enough for a 12-letter word
//! and its caret, and lies inside the window, so nothing scrolls the word's
//! start out of sight. Checked in light and dark on drawn 2x pixels too: the
//! field shows ink at the word's first letter and at its last. The field
//! still says what the search found, beside the word or in a row under it,
//! and typing key by key keeps the keyboard in the field while the bar
//! makes room.
use super::*;
use prev::pdf::viewer::PdfMessage;

/// Twelve letters each: one the document holds (so Find shows its count
/// and its previous and next arrows) and one it does not.
fn words(field: Field) -> [&'static str; 2] {
    match field {
        Field::Pdf => ["glycogenesis", "photorespire"],
        Field::Markdown => ["deceleration", "glycogenesis"],
        Field::Start => ["glycogenesis", "photorespire"],
    }
}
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
    /// The typed text's size in each field.
    fn size(self) -> f32 {
        match self {
            Self::Pdf | Self::Markdown => 15.525,
            Self::Start => 13.,
        }
    }
}

pub(super) fn open(field: Field, width: f32) -> App {
    load_ui_fonts();
    match field {
        Field::Pdf => pdf_fixture_with(width, "Week 9 Lab Report - Student 14.pdf", |path| {
            // Three pages, each saying "glycogenesis".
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
            |path| std::fs::write(path, SAMPLE_MD).unwrap(),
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
            let doc = app.doc();
            app.deliver(vec![Message::Markdown(doc, M::SearchChanged(word.into()))]);
            app.settle(vec![]);
        }
        Field::Start => {
            let id = app.id;
            app.deliver(vec![Message::StartQuery(id, word.into())]);
            app.settle(vec![]);
        }
    }
    done(app, field);
}

/// Waits for pages and text to finish loading (the Start screen loads none).
pub(super) fn done(app: &mut App, field: Field) {
    if field == Field::Start {
        app.settle(vec![]);
    } else {
        finish(app);
    }
}

/// The word's laid-out width, as the field lays it out.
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

/// The spread of luminance (0 to 1) in a region given in points of a 2x
/// picture: near 0 for a plain fill, large where text is drawn.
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

/// The search field's text box: in the bar, or in the drop-down a narrow
/// bar opens under its Search button. A PDF's page number field comes
/// earlier in the bar, so Search is the last field there.
pub(super) fn search_box(app: &mut App) -> Option<Rectangle> {
    text_inputs(app).into_iter().filter(|b| b.y < 140.).last()
}

#[test]
fn ui_invariant_wish_188_a_typed_word_shows_whole_in_every_search_field() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let mut table = String::new();
    for field in [Field::Pdf, Field::Markdown, Field::Start] {
        for word in words(field) {
            // The word and the caret after it.
            let needed = measure(word, field.size()).ceil() + 2.;
            for fullscreen in [false, true] {
                for width in WIDTHS {
                    // The Start screen shows its filter only from 560 points;
                    // narrower, there is no field to cut a word off in.
                    if field == Field::Start && width < 560. {
                        continue;
                    }
                    let mut app = open(field, width);
                    let title = if fullscreen { 0. } else { TITLE_BAR };
                    app.frame(title, Size::new(width, 700.), fullscreen);
                    done(&mut app, field);
                    type_word(&mut app, field, word);
                    app.frame(title, Size::new(width, 700.), fullscreen);
                    done(&mut app, field);
                    let mode = if fullscreen { "full screen" } else { "window" };
                    let at = format!("{field:?} {mode} {width} {word:?}");
                    let Some(b) = search_box(&mut app) else {
                        failures.push(format!("{at}: no search field"));
                        continue;
                    };
                    table.push_str(&format!(
                        "TEXT | {at} | box {:.1} wide at {:.1} | word needs {needed:.1}\n",
                        b.width, b.x
                    ));
                    if b.width + 0.01 < needed {
                        failures.push(format!(
                            "{at}: the text box is {:.1} wide, the word needs {needed:.1}",
                            b.width
                        ));
                    }
                    if b.x < 0. || b.x + b.width > width + 0.01 {
                        failures.push(format!("{at}: the text box {b:?} leaves the window"));
                    }
                    // On the drawn pixels, light and dark: ink at the word's
                    // first letter and at its last, where the text box says
                    // they are.
                    let first = measure(&word[..1], field.size());
                    let whole = measure(word, field.size());
                    for dark in [false, true] {
                        let theme = ui::scheme::theme(
                            "Reading".into(),
                            Color::from_rgb8(184, 87, 59),
                            dark,
                            true,
                        );
                        let (w, h, rgba) = render_app_rgba(&mut app, theme);
                        let shade = if dark { "dark" } else { "light" };
                        for (letter, from, to) in [
                            ("first", b.x, b.x + first),
                            ("last", b.x + whole - first, b.x + whole),
                        ] {
                            let ink = ink_range(&rgba, w, h, from, to, b.y, b.y + b.height);
                            if ink < 0.25 {
                                failures.push(format!(
                                    "{at} {shade}: no ink at the {letter} letter ({ink:.2})"
                                ));
                            }
                        }
                        if let Some(out) = std::env::var_os("COVE_SEARCH_EVIDENCE") {
                            let out = PathBuf::from(out);
                            std::fs::create_dir_all(&out).unwrap();
                            ::image::RgbaImage::from_raw(w, h, rgba)
                                .unwrap()
                                .save(
                                    out.join(format!(
                                        "{field:?} {mode} {width} {word} {shade}.png"
                                    )),
                                )
                                .unwrap();
                        }
                    }
                    // The field still says what the search found, beside
                    // the word or in the row under it.
                    if field != Field::Start {
                        let status = laid_out_labels(&mut app).into_iter().find(|(text, r)| {
                            r.y < 200.
                                && (text.starts_with("No match")
                                    || text
                                        .split_once(" of ")
                                        .is_some_and(|(n, _)| n.parse::<usize>().is_ok()))
                        });
                        match status {
                            Some((_, r)) if r.x >= 0. && r.x + r.width <= width + 0.01 => {}
                            other => failures.push(format!("{at}: no search status ({other:?})")),
                        }
                    }
                }
            }
        }
    }
    println!("{table}");
    assert!(
        failures.is_empty(),
        "{} fields hide part of the word:\n  {}",
        failures.len(),
        failures.join("\n  ")
    );
}

/// Typed key by key: after the first letter the bar makes room for the
/// word (tools step into `…`, the name gives way), and the field keeps the
/// keyboard throughout, so every letter lands in it.
#[test]
fn ui_invariant_wish_188_typing_keeps_the_keyboard_while_the_bar_makes_room() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    // Wish #195: with tabs open the first letter can also send a Markdown
    // bar's Cursor and Hand pill into `…`, so tabs are typed in too.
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
            let messages = app.pass(&[typed(letter)]);
            for message in &messages {
                match message {
                    Message::Pdf(
                        _,
                        pdf_window::Message::Viewer(PdfMessage::SearchChanged(typed)),
                    )
                    | Message::Markdown(_, M::SearchChanged(typed)) => query = typed.clone(),
                    _ => {}
                }
            }
            app.deliver(messages);
            done(&mut app, field);
        }
        if query != "glyco" {
            let mode = if fullscreen { "full screen" } else { "window" };
            failures.push(format!(
                "{field:?} {mode} {width} tabs {tabs}: typing glyco gave {query:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Found on the real window: with the Mark up row open under the bar, the
/// match count hung under the field over that row's Text and Shape. Now
/// the count sits in the field beside the whole word, and nothing hangs
/// below it.
#[test]
fn ui_invariant_wish_188_the_count_stays_in_the_field_over_the_markup_row() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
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
        let doc = app.doc();
        app.deliver(vec![Message::Pdf(
            doc,
            pdf_window::Message::ToggleMarkupBar,
        )]);
        done(&mut app, Field::Pdf);
        type_word(&mut app, Field::Pdf, "glycogenesis");
        app.frame(title, Size::new(width, 700.), fullscreen);
        done(&mut app, Field::Pdf);
        let mode = if fullscreen { "full screen" } else { "window" };
        let at = format!("{mode} {width}");
        if let Some(out) = std::env::var_os("COVE_SEARCH_EVIDENCE") {
            let out = PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            for dark in [false, true] {
                let theme =
                    ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
                let (w, h, rgba) = render_app_rgba(&mut app, theme);
                let shade = if dark { "dark" } else { "light" };
                ::image::RgbaImage::from_raw(w, h, rgba)
                    .unwrap()
                    .save(out.join(format!("Pdf markup row {mode} {width} {shade}.png")))
                    .unwrap();
            }
        }
        let Some(b) = search_box(&mut app) else {
            failures.push(format!("{at}: no search field"));
            continue;
        };
        let needed = measure("glycogenesis", Field::Pdf.size()).ceil() + 2.;
        if b.width + 0.01 < needed {
            failures.push(format!("{at}: the text box is {:.1} wide", b.width));
        }
        let status = laid_out_labels(&mut app)
            .into_iter()
            .find(|(text, _)| text.ends_with(" of 3") && !text.starts_with("Page"));
        match status {
            Some((_, r)) => {
                let middle = r.y + r.height / 2.;
                if (middle - (b.y + b.height / 2.)).abs() > 4. || r.x < b.x + b.width {
                    failures.push(format!(
                        "{at}: the count {r:?} is not in the field beside the word {b:?}"
                    ));
                }
            }
            None => failures.push(format!("{at}: no count")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Opens a second document beside the first as a tab, so the window's tab
/// row shows under the bar.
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
    // Back to the first tab, the one the search is typed in.
    let window = app.id;
    let first = app.prev.windows[&window].tabs[0].id;
    app.deliver(vec![Message::Strip(
        window,
        crate::app::tabs::StripMessage::Select(first),
    )]);
    finish(app);
}

/// Markdown notes that say "glycogenesis" 31 times, so the count reads
/// "2 of 31" after Return, as in the checker's pictures.
pub(super) fn markdown_with_many_matches(width: f32) -> App {
    load_ui_fonts();
    let mut notes = String::from("# Week 9 notes\n\n");
    for n in 1..=31 {
        notes.push_str(&format!("{n}. Glycogenesis stores glucose after a meal.\n"));
    }
    let mut app = App::open_with(
        "Reading notes week 9.md",
        |path| std::fs::write(path, &notes).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

pub(super) fn type_and_step(app: &mut App, width: f32) {
    type_word(app, Field::Markdown, "glycogenesis");
    let doc = app.doc();
    app.deliver(vec![Message::Markdown(
        doc,
        M::SearchReturn { previous: false },
    )]);
    finish(app);
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(app);
}

/// Wish #194, found by the wish 188 checker: in a Markdown window about 756
/// to 764 points wide, with a count like "2 of 31" showing, the magnifier
/// and the count each fit beside the word alone but not together, so the
/// word lost its first letter. Done when: dragged slowly from 740 to 800
/// points, a 12-letter word with a count always shows whole while typing.
#[test]
fn ui_invariant_wish_194_markdown_word_stays_whole_from_740_to_800_points() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let needed = measure("glycogenesis", Field::Markdown.size()).ceil() + 2.;
    let mut failures = Vec::new();
    for tabs in [false, true] {
        let mut app = markdown_with_many_matches(740.);
        if tabs {
            open_second_tab(&mut app, Field::Markdown);
        }
        type_and_step(&mut app, 740.);
        // The window dragged slowly wider, one point at a time, with the
        // search still typed.
        for width in (740..=800).map(|w| w as f32) {
            app.frame(TITLE_BAR, Size::new(width, 700.), false);
            app.settle(vec![]);
            let Some(b) = search_box(&mut app) else {
                continue; // The Search button with its drop-down.
            };
            if b.width + 0.01 < needed {
                failures.push(format!(
                    "{width} pt{}: the text box is {:.1} wide, the word needs {needed:.1}",
                    if tabs { " with tabs" } else { "" },
                    b.width
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Wish #195, found by the wish 188 checker: with documents open as tabs,
/// the match count hung in a strip under Search over the tab row, covering
/// the open tab's close button and the start of its name. Done when: with
/// two PDFs open as tabs, a search at the usual size and in a narrow window
/// leaves every tab uncovered, with the count still showing.
#[test]
fn ui_invariant_wish_195_the_count_stays_off_the_tab_row() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let cases = [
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
    ];
    for (field, width) in cases {
        let mut app = match field {
            Field::Pdf => open(Field::Pdf, width),
            _ => markdown_with_many_matches(width),
        };
        open_second_tab(&mut app, field);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        done(&mut app, field);
        match field {
            Field::Pdf => type_word(&mut app, field, "glycogenesis"),
            _ => type_and_step(&mut app, width),
        }
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        done(&mut app, field);
        let at = format!("{field:?} {width}");
        if let Some(out) = std::env::var_os("COVE_SEARCH_EVIDENCE") {
            let out = PathBuf::from(out);
            std::fs::create_dir_all(&out).unwrap();
            for dark in [false, true] {
                let theme =
                    ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), dark, true);
                let (w, h, rgba) = render_app_rgba(&mut app, theme);
                let shade = if dark { "dark" } else { "light" };
                ::image::RgbaImage::from_raw(w, h, rgba)
                    .unwrap()
                    .save(out.join(format!("{field:?} tabs {width} {shade}.png")))
                    .unwrap();
            }
        }
        let Some(b) = search_box(&mut app) else {
            failures.push(format!("{at}: no search field"));
            continue;
        };
        let needed = measure("glycogenesis", field.size()).ceil() + 2.;
        if b.width + 0.01 < needed {
            failures.push(format!("{at}: the text box is {:.1} wide", b.width));
        }
        let status = laid_out_labels(&mut app).into_iter().find(|(text, _)| {
            !text.starts_with("Page")
                && text
                    .split_once(" of ")
                    .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
        });
        match status {
            Some((_, r)) => {
                let middle = r.y + r.height / 2.;
                if (middle - (b.y + b.height / 2.)).abs() > 4. {
                    failures.push(format!(
                        "{at}: the count {r:?} hangs off the field {b:?}, over the tab row"
                    ));
                }
            }
            None => failures.push(format!("{at}: no count")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The tab row's bounds in the window, as last drawn.
pub(super) fn tab_row(app: &mut App) -> Option<Rectangle> {
    let theme = ui::scheme::theme("Reading".into(), Color::from_rgb8(184, 87, 59), false, true);
    let _ = render_app_rgba(app, theme);
    app.prev.windows[&app.id].strip.bounds.get()
}

/// Wish #201, found by the Find checker: in a Markdown window narrower than
/// about 758 points (a PDF below about 450) with documents open as tabs,
/// Search's drop-down opened over the tab row and covered the open tab's
/// name and close button. Done when: with two Markdown notes open as tabs
/// in a window about 700 to 758 points wide, a reader types a search and still
/// sees the shown tab's name and close button, with the match count
/// visible.
#[test]
fn ui_invariant_wish_201_the_search_drop_down_stays_below_the_tabs() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    let cases = [
        (Field::Markdown, 700.),
        (Field::Markdown, 720.),
        (Field::Markdown, 740.),
        (Field::Markdown, 757.),
        (Field::Pdf, 420.),
        (Field::Pdf, 440.),
    ];
    for (field, width) in cases {
        let mut app = match field {
            Field::Pdf => open(Field::Pdf, width),
            _ => markdown_with_many_matches(width),
        };
        open_second_tab(&mut app, field);
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        done(&mut app, field);
        match field {
            Field::Pdf => type_word(&mut app, field, "glycogenesis"),
            _ => type_and_step(&mut app, width),
        }
        app.frame(TITLE_BAR, Size::new(width, 700.), false);
        done(&mut app, field);
        let at = format!("{field:?} {width}");
        let Some(b) = search_box(&mut app) else {
            failures.push(format!("{at}: no search field"));
            continue;
        };
        let Some(row) = tab_row(&mut app) else {
            failures.push(format!("{at}: no tab row"));
            continue;
        };
        // The drop-down's own padding sits above its text box.
        if b.y < row.y + row.height + 4. {
            failures.push(format!(
                "{at}: the search box {b:?} sits over the tab row {row:?}"
            ));
        }
        let count = laid_out_labels(&mut app).into_iter().any(|(text, _)| {
            !text.starts_with("Page")
                && text
                    .split_once(" of ")
                    .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
        });
        if !count {
            failures.push(format!("{at}: no count"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Wish #202, found by the Find checker: after switching to another tab and
/// back, the Markdown Search field read "Search" while the search was still
/// on. Switching away and back should preserve both the word and its count.
#[test]
fn ui_invariant_wish_202_the_typed_word_stays_after_switching_tabs() {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let mut failures = Vec::new();
    for width in [900., 1100., 1512.] {
        let mut app = markdown_with_many_matches(width);
        open_second_tab(&mut app, Field::Markdown);
        type_and_step(&mut app, width);
        let window = app.id;
        let (first, second) = {
            let tabs = &app.prev.windows[&window].tabs;
            (tabs[0].id, tabs[1].id)
        };
        for tab in [second, first] {
            app.deliver(vec![Message::Strip(
                window,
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
        let word = labels.iter().find(|(text, _)| text == "glycogenesis");
        let count = labels.iter().find(|(text, _)| {
            text.split_once(" of ")
                .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
        });
        match (word, count) {
            (Some((_, w)), Some((_, c))) => {
                if (w.y + w.height / 2. - (c.y + c.height / 2.)).abs() > 4. || c.x < w.x {
                    failures.push(format!(
                        "{width}: the count {c:?} is not beside the word {w:?}"
                    ));
                }
            }
            _ => failures.push(format!("{width}: the bar shows {labels:?}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
