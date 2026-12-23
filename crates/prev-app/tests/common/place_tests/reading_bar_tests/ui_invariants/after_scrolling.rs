//! A notch of the wheel glides for about a quarter of a second. A press on a
//! page still gliding holds it and acts on what is drawn under the pointer,
//! and on nothing else. A page command after a scroll acts on the page in
//! view, and the wheel stops at an end and still works once a menu has
//! closed. What the marks saved is read back from the file with qpdf, outside
//! Cove.

use super::context_menus::{right_click, wait_page_text};
use super::laser_bar_drag::long_markdown;
use super::motion::Stage;
use super::*;
use crate::app::save_tests::{qpdf_fields, qpdf_run};
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::{EditMessage, ToolSetting};

/// The marker beside question 6, the one each mark is meant for.
const GREEN: [u8; 3] = [51, 204, 77];
/// The middle of question 6 on its page, from the bottom.
const ROW: f32 = 547.;
/// One notch of the wheel, in lines and in points.
const NOTCH: (f32, f32) = (100. / continuity::LINE, 100.);

/// Twelve questions 34 pt apart on the first of two pages, each with its
/// grade to the right: a text box, or an empty field of a form.
fn graded(path: &Path, form: bool) {
    let mut text = "0.2 0.8 0.3 rg 110 536 70 22 re f 0 g".to_owned();
    let refs: String = (7..19).map(|n| format!("{n} 0 R ")).collect();
    let page = |more: &str| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] {more} >>").into_bytes()
    };
    let fields = if form {
        format!(
            "/AcroForm << /Fields [{refs}] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 5 0 R >> >> >>"
        )
    } else {
        String::new()
    };
    let mut grades = vec![];
    for k in 1..=12 {
        let y = 740 - 34 * k;
        text += &format!(" BT /F1 11 Tf 80 {} Td (Q{k}) Tj ET", y + 6);
        let kind = if form {
            format!("/Widget /FT /Tx /T (q{k})")
        } else {
            format!("/FreeText /Contents (Grade {k})")
        };
        grades.push(
            format!(
                "<< /Type /Annot /Subtype {kind} /Rect [200 {y} 420 {}] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>",
                y + 22
            )
            .into_bytes(),
        );
    }
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {fields} >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".to_vec(),
        page(&format!(
            "/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [{refs}]"
        )),
        pdf_fixtures::stream_object("", text.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        page("/Resources << >>"),
    ];
    objects.extend(grades);
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

/// The graded page at its actual size.
fn actual_size(form: bool, tool: Option<Tool>) -> Stage {
    load_test_fonts();
    let mut app = pdf_fixture_with(1100., "Graded.pdf", |path| graded(path, form));
    app.shortcut(Action::ActualSize);
    finish_sharp(&mut app);
    wait_page_text(&mut app, 0);
    if let Some(tool) = tool {
        app.send_pdf(P::Edit(EditMessage::SetTool(tool)));
        // Text boxes are kept from the eraser unless this is on.
        app.send_pdf(P::Edit(EditMessage::ToolSetting(
            ToolSetting::EraseTextBoxes(true),
            false,
        )));
        finish(&mut app);
    }
    Stage::new(app, true)
}

/// Where question 6's marker is drawn.
fn marker(stage: &mut Stage) -> iced::Point {
    let window = Rectangle::with_size(stage.app.size);
    color_box(&stage.image(), GREEN, window, 40)
        .expect("question 6 is drawn")
        .center()
}

fn notch(notches: f32) -> Event {
    Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Lines {
            x: 0.,
            y: notches * NOTCH.0,
        },
    })
}

