use super::keyboard::pictures;
use iced::{keyboard::key::Named, mouse};
use prev::pdf::viewer::{
    PdfMessage,
    editing::{EditMessage, TextEdit},
};
use prev::shortcuts::Action;
use prev_pdf::{
    annotation::{Annotation, Font, TextRun},
    geometry::Point,
};
use prev_test_kit::{
    AppHarness,
    place::{numbered_packet, press_key},
    reading::*,
};

fn typing(app: &AppHarness) -> &TextEdit {
    app.viewer().edit.text.as_ref().unwrap()
}

fn start(app: &mut AppHarness, point: Point) {
    app.tell_pdf(PdfMessage::Editing(EditMessage::CreateContextText {
        page: 0,
        point,
        note: false,
    }));
    // Until its outline has joined.
    finish(app);
}

/// Where the right (1, 0) or bottom (0, 1) grip is drawn.
fn handle(app: &mut AppHarness, x: i8, y: i8) -> iced::Point {
    let canvas = app.scroller().0;
    let viewer = app.viewer();
    let frame = viewer.typing_frame(&viewer.shown_box().unwrap().1);
    let at = prev::pdf::markup::handle_point(frame, x, y);
    let (left, top) = viewer.layout.to_document(0, at).unwrap();
    iced::Point::new(
        canvas.x + left - viewer.view.x,
        canvas.y + top - viewer.view.y,
    )
}

#[test]
fn stretch_then_keep_typing() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(120., 100.));
    type_text_in_app(&mut app, "Give your answer in units.");
    // The grip is by the words, and the width changes from there.
    let shown = app.viewer().shown_box().unwrap().1.snug_text().width();
    assert!((140. ..190.).contains(&shown), "{shown}");
    let start = handle(&mut app, 1, 0);
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    for step in [1., 60., 120.] {
        move_pointer(&mut app, start - iced::Vector::new(step, 0.));
        let (_, draft) = app.viewer().preview().unwrap();
        let scale = prev::pdf::layout::points_to_pixels(app.viewer().layout.zoom);
        assert!(((shown - draft.rect.width()) * scale - step).abs() < 0.1);
    }
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    assert!(typing(&app).annotation.rect.height() > 35.);
    type_text_in_app(&mut app, " Last.");
    assert!(typing(&app).content.text().ends_with(" Last."));

    // A width he chose stays, though the words need less.
    let start = handle(&mut app, 1, 0);
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(&mut app, start + iced::Vector::new(300., 0.));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let (_, wide) = app.viewer().shown_box().unwrap();
    assert!(wide.rect.width() > 250.);
    assert_eq!(wide.snug_text(), wide.rect);
    let (mark, _) = close_and_read(app, "Stretched");
    assert!((mark.rect.width() - wide.rect.width()).abs() < 0.01);
}

fn feedback(width: f32) -> AppHarness {
    load_toolbar_picture_fonts();
    pdf_fixture_with(width, "Practice review.pdf", |path| {
        numbered_packet(path, &[(612, 792)])
    })
}

fn type_feedback(app: &mut AppHarness) {
    type_text_in_app(app, "Explain your reasoning.");
    app.settle(vec![named_key(Named::Enter)]);
    type_text_in_app(app, "Check the final result and include the units.");
}

/// Whether two pictures match, but for the caret, which may have blinked.
fn same(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>)) -> bool {
    let columns: Vec<usize> =
        a.2.as_chunks::<4>()
            .0
            .iter()
            .zip(b.2.as_chunks::<4>().0)
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(at, _)| at % a.0 as usize)
            .collect();
    let caret = |from: &usize| columns.iter().all(|x| (*from..from + 4).contains(x));
    (a.0, a.1) == (b.0, b.1) && columns.len() < 250 && columns.iter().min().is_none_or(caret)
}

#[test]
fn pointing_at_a_choice_shows_it_and_leaves_no_trace() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(145., 165.));
    type_feedback(&mut app);
    let kept = app.viewer().shown_box().unwrap().1;
    let plain = render_app_rgba(&mut app, cove_theme(false));
    let away = iced::Point::new(700., 600.);
    let size = label_bounds(&mut app, "14").unwrap().center();
    let blue = size + iced::Vector::new(86., 43.);
    for (button, choice, view) in [
        (
            label_bounds(&mut app, "Helvetica").unwrap().center(),
            Some("Times"),
            "hover-font",
        ),
        (size, Some("24"), "hover-size"),
        (size + iced::Vector::new(116., 0.), None, "hover-colour"),
    ] {
        toolbar_click(&mut app, button);
        move_pointer(&mut app, away);
        let before = render_app_rgba(&mut app, cove_theme(false));
        let option = choice.map_or(blue, |name| label_bounds(&mut app, name).unwrap().center());
        move_pointer(&mut app, option);
        pictures(&mut app, view);
        assert!(!same(
            &render_app_rgba(&mut app, cove_theme(false)),
            &before
        ));
        move_pointer(&mut app, away);
        assert!(same(&render_app_rgba(&mut app, cove_theme(false)), &before));
        move_pointer(&mut app, option);
        press_key(&mut app, Named::Escape);
        move_pointer(&mut app, away);
        assert!(same(&render_app_rgba(&mut app, cove_theme(false)), &plain));
    }
    toolbar_click_label(&mut app, "14");
    let option = label_bounds(&mut app, "24").unwrap().center();
    move_pointer(&mut app, option);
    let (mark, _) = close_and_read(app, "Pointed");
    assert_eq!(mark.style.font_size, 14.);
    assert_eq!(mark.style.font, kept.style.font);
    assert!((mark.rect.width() - kept.rect.width()).abs() < 0.01);
    assert!((mark.snug_text().width() - kept.snug_text().width()).abs() < 0.01);
    assert!(mark.snug_text().width() < 170., "as close once saved");
}

/// Picks the `nth` swatch by pointer, as a person does.
fn pick_color(app: &mut AppHarness, nth: usize) {
    let dot = label_bounds(app, "14").unwrap().center() + iced::Vector::new(116., 0.);
    toolbar_click(app, dot);
    toolbar_click(app, dot + iced::Vector::new(30. * nth as f32 - 60., 43.));
}

#[test]
fn a_color_goes_to_new_text_a_word_or_everything() {
    const BLUE: [u8; 3] = [0x00, 0x7a, 0xff];
    const GREEN: [u8; 3] = [0x34, 0xc7, 0x59];
    let colors = |mark: &Annotation| -> Vec<(String, [u8; 3])> {
        let own = mark.style.text_color;
        if mark.runs.is_empty() {
            return vec![(mark.contents.clone(), own.channels())];
        }
        let color = |run: &TextRun| run.color.unwrap_or(own).channels();
        mark.runs
            .iter()
            .map(|run| (run.text.clone(), color(run)))
            .collect()
    };
    let blue_box = || {
        let mut app = feedback(900.);
        start(&mut app, Point::new(145., 165.));
        pick_color(&mut app, 1);
        let bold = label_bounds(&mut app, "14").unwrap().center() + iced::Vector::new(56., 0.);
        toolbar_click(&mut app, bold);
        type_text_in_app(&mut app, "Explain your reasoning.");
        app
    };
    let mut app = blue_box();
    pictures(&mut app, "color-first");
    let (mark, _) = close_and_read(app, "Color first");
    assert_eq!(colors(&mark), [("Explain your reasoning.".into(), BLUE)]);
    assert!(mark.runs.iter().all(|run| run.bold) && !mark.runs.is_empty());

    let mut app = blue_box();
    let word = handle(&mut app, -1, -1) + iced::Vector::new(33., 23.);
    move_pointer(&mut app, word);
    for _ in 0..2 {
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    }
    pick_color(&mut app, 2);
    pictures(&mut app, "color-word");
    let (mark, _) = close_and_read(app, "Color word");
    assert_eq!(
        colors(&mark),
        [("Explain".into(), GREEN), (" your reasoning.".into(), BLUE)]
    );

    let mut app = blue_box();
    app.tell_pdf(PdfMessage::Editing(EditMessage::TextAction(
        iced::widget::text_editor::Action::SelectAll,
    )));
    pick_color(&mut app, 2);
    let (mark, _) = close_and_read(app, "Color all");
    assert_eq!(colors(&mark), [("Explain your reasoning.".into(), GREEN)]);
}