/// Turns the wheel a notch and, while the page still glides, presses beside
/// question 6 as it is drawn then, `from` points from its marker. The button
/// is held for 100 ms, `across` points to the right at the end.
fn press_while_gliding(stage: &mut Stage, from: f32, across: f32) {
    let rest = marker(stage);
    stage.app.pointer = mouse::Cursor::Available(stage.app.scroller().0.center());
    stage.frame(vec![notch(-1.)]);
    for _ in 0..5 {
        stage.frame(vec![]);
    }
    let drawn = marker(stage);
    let gone = rest.y - drawn.y;
    assert!((20. ..80.).contains(&gone), "not mid-glide: {gone} pt");
    let start = drawn + Vector::new(from, 0.);
    let to = |stage: &mut Stage, at: iced::Point, then: Option<mouse::Event>| {
        stage.app.pointer = mouse::Cursor::Available(at);
        let mut events = vec![Event::Mouse(mouse::Event::CursorMoved { position: at })];
        events.extend(then.map(Event::Mouse));
        stage.frame(events);
    };
    to(
        stage,
        start,
        Some(mouse::Event::ButtonPressed(mouse::Button::Left)),
    );
    let held = marker(stage);
    for i in 1..=12 {
        if across == 0. {
            stage.frame(vec![]);
        } else {
            to(
                stage,
                start + Vector::new(across * i as f32 / 12., 0.),
                None,
            );
        }
    }
    let still = marker(stage);
    let end = start + Vector::new(across, 0.);
    to(
        stage,
        end,
        Some(mouse::Event::ButtonReleased(mouse::Button::Left)),
    );
    stage.rest();
    assert!(
        (held.y - still.y).abs() <= 1. && (held.y - drawn.y).abs() <= 1.,
        "the page moved under a held button: {drawn:?}, {held:?}, {still:?}"
    );
}

/// Turns the wheel over the middle of the document.
fn turn(app: &mut App, notches: f32) {
    let at = app.scroller().0.center();
    move_pointer(app, at);
    app.settle(vec![notch(notches)]);
}

fn save(app: &mut App) -> PathBuf {
    finish(app);
    app.shortcut(Action::Save);
    let start = Instant::now();
    while app.pdf().save_state() != prev::saving::SaveState::Saved {
        assert!(
            start.elapsed().as_secs() < 40,
            "{:?}",
            app.pdf().save_state()
        );
        finish(app);
    }
    app.pdf().path().to_owned()
}

type Mark = (String, [i32; 4]);

/// Page 1's marks as qpdf reads them: the words of a text box, or the kind
/// of mark, and its rectangle to the nearest point.
fn marks(path: &Path) -> Vec<Mark> {
    let json: serde_json::Value =
        serde_json::from_slice(&qpdf_run(path, &["--json=2", "--json-stream-data=none"])).unwrap();
    let objects = &json["qpdf"][1];
    let get =
        |r: &serde_json::Value| objects[format!("obj:{}", r.as_str().unwrap())]["value"].clone();
    let root = get(&objects["trailer"]["value"]["/Root"]);
    let page = get(&get(&root["/Pages"])["/Kids"][0]);
    let mut refs = page["/Annots"].clone();
    if refs.is_string() {
        refs = get(&refs);
    }
    refs.as_array()
        .into_iter()
        .flatten()
        .map(|mark| {
            if mark.is_string() {
                get(mark)
            } else {
                mark.clone()
            }
        })
        .filter(|mark| mark["/Subtype"] != "/Popup")
        .map(|mark| {
            let words = match mark["/Subtype"].as_str().unwrap() {
                "/FreeText" => mark["/Contents"].as_str().unwrap().trim_start_matches("u:"),
                kind => kind,
            };
            let edge = |i: usize| mark["/Rect"][i].as_f64().unwrap().round() as i32;
            (words.to_owned(), [0, 1, 2, 3].map(edge))
        })
        .collect()
}