#[test]
fn every_button_says_its_name_on_hover() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(145., 165.));
    type_feedback(&mut app);
    let size = label_bounds(&mut app, "14").unwrap().center();
    for (offset, name) in [
        (-80., "Font"),
        (0., "Size"),
        (56., "Bold  ⌘B"),
        (86., "Italic  ⌘I"),
        (116., "Color"),
        (157., "Turn off word wrap"),
    ] {
        assert!(label_bounds(&mut app, name).is_none());
        hover_until_tip(&mut app, size + iced::Vector::new(offset, 0.));
        let tip = label_bounds(&mut app, name).unwrap_or_else(|| panic!("no {name:?}"));
        assert!(tip.y > size.y, "{name:?} covers the text");
        if offset == 56. {
            pictures(&mut app, "name");
        }
    }
}

fn bar_point(app: &mut AppHarness, offset: f32) -> iced::Point {
    let label = label_bounds(app, "18").unwrap();
    iced::Point::new(label.center_x() + offset, label.center_y())
}

fn formatted_feedback(capture: bool) -> (AppHarness, f32) {
    let mut app = feedback(900.);
    start(&mut app, Point::new(145., 165.));
    type_feedback(&mut app);
    if capture {
        pictures(&mut app, "bar");
    }
    toolbar_click_label(&mut app, "Helvetica");
    if capture {
        pictures(&mut app, "font");
    }
    toolbar_click_label(&mut app, "Times");
    toolbar_click_label(&mut app, "14");
    if capture {
        pictures(&mut app, "size");
    }
    toolbar_click_label(&mut app, "18");
    let style = typing(&app).annotation.style;
    assert_eq!((style.font, style.font_size), (Font::Times, 18.));
    let bottom = handle(&mut app, 0, 1);
    move_pointer(&mut app, bottom);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    assert_eq!(
        app.viewer().dragged_handle(),
        Some(prev::pdf::markup::Handle::Edge { x: 0, y: 1 })
    );
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.tell_pdf(PdfMessage::Editing(EditMessage::TextAction(
        iced::widget::text_editor::Action::SelectAll,
    )));
    for (offset, bold, italic) in [(56., true, false), (86., true, true)] {
        let control = bar_point(&mut app, offset);
        toolbar_click(&mut app, control);
        assert!(
            typing(&app)
                .runs
                .iter()
                .any(|r| r.bold == bold && r.italic == italic)
        );
        let first = render_app_rgba(&mut app, cove_theme(false));
        assert!(
            first == render_app_rgba(&mut app, cove_theme(false)),
            "the selection follows the letters' new width at once"
        );
    }
    let color = bar_point(&mut app, 116.);
    toolbar_click(&mut app, color);
    if capture {
        pictures(&mut app, "colour");
    }
    toolbar_click(&mut app, color + iced::Vector::new(-30., 43.));
    assert!(typing(&app).runs.iter().any(|r| r.color.is_some()));
    toolbar_click(&mut app, color);
    press_key(&mut app, Named::Escape);
    app.settle(vec![named_key(Named::ArrowRight)]);
    let start = handle(&mut app, 1, 0);
    move_pointer(&mut app, start);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    let shown = app.viewer().shown_box().unwrap().1.snug_text().width();
    let scale = prev::pdf::layout::points_to_pixels(app.viewer().layout.zoom);
    move_pointer(
        &mut app,
        start - iced::Vector::new((shown - 160.) * scale, 0.),
    );
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    let narrow = typing(&app).annotation.rect;
    assert!(narrow.width() < 180.);
    let wrap = bar_point(&mut app, 157.);
    toolbar_click(&mut app, wrap);
    assert!(typing(&app).annotation.rect.width() > 300.);
    if capture {
        pictures(&mut app, "wrap-off");
    }
    let wrap = bar_point(&mut app, 157.);
    toolbar_click(&mut app, wrap);
    assert_eq!(typing(&app).annotation.rect.width(), narrow.width());
    type_text_in_app(&mut app, " More");
    (app, narrow.width())
}

#[test]
fn format_stretch_wrap_and_close_straight_away() {
    let (mut app, width) = formatted_feedback(true);
    if let Some(folder) = std::env::var_os("COVE_FORM_SAMPLE") {
        let (w, h, rgba) = render_app_rgba(&mut app, cove_theme(false));
        image::RgbaImage::from_raw(w, h, rgba)
            .unwrap()
            .save(std::path::Path::new(&folder).join("editing.png"))
            .unwrap();
    }
    let (mark, text) = close_and_read(app, "Feedback");

    assert_eq!(
        mark.contents,
        "Explain your reasoning.\nCheck the final result and include the units. More"
    );
    assert!(mark.style.wrap_width.is_none());
    assert_eq!(mark.style.font, Font::Times);
    assert_eq!(mark.style.font_size, 18.);
    assert!((mark.rect.width() - width).abs() < 0.01);
    assert!(
        mark.runs
            .iter()
            .any(|run| run.bold && run.italic && run.color.is_some())
    );
    let lines: Vec<_> = text.lines().map(str::trim).take(5).collect();
    assert_eq!(
        lines,
        [
            "Explain your",
            "reasoning.",
            "Check the final result",
            "and include the",
            "units. More"
        ]
    );
}

#[test]
fn custom_size_and_small_window() {
    let mut app = feedback(390.);
    start(&mut app, Point::new(140., 115.));
    type_feedback(&mut app);
    let words = typing(&app).content.text();
    for (typed, size) in [("99999", 14.), ("", 14.), ("16.5", 16.5)] {
        toolbar_click_label(&mut app, "14");
        let field = text_inputs(&mut app)
            .into_iter()
            .find(|r| r.y > 60.)
            .unwrap();
        toolbar_click(&mut app, field.center());
        type_text_in_app(&mut app, typed);
        app.settle(vec![named_key(Named::Enter)]);
        let edit = typing(&app);
        assert_eq!(edit.annotation.style.font_size, size);
        assert_eq!(edit.content.text(), words, "after {typed:?}");
    }
    pictures(&mut app, "narrow");
    let mut app = feedback(900.);
    let viewer = app.viewer();
    let scale = prev::pdf::layout::points_to_pixels(viewer.layout.zoom);
    let pt = viewer
        .layout
        .to_page(
            0,
            viewer.view.x + 340.,
            viewer.view.y + viewer.view.height - 45. * scale,
        )
        .unwrap();
    start(&mut app, pt);
    type_text_in_app(&mut app, "Check the units.");
    pictures(&mut app, "above");
    let (_, note) = app.viewer().shown_box().unwrap();
    assert!(
        note.snug_text().width() < 120.,
        "no empty strip at its right"
    );
    let label = label_bounds(&mut app, "Helvetica").unwrap();
    assert!(label.y < handle(&mut app, 1, 0).y);
}

/// Closes the window and returns the file it leaves.
fn close(app: AppHarness) -> Vec<u8> {
    let path = app.pdf().path().to_owned();
    let mut driver = super::Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, super::LIMIT);
    std::fs::read(path).unwrap()
}

fn close_and_read(app: AppHarness, name: &str) -> (Annotation, String) {
    let path = app.pdf().path().to_owned();
    let mut driver = super::Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, super::LIMIT);
    read_box(&path, name)
}

fn read_box(path: &std::path::Path, name: &str) -> (Annotation, String) {
    use prev_pdf::{engine::Engine, mupdf_engine::MupdfEngine};
    if let Some(folder) = std::env::var_os("COVE_FORM_SAMPLE") {
        std::fs::copy(
            path,
            std::path::Path::new(&folder).join(format!("{name}.pdf")),
        )
        .unwrap();
    }
    let mut marks = MupdfEngine.open(path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 1);
    let output = std::process::Command::new("pdftotext")
        .arg("-layout")
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap().replace('ﬁ', "fi");
    if name == "Feedback" {
        let fonts = std::process::Command::new("pdffonts")
            .arg(path)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&fonts.stdout).contains("Roman Bold Italic"));
    }
    (marks.remove(0), text)
}

#[test]
fn wrap_off_at_the_edge_of_a_rotated_page() {
    let mut app = pdf_fixture_with(900., "Review.pdf", |path| {
        std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 360 612] /Rotate 90 /Resources << >> >>".to_vec(),
        ])).unwrap();
    });
    start(&mut app, Point::new(508., 340.));
    type_feedback(&mut app);
    let label = label_bounds(&mut app, "14").unwrap();
    toolbar_click(&mut app, label.center() + iced::Vector::new(157., 0.));
    type_text_in_app(&mut app, " End.");
    let (mark, text) = close_and_read(app, "Rotated");
    assert_eq!(mark.style.wrap_width, Some(200.));
    assert!(mark.rect.x1 <= 612. && mark.rect.y1 <= 360.);
    assert!(
        text.contains("Check the final result and include the units. End."),
        "{text}"
    );
}

/// Where the first word of the saved page is drawn, from another program.
fn first_word(file: &[u8]) -> (f32, f32) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("Saved.pdf");
    std::fs::write(&path, file).unwrap();
    let output = std::process::Command::new("pdftotext")
        .args(["-bbox"])
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    let page = String::from_utf8(output.stdout).unwrap();
    let word = page.lines().find(|l| l.contains("<word")).unwrap();
    let side = |name: &str| -> f32 {
        let value = word.split_once(name).unwrap().1;
        value[2..].split('"').next().unwrap().parse().unwrap()
    };
    (side("xMin"), side("xMax"))
}

/// A grade typed by the right edge stays where it was clicked, can be dragged
/// to the edge itself, and is there in the saved file.
#[test]
fn a_short_grade_reaches_the_right_edge_of_the_page() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(560., 165.));
    type_text_in_app(&mut app, "9/10");
    assert_eq!(shown(&app).rect.x0, 560.);
    pictures(&mut app, "edge");
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    assert_eq!(shown(&app).rect.x0, 560.);
    let at = outline(&mut app).center();
    drag(&mut app, at, iced::Vector::new(140., 40.), |_, _| {});
    let note = shown(&app);
    assert!((note.snug_text().x1 - 612.).abs() < 0.01, "{note:?}");
    let file = close(app);
    let (left, right) = first_word(&file);
    assert!(
        (left - note.rect.x0).abs() < 0.5 && right <= 612.,
        "{left} to {right}"
    );
    // It opens there, and typing in it leaves it there until the words need
    // the room.
    let mut app = pdf_fixture_with(900., "Edge.pdf", |path| {
        std::fs::write(path, file).unwrap();
    });
    finish_sharp(&mut app);
    assert!((shown(&app).rect.x0 - note.rect.x0).abs() < 0.01);
    let at = outline(&mut app).center();
    for _ in 0..2 {
        toolbar_click(&mut app, at);
    }
    type_text_in_app(&mut app, " Show your work and check your units.");
    assert!((shown(&app).snug_text().x1 - 612.).abs() < 0.01);
    let (mark, text) = close_and_read(app, "Edge");
    assert!((mark.snug_text().x1 - 612.).abs() < 0.01);
    assert!(text.contains("Show"), "{text}");
}

#[test]
fn styled_lines_stay_in_place_when_clicking_away() {
    fn lines(app: &mut AppHarness) -> Vec<(usize, usize)> {
        // Crop above the palette, whose dot follows the blue text at the caret.
        let bottom =
            label_bounds(app, "18").map_or(app.size.height, |label| label.center_y() - 18.);
        let (w, _, pixels) = render_top_rgba(app, cove_theme(false), bottom);
        let mut lines: Vec<(usize, usize)> = Vec::new();
        for (y, row) in pixels.chunks_exact(w as usize * 4).enumerate().skip(180) {
            let last = row
                .as_chunks::<4>()
                .0
                .iter()
                .rposition(|c| c[0] < 90 && c[1] < 175 && c[2] > 210);
            if let Some(x) = last {
                if lines.last().is_none_or(|(top, _)| y - top >= 50) {
                    lines.push((y, x));
                }
                let current = lines.last_mut().unwrap();
                current.1 = current.1.max(x);
            }
        }
        lines
    }
    let (mut app, _) = formatted_feedback(false);
    let editing = lines(&mut app);
    toolbar_click(&mut app, iced::Point::new(620., 410.));
    assert!(app.viewer().edit.text.is_none());
    finish_sharp(&mut app);
    let committed = lines(&mut app);
    assert_eq!(editing.len(), 5, "{editing:?}");
    assert_eq!(committed.len(), 5, "{committed:?}");
    for ((top, end), (y, x)) in editing.iter().zip(&committed) {
        assert!(
            top.abs_diff(*y) <= 6 && end.abs_diff(*x) <= 10,
            "{editing:?} vs {committed:?}"
        );
    }
    pictures(&mut app, "committed");
}

/// A finished note on the page, its drawn frame in the window, and nothing
/// chosen.
fn finished(words: &str) -> (AppHarness, iced::Rectangle) {
    let mut app = feedback(900.);
    start(&mut app, Point::new(120., 165.));
    type_text_in_app(&mut app, words);
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    let frame = outline(&mut app);
    (app, frame)
}

/// Empty page, clear of the notes.
const AWAY: iced::Point = iced::Point::new(620., 560.);

/// The only box as it is drawn now, whatever is being done to it.
fn shown(app: &AppHarness) -> Annotation {
    let viewer = app.viewer();
    viewer
        .shown_box()
        .or_else(|| viewer.preview())
        .map(|(_, mark)| mark)
        .unwrap_or_else(|| viewer.markup.get(&0).unwrap().annotations[0].clone())
}

/// The line around it, in the window.
fn outline(app: &mut AppHarness) -> iced::Rectangle {
    let canvas = app.scroller().0;
    let viewer = app.viewer();
    let frame = viewer.typing_frame(&shown(app));
    let at = |x, y| {
        let (left, top) = viewer.layout.to_document(0, Point::new(x, y)).unwrap();
        let (left, top) = (left - viewer.view.x, top - viewer.view.y);
        iced::Point::new(canvas.x + left, canvas.y + top)
    };
    let (start, end) = (at(frame.x0, frame.y0), at(frame.x1, frame.y1));
    iced::Rectangle::new(start, iced::Size::new(end.x - start.x, end.y - start.y))
}