#[test]
fn ui_invariant_each_tool_pressed_on_a_gliding_page_saves_its_mark_where_it_is_drawn() {
    let highlight = Tool::Highlight(prev_pdf::annotation::TextMarkup::Highlight);
    // From the green marker, 1⅓ screen points to a point of the page: its
    // grade starts 73 to the right, the question's number ends 47 to the
    // left, and nothing is past 367.
    for (tool, from, across, gone, new) in [
        (Tool::Eraser, 165., 0., Some("Grade 6"), None),
        (Tool::Eraser, 165., 108., Some("Grade 6"), None),
        // A click's own small wobble moves nothing.
        (Tool::Select, 165., 1., None, None),
        (Tool::Select, 165., 108., Some("Grade 6"), Some("Grade 6")),
        (Tool::Draw, 470., 0., None, Some("/Ink")),
        (Tool::Draw, 470., 60., None, Some("/Ink")),
        (highlight, -75., 60., None, Some("/Highlight")),
        (Tool::TextBox, 470., 60., None, Some("A")),
    ] {
        let case = format!("{tool:?} {across} pt");
        let mut stage = actual_size(false, Some(tool));
        let before = marks(stage.app.pdf().path());
        assert_eq!(before.len(), 12, "{case}");
        press_while_gliding(&mut stage, from, across);
        let mut app = stage.app;
        finish(&mut app);
        if tool == Tool::TextBox {
            use iced::widget::text_editor::{Action as TextAction, Edit};
            assert!(app.viewer().edit.text.is_some(), "no text box opened");
            app.send_pdf_batch(vec![
                P::Edit(EditMessage::TextAction(TextAction::Edit(Edit::Insert('A')))),
                P::Edit(EditMessage::CommitText),
            ]);
        }
        let after = marks(&save(&mut app));
        let near =
            |a: &Mark, b: &Mark| a.0 == b.0 && a.1.iter().zip(b.1).all(|(x, y)| x.abs_diff(y) <= 1);
        let only = |these: &[Mark], those: &[Mark]| -> Vec<Mark> {
            these
                .iter()
                .filter(|a| !those.iter().any(|b| near(a, b)))
                .cloned()
                .collect()
        };
        let (lost, added) = (only(&before, &after), only(&after, &before));
        let names = |marks: &[Mark]| marks.iter().map(|m| m.0.clone()).collect::<Vec<_>>();
        assert_eq!(names(&lost), Vec::from_iter(gone), "{case}: gone");
        assert_eq!(names(&added), Vec::from_iter(new), "{case}: new");
        for (_, [_, bottom, _, top]) in added {
            let middle = (bottom + top) as f32 / 2.;
            assert!((middle - ROW).abs() <= 12., "{case}: {bottom} to {top}");
        }
    }
}

#[test]
fn ui_invariant_a_field_pressed_on_a_gliding_page_takes_the_grade_typed() {
    let mut stage = actual_size(true, None);
    press_while_gliding(&mut stage, 165., 0.);
    let mut app = stage.app;
    let field = app.viewer().edit.field.as_ref().expect("a field opened");
    assert_eq!(field.field.name, "q6");
    app.settle(vec![typed("A"), typed("+")]);
    let filled: Vec<_> = qpdf_fields(&save(&mut app))
        .into_iter()
        .filter(|(_, _, value)| !value.is_empty())
        .collect();
    assert_eq!(filled, [("q6".to_owned(), 1, "A+".to_owned())]);
}

#[test]
fn ui_invariant_rotate_after_scrolling_to_the_end_turns_the_last_page_alone() {
    let mut app = fixture(1100.);
    turn(&mut app, -400.);
    let mut sizes = app.page_sizes();
    app.send_pdf(P::PageAction(pdf_window::PageAction::RotateRight));
    finish(&mut app);
    let last = sizes.last_mut().unwrap();
    *last = (last.1, last.0);
    assert_eq!(app.page_sizes(), sizes);
}