/// Whether coral is drawn at each of the points around `frame`: its corners
/// and the middles of its sides.
fn coral(app: &mut AppHarness, frame: iced::Rectangle) -> (bool, bool) {
    app.settle(vec![]);
    let (w, _, pixels) = render_app_rgba(app, cove_theme(false));
    let near = |x: f32, y: f32| {
        let (x, y) = ((x * 2.) as i32, (y * 2.) as i32);
        (-3..=3).any(|dx| {
            (-3..=3).any(|dy| {
                let at = ((y + dy) as usize * w as usize + (x + dx) as usize) * 4;
                matches!(pixels[at..at + 3], [150..230, 60..150, 30..130])
            })
        })
    };
    let (x, y, right, bottom) = (
        frame.x,
        frame.y,
        frame.x + frame.width,
        frame.y + frame.height,
    );
    let corners = [
        (x, y + 9.),
        (right, y + 9.),
        (x, bottom - 9.),
        (right, bottom - 9.),
    ];
    let sides = [
        (frame.center_x() + 11., y),
        (frame.center_x() + 11., bottom),
    ];
    let all = |at: &[(f32, f32)]| {
        let drawn: Vec<_> = at.iter().map(|(x, y)| near(*x, *y)).collect();
        assert!(drawn.iter().all(|d| *d == drawn[0]), "{drawn:?}");
        drawn[0]
    };
    (all(&corners), all(&sides))
}

#[test]
fn corners_when_pointed_at_join_when_clicked_and_go_when_finished() {
    let (mut app, frame) = finished("Right idea! Check your units: power is in watts.");
    let middle = frame.center();
    assert_eq!(coral(&mut app, frame), (false, false), "only the words");
    let plain = render_app_rgba(&mut app, cove_theme(false));
    move_pointer(&mut app, middle);
    pictures(&mut app, "outline-pointed");
    assert_eq!(coral(&mut app, frame), (true, false), "four corners");
    toolbar_click(&mut app, middle);
    assert!(app.viewer().edit.text.is_none());
    pictures(&mut app, "outline-chosen");
    assert_eq!(coral(&mut app, frame), (true, true), "one outline");
    toolbar_click(&mut app, middle);
    assert!(app.viewer().edit.text.is_some(), "a second click types");
    pictures(&mut app, "outline-typing");
    assert_eq!(coral(&mut app, frame), (true, true));
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    assert_eq!(coral(&mut app, frame), (false, false));
    assert!(render_app_rgba(&mut app, cove_theme(false)) == plain);
}

#[test]
fn a_second_click_puts_the_caret_there() {
    let (mut app, frame) = finished("Right idea! Check your units: power is in watts.");
    let word = iced::Point::new(frame.x + 14., frame.y + frame.height * 0.7);
    toolbar_click(&mut app, word);
    toolbar_click(&mut app, word);
    type_text_in_app(&mut app, "its ");
    let (mark, _) = close_and_read(app, "Caret");
    assert_eq!(
        mark.contents,
        "Right idea! Check your units: its power is in watts."
    );
}

#[test]
fn the_page_shows_through_a_box_being_typed_in() {
    let mut app = pdf_fixture_with(900., "Printed.pdf", |path| {
        let page = prev_test_kit::PdfBuilder::V1_7.assemble(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R >>".to_vec(),
            prev_test_kit::fixture::stream_object("", b"0.1 g 120 580 160 40 re f"),
        ]);
        std::fs::write(path, page).unwrap();
    });
    finish_sharp(&mut app);
    let dark = |app: &mut AppHarness| {
        let (w, _, pixels) = render_app_rgba(app, cove_theme(false));
        let rows = pixels.chunks_exact(w as usize * 4).skip(200);
        rows.flat_map(|row| row.as_chunks::<4>().0)
            .filter(|c| c[0] < 90 && c[1] < 90 && c[2] < 90)
            .count()
    };
    let before = dark(&mut app);
    assert!(before > 1000);
    start(&mut app, Point::new(130., 180.));
    pictures(&mut app, "outline-over-words");
    assert!(dark(&mut app) >= before * 9 / 10);
}

/// Drags from `from` by `by` in small steps and lets go, with `check` at each.
fn drag(
    app: &mut AppHarness,
    from: iced::Point,
    by: iced::Vector,
    mut check: impl FnMut(&mut AppHarness, iced::Vector),
) {
    move_pointer(app, from);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    app.settle(vec![]);
    let steps = (by.x.hypot(by.y) / 2.5).ceil();
    for step in 1..=steps as usize {
        let gone = by * (step as f32 / steps);
        move_pointer(app, from + gone);
        check(app, gone);
    }
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
}

#[test]
fn the_words_of_a_chosen_box_fill_it_as_it_follows_the_pointer() {
    let words = "Right idea! Check your units: power is in watts.";
    for ((x, y), by, name) in [
        ((1., 1.), iced::Vector::new(190., 120.), "Corner"),
        ((-1., -1.), iced::Vector::new(40., -60.), "Top left"),
        ((1., 0.), iced::Vector::new(130., 0.), "Side"),
    ] {
        let (mut app, was) = finished(words);
        toolbar_click(&mut app, was.center());
        app.settle(vec![]);
        let grip = iced::Point::new(
            was.center_x() + x * was.width / 2.,
            was.center_y() + y * was.height / 2.,
        );
        let mut size = shown(&app).style.font_size;
        drag(&mut app, grip, by, |app, gone| {
            let now = outline(app);
            // The held side is under the pointer and the other stays put.
            let moved = |side: f32, was: (f32, f32), now: (f32, f32), gone: f32| {
                let (low, high) = match side {
                    -1. => (gone, 0.),
                    1. => (0., gone),
                    _ => (0., 0.),
                };
                (now.0 - was.0 - low)
                    .abs()
                    .max((now.1 - was.1 - high).abs())
            };
            let off = moved(
                x,
                (was.x, was.x + was.width),
                (now.x, now.x + now.width),
                gone.x,
            )
            .max(moved(
                y,
                (was.y, was.y + was.height),
                (now.y, now.y + now.height),
                gone.y,
            ));
            assert!(off < 0.3, "{name}: {off} pixels away after {gone:?}");
            let next = shown(app).style.font_size;
            assert!((next - size).abs() < 0.8, "{name}: from {size} to {next}");
            size = next;
            if (gone.x - by.x / 2.).abs() < 1.3 {
                pictures(app, &format!("fill-{name}"));
            }
        });
        let left = shown(&app);
        assert_eq!(left.style.font_size, size);
        assert_ne!(size, 14.);
        pictures(&mut app, &format!("filled-{name}"));
        let (mark, text) = close_and_read(app, name);
        assert_eq!(mark.style.font_size, size);
        assert!((mark.rect.height() - left.rect.height()).abs() < 0.01);
        let rows = left.placed_text().last().unwrap().row + 1;
        let saved: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(
            saved.iter().filter(|l| l.trim() != "1").count(),
            rows,
            "{text}"
        );
    }
}

/// One Undo takes back a whole drag, words and box together, and Redo
/// brings both back.
#[test]
fn undo_takes_back_a_resize_in_one_step() {
    let (mut app, was) = finished("Right idea! Check your units.");
    let before = shown(&app);
    toolbar_click(&mut app, was.center());
    app.settle(vec![]);
    let corner = was.position() + iced::Vector::new(was.width, was.height);
    drag(&mut app, corner, iced::Vector::new(150., 90.), |_, _| {});
    let after = shown(&app);
    assert!(after.style.font_size > before.style.font_size + 1.);
    for (action, want) in [(Action::Undo, &before), (Action::Redo, &after)] {
        app.shortcut(action);
        finish(&mut app);
        let now = shown(&app);
        assert_eq!(now.style.font_size, want.style.font_size, "{action:?}");
        assert!((now.rect.x1 - want.rect.x1).abs() < 0.01, "{action:?}");
        assert!((now.rect.y1 - want.rect.y1).abs() < 0.01, "{action:?}");
    }
}

/// Dragging the left side in stops where the words need the room: the right
/// side never moves, typing or not, with wrap on or off.
#[test]
fn the_side_across_from_the_pointer_never_moves() {
    for (wrap, typing) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut app = feedback(900.);
        start(&mut app, Point::new(200., 165.));
        type_text_in_app(&mut app, "Incomprehensibilities! Check your units.");
        if !wrap {
            let size = label_bounds(&mut app, "14").unwrap().center();
            toolbar_click(&mut app, size + iced::Vector::new(157., 0.));
        }
        if !typing {
            toolbar_click(&mut app, AWAY);
            finish_sharp(&mut app);
            let at = outline(&mut app).center();
            toolbar_click(&mut app, at);
        }
        let was = outline(&mut app);
        let side = was.position() + iced::Vector::new(0., was.height / 2.);
        let by = iced::Vector::new(was.width + 20., 0.);
        drag(&mut app, side, by, |app, gone| {
            let now = outline(app);
            let off = now.x + now.width - was.x - was.width;
            assert!(
                off.abs() < 0.3,
                "wrap {wrap}, typing {typing}: {off} after {gone:?}"
            );
        });
        let now = outline(&mut app);
        assert!((now.x + now.width - was.x - was.width).abs() < 0.3);
        // Typed in with wrap off, the words already need the whole width.
        assert_eq!(now.width < was.width - 1., wrap || !typing);
    }
}

/// A box saved with no room around its words, as other programs do, grows
/// with the pointer from the first pixel: nothing leaps and falls back.
#[test]
fn a_tight_box_grows_evenly() {
    use prev_pdf::engine::Engine;
    let words = "Right idea! Check your units, then the final result.";
    for width in (90..300).step_by(14) {
        let mut app = pdf_fixture_with(900., "Tight.pdf", |path| {
            numbered_packet(path, &[(612, 792)]);
            let mut doc = prev_pdf::mupdf_engine::MupdfEngine.open(path).unwrap();
            let mut mark = Annotation::new(
                "tight",
                prev_pdf::annotation::Kind::FreeText,
                prev_pdf::geometry::Rect::new(120., 160., 120. + width as f32, 160.),
            );
            mark.style.color = None;
            mark.style.font_size = 14.;
            mark.contents = words.into();
            mark.rect = mark.fitted_text(prev_pdf::geometry::Size::new(612., 792.));
            mark.rect.y1 -= 2.;
            doc.add_annotation(0, &mark, None).unwrap();
            std::fs::write(path, doc.save().unwrap()).unwrap();
        });
        finish_sharp(&mut app);
        let at = outline(&mut app).center();
        toolbar_click(&mut app, at);
        finish_sharp(&mut app);
        let was = outline(&mut app);
        let corner = was.position() + iced::Vector::new(was.width, was.height);
        let mut size = 14.;
        drag(
            &mut app,
            corner,
            iced::Vector::new(90., 60.),
            |app, gone| {
                let (now, next) = (outline(app), shown(app).style.font_size);
                let off = (now.width - was.width - gone.x)
                    .abs()
                    .max((now.height - was.height - gone.y).abs());
                assert!(off < 4., "{width} wide: {off} away after {gone:?}");
                assert!(
                    next > size - 0.15,
                    "{width} wide: {size} fell to {next} after {gone:?}"
                );
                size = next;
            },
        );
        assert!(size > 14.5);
    }
}

#[test]
fn a_box_being_typed_in_keeps_its_words_their_size_and_the_height_it_is_given() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(120., 165.));
    type_text_in_app(&mut app, "Right idea! Check your units: power is in watts.");
    let was = outline(&mut app);
    let corner = was.position() + iced::Vector::new(was.width, was.height);
    // Past the width a new box has, and back.
    for by in [iced::Vector::new(160., 70.), iced::Vector::new(-130., 20.)] {
        let was = outline(&mut app);
        let corner = was.position() + iced::Vector::new(was.width, was.height);
        drag(&mut app, corner, by, |app, gone| {
            let now = outline(app);
            assert!((now.width - was.width - gone.x).abs() < 0.3, "{gone:?}");
            assert!((now.height - was.height - gone.y).abs() < 0.3, "{gone:?}");
            assert_eq!(shown(app).style.font_size, 14.);
        });
    }
    let now = outline(&mut app);
    assert!((now.x + now.width - corner.x - 30.).abs() < 0.5);
    pictures(&mut app, "typing-tall");
    let file = close(app);
    // It opens as it was left, and typing in it leaves it so.
    let mut app = pdf_fixture_with(900., "Tall.pdf", |path| {
        std::fs::write(path, file).unwrap();
    });
    assert!(shown(&app).has_spare_height());
    finish_sharp(&mut app);
    let again = outline(&mut app);
    assert!((again.width - now.width).abs() < 0.5 && (again.height - now.height).abs() < 0.5);
    for _ in 0..2 {
        toolbar_click(&mut app, again.center());
    }
    type_text_in_app(&mut app, " Good.");
    assert!((outline(&mut app).height - now.height).abs() < 0.5);
}

#[test]
fn each_note_remembers_whether_its_words_wrap() {
    let mut app = feedback(900.);
    for (y, off) in [(165., false), (300., true), (420., false)] {
        start(&mut app, Point::new(120., y));
        type_text_in_app(&mut app, "Check the final result and include the units.");
        if off {
            let size = label_bounds(&mut app, "14").unwrap().center();
            toolbar_click(&mut app, size + iced::Vector::new(157., 0.));
        }
        toolbar_click(&mut app, iced::Point::new(700., 150.));
        app.settle(vec![]);
    }
    let file = close(app);
    let app = pdf_fixture_with(900., "Wraps.pdf", |path| {
        std::fs::write(path, file).unwrap();
    });
    let marks = &app.viewer().markup.get(&0).unwrap().annotations;
    let rows = |mark: &Annotation| mark.placed_text().last().unwrap().row + 1;
    assert_eq!(marks.iter().map(rows).collect::<Vec<_>>(), [2, 1, 2]);
}

#[test]
fn the_menu_stays_put_when_a_preview_meets_the_edge_of_the_page() {
    let mut app = pdf_fixture_with(900., "Practice review.pdf", |path| {
        numbered_packet(path, &[(612, 420)])
    });
    start(&mut app, Point::new(400., 360.));
    type_feedback(&mut app);
    toolbar_click_label(&mut app, "14");
    let option = label_bounds(&mut app, "24").unwrap().center();
    for _ in 0..3 {
        move_pointer(&mut app, option);
        assert_eq!(label_bounds(&mut app, "24").unwrap().center(), option);
    }
    let field = text_inputs(&mut app)
        .into_iter()
        .find(|r| r.y > 60.)
        .unwrap();
    toolbar_click(&mut app, field.center());
    type_text_in_app(&mut app, "1");
    let (_, shown) = app.viewer().shown_box().unwrap();
    assert_eq!(shown.style.font_size, 14., "typing a size ends the preview");
}