#[test]
fn ui_invariant_the_wheel_stops_dead_at_an_end() {
    load_test_fonts();
    let general = settings_view::SettingsTab::General;
    for (name, app) in [
        ("PDF", fixture(1100.)),
        ("Markdown", long_markdown()),
        (
            "Settings",
            open_settings_tab(start_app(960., false), general),
        ),
    ] {
        let mut stage = Stage::new(app, true);
        stage.app.pointer = mouse::Cursor::Available(stage.app.scroller().0.center());
        let mut ends = vec![];
        for way in [1., -1.] {
            stage.frame(vec![notch(way * 400.)]);
            stage.rest();
            let end = stage.app.offset();
            let still = stage.picture();
            stage.frame(vec![notch(way)]);
            for _ in 0..12 {
                assert!(stage.picture() == still, "{name} moved past its end");
                stage.frame(vec![]);
            }
            assert_eq!(stage.app.offset(), end, "{name}");
            ends.push(end.y);
        }
        assert!(ends[0] == 0. && ends[1] > 100., "{name}: {ends:?}");
    }
}

#[test]
fn ui_invariant_the_wheel_scrolls_on_once_a_menu_has_closed_or_the_window_lost_a_press() {
    for (name, mut app) in [("PDF", fixture(1100.)), ("Markdown", long_markdown())] {
        let area = app.scroller().0;
        let at = area.position() + Vector::new(area.width * 0.62, area.height * 0.55);
        for ending in ["escape", "a click away", "a row", "a press the window lost"] {
            if ending == "a press the window lost" {
                move_pointer(&mut app, at);
                app.settle(vec![
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Window(window::Event::Unfocused),
                ]);
            } else {
                let before = laid_out_labels(&mut app).len();
                right_click(&mut app, at);
                let open = laid_out_labels(&mut app).len();
                assert!(open > before, "{name}: no menu before {ending}");
            }
            match ending {
                "a click away" => {
                    let away = area.position() + Vector::new(area.width - 40., 40.);
                    toolbar_click(&mut app, away);
                }
                "a row" if name == "PDF" => {
                    toolbar_click_label(&mut app, "Page Tools");
                    toolbar_click_label(&mut app, "Add Bookmark");
                    dispatch_real_escape(&mut app);
                }
                _ => dispatch_real_escape(&mut app),
            }
            app.settle(vec![]);
            for way in [-1., 1.] {
                let start = app.offset().y;
                turn(&mut app, way);
                let moved = app.offset().y - start;
                assert_eq!(moved, -way * NOTCH.1, "{name} after {ending}");
            }
        }
    }
}

#[test]
fn ui_invariant_a_markdown_link_answers_where_it_is_drawn_after_a_scroll() {
    let mut app = App::open_with(
        "Linked notes.md",
        |path| {
            let links: String = (1..=12)
                .map(|k| format!("[Question {k}](#q{k})\n\n"))
                .collect();
            std::fs::write(path, links + &SAMPLE_MD.repeat(6)).unwrap();
        },
        held,
    );
    app.frame(TITLE_BAR, Size::new(1100., 700.), false);
    finish(&mut app);
    let area = app.scroller().0;
    let hover = |app: &mut App, at: iced::Point| {
        app.pointer = mouse::Cursor::Available(at);
        let said = app.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: at })]);
        let link = said.iter().rev().find_map(|m| match m {
            Message::Markdown(_, M::LinkHovered(_, link)) => Some(link.clone()),
            _ => None,
        });
        app.deliver(said);
        link.flatten()
    };
    let find = |app: &mut App| {
        (0..area.height as i32)
            .step_by(3)
            .flat_map(|y| (40..600).step_by(40).map(move |x| (x as f32, y as f32)))
            .map(|(x, y)| area.position() + Vector::new(x, y))
            .find(|&at| hover(app, at).as_deref() == Some("#q9"))
            .expect("question 9's link")
    };
    let rest = find(&mut app);
    turn(&mut app, -1.);
    let at = rest - Vector::new(0., NOTCH.1);
    assert_eq!(hover(&mut app, at).as_deref(), Some("#q9"));
    let clicked = app.mouse_click(at);
    assert!(
        clicked
            .iter()
            .any(|m| matches!(m, Message::Markdown(_, M::LinkClicked(link)) if link == "#q9")),
        "{clicked:?}"
    );
}