#[test]
fn bold_chosen_first_outlives_deleting_the_words() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(145., 165.));
    let bold = label_bounds(&mut app, "14").unwrap().center() + iced::Vector::new(56., 0.);
    toolbar_click(&mut app, bold);
    type_text_in_app(&mut app, "No");
    for _ in 0..3 {
        app.settle(vec![named_key(Named::Backspace)]);
    }
    type_text_in_app(&mut app, "Yes.");
    let (mark, _) = close_and_read(app, "Bold kept");
    assert_eq!(mark.contents, "Yes.");
    assert!(!mark.runs.is_empty() && mark.runs.iter().all(|run| run.bold));
}

/// The pixels of the words and of the corners around them, while typing.
type Pixels = Vec<(usize, usize)>;
fn words_and_corners(app: &mut AppHarness) -> (Pixels, Pixels) {
    move_pointer(app, iced::Point::new(700., 600.));
    let menu = label_bounds(app, "14").unwrap().y - 14.;
    let (w, _, pixels) = render_top_rgba(app, cove_theme(false), menu);
    let (mut words, mut corners) = (Vec::new(), Vec::new());
    for (y, row) in pixels.chunks_exact(w as usize * 4).enumerate().skip(130) {
        for (x, c) in row.as_chunks::<4>().0.iter().enumerate().take(1500) {
            match c {
                [0..90, 0..90, 0..90, _] => words.push((x, y)),
                [150..230, 60..140, 30..110, _] => corners.push((x, y)),
                _ => {}
            }
        }
    }
    (words, corners)
}

#[test]
fn the_space_around_the_words_is_even() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(145., 165.));
    type_text_in_app(&mut app, "Hp, good work");
    let (mut words, corners) = words_and_corners(&mut app);
    // The first two letters reach as high and as low as any, and the caret
    // is past them.
    let left = words.iter().min().unwrap().0;
    words.retain(|(x, _)| *x < left + 60);
    let rows = |of: &[(usize, usize)]| {
        let rows = of.iter().map(|(_, y)| *y);
        (rows.clone().min().unwrap(), rows.max().unwrap())
    };
    let ((top, bottom), (first, last)) = (rows(&words), rows(&corners));
    let beside = left - corners.iter().min().unwrap().0;
    let (above, below) = (top - first, last - bottom);
    assert!(
        above.abs_diff(beside) <= 5 && below.abs_diff(beside) <= 5,
        "{above} above, {below} below, {beside} beside"
    );
}

#[test]
fn words_that_break_at_a_hyphen_stay_inside_the_corners_and_save_as_shown() {
    for (name, typed, lines) in [
        (
            "Hyphen",
            "Good work, check your step-by-step calculation.",
            ["Good work, check your step-by-", "step calculation."],
        ),
        (
            "Slash",
            "Check your units: kilojoules/kilogram/kelvin.",
            ["Check your units: kilojoules/", "kilogram/kelvin."],
        ),
    ] {
        let mut app = feedback(900.);
        start(&mut app, Point::new(145., 165.));
        type_text_in_app(&mut app, typed);
        let (words, corners) = words_and_corners(&mut app);
        let end = |of: &[(usize, usize)]| of.iter().max().unwrap().0;
        assert!(end(&words) + 10 < end(&corners), "{name}");
        let (mark, text) = close_and_read(app, name);
        assert_eq!(mark.contents, typed);
        let saved: Vec<_> = text.lines().map(str::trim).take(2).collect();
        assert_eq!(saved, lines);
    }
}

#[test]
fn the_page_beside_a_short_note_is_free() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(100., 118.));
    type_text_in_app(&mut app, "Hi");
    let beside = handle(&mut app, 1, 0) + iced::Vector::new(80., 0.);
    for _ in 0..2 {
        // Ends the typing, then lets go of the note.
        toolbar_click(&mut app, beside);
        finish_sharp(&mut app);
    }
    assert!(app.viewer().edit.text.is_none());
    assert!(app.viewer().selected_annotation().is_none());
    app.tell_pdf(PdfMessage::Editing(EditMessage::SetTool(
        prev::pdf::markup::Tool::Eraser,
    )));
    move_pointer(&mut app, beside);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    move_pointer(&mut app, beside + iced::Vector::new(40., 0.));
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    app.settle(vec![]);
    let (mark, _) = close_and_read(app, "Beside");
    assert_eq!(mark.contents, "Hi");
}

/// The first and last rows of the words in the window, in its pixels. The
/// caret is too thin to count.
fn word_rows(app: &mut AppHarness) -> (usize, usize) {
    finish_sharp(app);
    let frame = outline(app);
    let (w, _, pixels) = render_app_rgba(app, cove_theme(false));
    let (left, right) = (
        frame.x as usize * 2 + 6,
        (frame.x + frame.width) as usize * 2 - 6,
    );
    let dark = |y: &usize| {
        let row = &pixels[y * w as usize * 4..][left * 4..right * 4];
        let dark = row
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|c| c[..3].iter().all(|c| *c < 110));
        dark.count() > 3
    };
    let mut rows =
        (frame.y as usize * 2 + 4..(frame.y + frame.height) as usize * 2 - 4).filter(dark);
    let first = rows.next().unwrap();
    (first, rows.next_back().unwrap())
}

#[test]
fn the_words_stay_put_when_typing_ends_and_when_a_drag_does() {
    for bold in [false, true] {
        let mut app = feedback(900.);
        start(&mut app, Point::new(120., 165.));
        if bold {
            let size = label_bounds(&mut app, "14").unwrap().center();
            toolbar_click(&mut app, size + iced::Vector::new(56., 0.));
        }
        type_text_in_app(&mut app, "HHH HHH");
        let typed = word_rows(&mut app);
        toolbar_click(&mut app, AWAY);
        finish_sharp(&mut app);
        let page = word_rows(&mut app);
        let close =
            |a: (usize, usize), b: (usize, usize)| a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2;
        assert!(close(typed, page), "typed {typed:?}, page {page:?}");

        let frame = outline(&mut app);
        toolbar_click(&mut app, frame.center());
        app.settle(vec![]);
        let corner = frame.position() + iced::Vector::new(frame.width, frame.height);
        let mut live = (0, 0);
        drag(
            &mut app,
            corner,
            iced::Vector::new(60., 40.),
            |app, gone| {
                if gone.x == 60. {
                    live = word_rows(app);
                }
            },
        );
        finish_sharp(&mut app);
        let page = word_rows(&mut app);
        assert!(close(live, page), "dragged {live:?}, page {page:?}");
    }
}

/// How much ink the words of the note have in the window, whatever else is
/// on the page near them.
fn ink(app: &mut AppHarness) -> usize {
    let (_, _, pixels) = render_app_rgba(app, cove_theme(false));
    let top = pixels.len() / 10;
    let dark = |c: &&[u8; 4]| c[..3].iter().all(|c| *c < 110);
    pixels[top..].as_chunks::<4>().0.iter().filter(dark).count()
}

/// A finished note opened again and resized shows its words once: the page's
/// own picture of them does not stretch along underneath.
#[test]
fn resizing_a_reopened_note_shows_its_words_once() {
    let (mut app, frame) = finished("Right idea! Check your units: power is in watts.");
    for _ in 0..2 {
        toolbar_click(&mut app, frame.center());
        finish_sharp(&mut app);
    }
    assert!(app.viewer().edit.text.is_some());
    let side = outline(&mut app);
    let side = side.position() + iced::Vector::new(side.width, side.height / 2.);
    let opened = ink(&mut app);
    drag(&mut app, side, iced::Vector::new(120., 0.), |app, gone| {
        let now = ink(app);
        assert!(
            now < opened + opened / 5,
            "{opened} dark pixels became {now} after {gone:?}"
        );
        if gone.x == 60. {
            pictures(app, "reopened");
        }
    });
}

/// Typing a letter and taking it back leaves nothing lying over the page.
#[test]
fn a_letter_taken_back_leaves_the_page_itself_showing() {
    let mut app = feedback(900.);
    start(&mut app, Point::new(120., 165.));
    type_text_in_app(&mut app, "Check your units.");
    let was = outline(&mut app);
    let corner = was.position() + iced::Vector::new(was.width, was.height);
    drag(&mut app, corner, iced::Vector::new(40., 60.), |_, _| {});
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    toolbar_click(&mut app, AWAY);
    for _ in 0..2 {
        toolbar_click(&mut app, was.center());
        finish_sharp(&mut app);
    }
    let before = shown(&app);
    type_text_in_app(&mut app, "x");
    app.tell_pdf(PdfMessage::Editing(EditMessage::TextAction(
        iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Backspace),
    )));
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    assert!(app.viewer().edit.text.is_none());
    assert_eq!(shown(&app), before);
    assert!(app.viewer().lift_images(0).is_none());
}

/// Where a point of the window is on the first page, which it may be off.
fn on_page(app: &mut AppHarness, at: iced::Point) -> Point {
    let canvas = app.scroller().0;
    let viewer = app.viewer();
    let (x, y) = (
        at.x - canvas.x + viewer.view.x,
        at.y - canvas.y + viewer.view.y,
    );
    viewer.layout.to_page(0, x, y).unwrap()
}

/// One page 612 points wide and 396 tall as the window shows it, the whole
/// of it in view unless it is `Zoomed`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Sheet {
    Plain,
    /// Stored on its side and turned.
    Turned,
    /// Cut out of a larger sheet.
    Cut,
    /// Larger than the window, so their edges are apart.
    Zoomed,
}

fn sheet(sheet: Sheet) -> AppHarness {
    load_toolbar_picture_fonts();
    let boxes = match sheet {
        Sheet::Plain | Sheet::Zoomed => "/MediaBox [0 0 612 396]",
        Sheet::Turned => "/MediaBox [0 0 396 612] /Rotate 90",
        Sheet::Cut => "/MediaBox [0 0 700 500] /CropBox [44 52 656 448]",
    };
    let mut app = pdf_fixture_with(900., "Graded.pdf", |path| {
        let page = format!("<< /Type /Page /Parent 2 0 R {boxes} /Resources << >> >>");
        let file = prev_test_kit::PdfBuilder::V1_7.assemble(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            page.into_bytes(),
        ]);
        std::fs::write(path, file).unwrap();
    });
    if sheet == Sheet::Zoomed {
        app.tell_pdf(PdfMessage::Zoom(prev::pdf::viewer::Zoom::To(2.5)));
    }
    finish_sharp(&mut app);
    app
}

/// The pointer goes out of the window, as macOS reports it during a drag.
fn leave(app: &mut AppHarness) {
    app.pointer = mouse::Cursor::Unavailable;
    app.mouse(mouse::Event::CursorLeft);
}

fn glide(app: &mut AppHarness, from: iced::Point, to: iced::Point) {
    for step in 1..=8 {
        move_pointer(app, from + (to - from) * (step as f32 / 8.));
    }
}

/// A box dragged towards `edge` of the window, out of it and back, with or
/// without letting go out there. A box being typed in is held by the side of
/// its frame, which stretches it, and one only chosen by its words, which
/// moves it. Wherever the pointer is, the box is there, as far as the page
/// allows, and the saved page has it where it was left.
fn drag_out_and_back(on: Sheet, words: &str, edge: (i8, i8), typed: bool, let_go: bool) {
    let case = format!("{on:?} {words:?} {edge:?} typed {typed} let go {let_go}");
    let mut app = sheet(on);
    let view = app.viewer().view;
    let middle = (view.x + view.width / 2., view.y + view.height / 2.);
    let (_, at) = app.viewer().layout.hit(middle.0, middle.1).unwrap();
    start(&mut app, at);
    type_text_in_app(&mut app, words);
    if !typed {
        toolbar_click(&mut app, AWAY);
        finish_sharp(&mut app);
        // Beside where it is held next, which would be a double click.
        let chosen = outline(&mut app).center() + iced::Vector::new(8., 0.);
        toolbar_click(&mut app, chosen);
        finish_sharp(&mut app);
    }
    assert_eq!(app.viewer().edit.text.is_some(), typed, "{case}");
    let page = app.viewer().info.page_sizes[0];
    let grip = |app: &mut AppHarness| {
        if typed {
            handle(app, edge.0, edge.1)
        } else {
            outline(app).center()
        }
    };
    // Where the box is once the pointer has gone from `from` to `to`.
    let follows = |was: &Annotation, now: &Annotation, from: Point, to: Point, when: &str| {
        let by = (to.x - from.x, to.y - from.y);
        let (frame, is) = (was.snug_text(), now.snug_text());
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.05, "{case}, {when}: {is:?}");
        match edge {
            _ if !typed => {
                let x = by.0.clamp(-frame.x0, page.width - frame.x1);
                let y = by.1.clamp(-frame.y0, page.height - frame.y1);
                near(is.x0, frame.x0 + x);
                near(is.y0, frame.y0 + y);
                near(is.width(), frame.width());
            }
            (1, _) => near(is.x1, (frame.x1 + by.0).min(page.width)),
            (-1, _) => near(is.x0, (frame.x0 + by.0).max(0.)),
            (_, 1) => near(is.y1, (frame.y1 + by.1).min(page.height)),
            _ => near(is.y0, (frame.y0 + by.1).max(0.)),
        }
    };
    let towards = iced::Vector::new(edge.0 as f32, edge.1 as f32);
    let from = grip(&mut app);
    let outside = iced::Point::new(
        [-40., from.x, app.size.width + 40.][(edge.0 + 1) as usize],
        [-40., from.y, app.size.height + 40.][(edge.1 + 1) as usize],
    );
    let back = from + towards * 20.;
    let mut was = shown(&app);
    move_pointer(&mut app, from);
    let mut held = on_page(&mut app, from);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    finish(&mut app);
    glide(&mut app, from, outside - towards * 41.);
    leave(&mut app);
    move_pointer(&mut app, outside);
    let out = on_page(&mut app, outside);
    follows(&was, &shown(&app), held, out, "out of the window");
    let mut last = outside;
    if let_go {
        app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        finish_sharp(&mut app);
        assert!(app.viewer().dragged_handle().is_none(), "{case}: let go");
        follows(&was, &shown(&app), held, out, "let go out there");
        was = shown(&app);
        last = grip(&mut app);
        move_pointer(&mut app, last);
        held = on_page(&mut app, last);
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        finish(&mut app);
    }
    glide(&mut app, last, back);
    let to = on_page(&mut app, back);
    follows(&was, &shown(&app), held, to, "pulled back");
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish_sharp(&mut app);
    assert!(app.viewer().dragged_handle().is_none(), "{case}: the end");
    let left = shown(&app);
    follows(&was, &left, held, to, "let go");
    let (saved, text) = close_and_read(app, "Pulled");
    assert_eq!(saved.contents, words, "{case}");
    assert!(text.contains(words.split(' ').next().unwrap()), "{case}");
    let (left, saved) = (left.snug_text(), saved.snug_text());
    assert!(
        (saved.x0 - left.x0).abs() < 0.05 && (saved.y0 - left.y0).abs() < 0.05,
        "{case}: saved at {saved:?}, left at {left:?}"
    );
}

const GRADE: &str = "9/10";

/// One test for each edge, so that they can run side by side.
macro_rules! each_edge {
    ($($name:ident: $edge:expr, typed $typed:expr, let go $let_go:expr;)*) => {$(
        mod $name {
            use super::*;

            #[test]
            fn a_box_dragged_out_of_the_window_follows_the_pointer_back() {
                for typed in [false, true] {
                    drag_out_and_back(Sheet::Plain, GRADE, $edge, typed, false);
                    drag_out_and_back(Sheet::Zoomed, GRADE, $edge, typed, false);
                }
            }

            #[test]
            fn a_box_let_go_outside_the_window_rests_at_the_edge_and_can_be_dragged_back() {
                drag_out_and_back(Sheet::Plain, GRADE, $edge, false, true);
                // The top of the frame of a box at the top of the page is
                // above the window, so no pointer reaches it there.
                if $edge != (0, -1) {
                    drag_out_and_back(Sheet::Plain, GRADE, $edge, true, true);
                }
            }

            /// Each kind of page with each state of the box, let go and not.
            #[test]
            fn a_box_on_a_turned_or_cut_page_or_with_wrapped_words_follows_the_pointer_back() {
                let wrapped = "Explain your reasoning and check the final result with units.";
                for (on, words) in [
                    (Sheet::Turned, GRADE),
                    (Sheet::Cut, GRADE),
                    (Sheet::Plain, wrapped),
                ] {
                    drag_out_and_back(on, words, $edge, $typed, $let_go);
                    drag_out_and_back(on, words, $edge, !$typed, !$let_go);
                }
            }
        }
    )*};
}
each_edge! {
    right: (1, 0), typed true, let go true;
    left: (-1, 0), typed false, let go true;
    top: (0, -1), typed true, let go false;
    bottom: (0, 1), typed false, let go false;
}

/// The pointer can leave and the button come up with no move in between, so
/// the release comes without a place.
#[test]
fn a_box_let_go_just_as_the_pointer_leaves_stays_where_it_was_dragged() {
    let mut app = sheet(Sheet::Plain);
    start(&mut app, Point::new(300., 200.));
    type_text_in_app(&mut app, GRADE);
    toolbar_click(&mut app, AWAY);
    finish_sharp(&mut app);
    let from = outline(&mut app).center();
    move_pointer(&mut app, from);
    let was = shown(&app).snug_text();
    let held = on_page(&mut app, from);
    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
    finish(&mut app);
    let to = from + iced::Vector::new(60., 40.);
    glide(&mut app, from, to);
    let to = on_page(&mut app, to);
    leave(&mut app);
    app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
    finish_sharp(&mut app);
    assert!(app.viewer().dragged_handle().is_none());
    let (saved, _) = close_and_read(app, "Dropped");
    let is = saved.snug_text();
    let moved = (is.x0 - was.x0, is.y0 - was.y0);
    assert!(
        (moved.0 - to.x + held.x).abs() < 0.05 && (moved.1 - to.y + held.y).abs() < 0.05,
        "{is:?} from {was:?}"
    );
}

fn text_tool(app: &mut AppHarness) {
    use prev::pdf::markup::Tool;
    app.tell_pdf(PdfMessage::Editing(EditMessage::SetTool(Tool::TextBox)));
}

/// The text boxes of the first page of the file at `path`, by their words.
fn saved_boxes(path: &std::path::Path) -> Vec<Annotation> {
    use prev_pdf::{engine::Engine, mupdf_engine::MupdfEngine};
    let mut marks = MupdfEngine.open(path).unwrap().annotations(0).unwrap();
    marks.sort_by(|a, b| a.contents.cmp(&b.contents));
    marks
}

/// With the text tool on, a click on a box made earlier types in it where it
/// was clicked, a drag moves it, and a click on the bare page still makes a
/// new box. The words being typed elsewhere are kept, and nothing empty is
/// left on the saved page.
#[test]
fn the_text_tool_types_in_and_moves_the_boxes_already_made() {
    let mut app = feedback(900.);
    let path = app.pdf().path().to_owned();
    text_tool(&mut app);
    let (first, second) = (iced::Point::new(200., 200.), iced::Point::new(200., 400.));
    toolbar_click(&mut app, first);
    type_text_in_app(&mut app, "First");
    toolbar_click(&mut app, second);
    type_text_in_app(&mut app, "Second");
    let made = typing(&app).annotation.id.clone();
    // Into the first, before its words, while the second is typed in.
    finish_sharp(&mut app);
    toolbar_click(&mut app, first + iced::Vector::new(3., 12.));
    finish_sharp(&mut app);
    let edit = typing(&app);
    assert_eq!(
        edit.content.text().trim_end(),
        "First",
        "the first box opens"
    );
    assert_ne!(edit.annotation.id, made);
    type_text_in_app(&mut app, "My ");
    // A drag moves the second and types in neither. The pointer shows
    // which it will be: a box to hold, or bare page for a new one.
    let words = second + iced::Vector::new(20., 12.);
    move_pointer(&mut app, iced::Point::new(500., 300.));
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Crosshair);
    move_pointer(&mut app, words);
    assert_eq!(reading_cursor(&mut app), mouse::Interaction::Idle);
    let before = app.viewer().markup[&0].annotations.clone();
    let was = before.iter().find(|mark| mark.id == made).unwrap();
    drag(&mut app, words, iced::Vector::new(90., 60.), |_, _| {});
    finish_sharp(&mut app);
    assert!(app.viewer().edit.text.is_none(), "a drag only moves");
    let scale = prev::pdf::layout::points_to_pixels(app.viewer().layout.zoom);
    let moved = app.viewer().annotation(0, &made).unwrap().rect;
    assert!(
        (moved.x0 - was.rect.x0 - 90. / scale).abs() < 0.05
            && (moved.y0 - was.rect.y0 - 60. / scale).abs() < 0.05,
        "{moved:?} from {:?}",
        was.rect
    );
    // The bare page still takes a new box, and an empty one leaves nothing.
    toolbar_click(&mut app, iced::Point::new(500., 300.));
    assert!(typing(&app).fresh && typing(&app).content.text().trim().is_empty());
    toolbar_click(&mut app, iced::Point::new(500., 500.));
    type_text_in_app(&mut app, "Third");
    assert_eq!(app.viewer().edit.tool, prev::pdf::markup::Tool::TextBox);

    let mut driver = super::Driver::new();
    driver.prev = app.prev;
    driver.close_and_wait(app.id, super::LIMIT);
    let saved = saved_boxes(&path);
    let words: Vec<_> = saved.iter().map(|mark| mark.contents.as_str()).collect();
    assert_eq!(words, ["My First", "Second", "Third"]);
    let at = |mark: &Annotation| (mark.rect.x0, mark.rect.y0);
    let (x, y) = at(&saved[0]);
    let kept = at(before.iter().find(|mark| mark.id != made).unwrap());
    assert!((x - kept.0).abs() < 0.05 && (y - kept.1).abs() < 0.05);
    let (x, y) = at(&saved[1]);
    assert!((x - moved.x0).abs() < 0.05 && (y - moved.y0).abs() < 0.05);
    let output = std::process::Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        ["My First", "Second", "Third"]
            .iter()
            .all(|word| text.matches(word).count() == 1),
        "{text}"
    );
}
