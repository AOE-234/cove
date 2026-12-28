//! While a document is stretched past its end or springing back, a
//! click, a hover and the pointer's shape go to what is drawn under the
//! pointer, not to where it would be at rest. A grade typed into the form
//! field drawn under the pointer is saved in that field, read back with
//! qpdf outside Cove.

use super::motion::Stage;
use super::stretch_324::{content, lift, picture, push, shift};
use super::*;
use crate::app::save_tests::qpdf_fields;
use winit::platform::scroll_touch::{Touch, set_touch};

const FIELDS: usize = 12;

/// Q`k`'s marker colour, distinct for each question.
pub(super) fn swatch(k: usize) -> [u8; 3] {
    [30 + 18 * k as u8, 200, 60]
}

/// One page with twelve questions, 34 pt apart: a coloured marker for
/// each, and a text field 90 pt to its right.
pub(super) fn graded_form(path: &Path) {
    use std::fmt::Write as _;
    let (mut content, mut annots, mut fields) = (String::new(), String::new(), Vec::new());
    for k in 1..=FIELDS {
        let y0 = 740 - 34 * k as i32;
        let [r, g, b] = swatch(k).map(|c| f32::from(c) / 255.);
        writeln!(
            content,
            "{r} {g} {b} rg 110 {y0} 70 22 re f 0 g BT /F1 11 Tf 80 {} Td (Q{k}) Tj ET",
            y0 + 6
        )
        .unwrap();
        annots.push_str(&format!("{} 0 R ", 7 + k));
        fields.push(
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (q{k}) /Rect [200 {y0} 420 {}] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>",
                y0 + 22
            )
            .into_bytes(),
        );
    }
    let mut objects: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{annots}] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 6 0 R 7 0 R] /Count 3 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [{annots}] >>"
        )
        .into_bytes(),
        pdf_fixtures::stream_object("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
    ];
    objects.extend(fields);
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

/// Where Q`k`'s marker is drawn, as its centre in points.
pub(super) fn drawn(img: &::image::RgbaImage, k: usize) -> Option<iced::Point> {
    let want = swatch(k);
    let (mut x0, mut x1, mut y0, mut y1, mut n) = (u32::MAX, 0, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if (0..3).all(|c| p.0[c].abs_diff(want[c]) <= 5) {
            (x0, x1, y0, y1, n) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y), n + 1);
        }
    }
    (n > 200).then(|| iced::Point::new((x0 + x1) as f32 / 4., (y0 + y1) as f32 / 4.))
}

fn click(stage: &mut Stage, at: iced::Point) -> Vec<Message> {
    stage.app.pointer = mouse::Cursor::Available(at);
    let mut said = stage
        .frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: at }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ])
        .0;
    said.extend(
        stage
            .frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            ))])
            .0,
    );
    said
}

struct Case {
    name: &'static str,
    /// 9 pt finger steps past the top.
    pull: usize,
    lift: bool,
    /// 120 Hz frames between the lift (or the last step) and the click.
    wait: usize,
}

const CASES: [Case; 4] = [
    Case {
        name: "at rest",
        pull: 25,
        lift: true,
        wait: 110,
    },
    Case {
        name: "90 pt pull, click 50 ms after the lift",
        pull: 10,
        lift: true,
        wait: 6,
    },
    Case {
        name: "225 pt pull, fingers resting",
        pull: 25,
        lift: false,
        wait: 90,
    },
    Case {
        name: "225 pt pull, click 100 ms after the lift",
        pull: 25,
        lift: true,
        wait: 12,
    },
];

#[test]
fn ui_invariant_324_a_grade_typed_during_a_stretch_reaches_the_question_drawn_under_the_pointer() {
    load_ui_fonts();
    for case in &CASES {
        let mut app = pdf_fixture_with(1100., "Graded form.pdf", graded_form);
        app.shortcut(Action::ActualSize);
        finish_sharp(&mut app);
        let path = app._dir.path().join("Graded form.pdf");
        let mut stage = Stage::new(app, true);
        let (bounds, _, offset) = content(&mut stage.app);
        assert_eq!(offset.y, 0., "{}", case.name);
        let at = iced::Point::new(bounds.x + bounds.width - 120., bounds.center_y());
        let rest = drawn(&picture(&mut stage), 3).expect("Q3 is drawn at rest");

        push(&mut stage, at, Touch::Fingers, &vec![9.; case.pull]);
        if case.lift {
            lift(&mut stage);
        }
        for _ in 0..case.wait {
            stage.frame(vec![]);
        }
        let seen = drawn(&picture(&mut stage), 3).expect("Q3 is drawn at the click");
        let moved = seen.y - rest.y;
        if case.wait < 100 {
            assert!(
                moved >= 20.,
                "{}: the picture is stretched {moved} pt",
                case.name
            );
        }
        // The field starts 55 pt right of the marker's centre.
        let said = click(&mut stage, iced::Point::new(seen.x + 165., seen.y));
        let opened = stage
            .app
            .viewer()
            .edit
            .field
            .as_ref()
            .map(|f| f.field.name.clone());
        assert_eq!(opened.as_deref(), Some("q3"), "{}: {said:?}", case.name);
        // The box being typed in is placed from the offset: the page is back
        // under it, with Q3 where it is at rest.
        let after = drawn(&picture(&mut stage), 3).unwrap();
        assert!(
            (after.y - rest.y).abs() <= 1.,
            "{}: Q3 at {after:?}, {rest:?} at rest",
            case.name
        );
        for ch in ["A", "+"] {
            stage.frame(vec![typed(ch)]);
        }
        set_touch(Touch::Lifted);
        stage.frame(vec![]);
        let mut app = stage.app;
        app.shortcut(Action::Save);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while app.pdf().save_state() != prev::saving::SaveState::Saved {
            assert_ne!(
                app.pdf().save_state(),
                prev::saving::SaveState::Failed,
                "{}",
                case.name
            );
            assert!(
                std::time::Instant::now() < deadline,
                "save timed out for {}",
                case.name
            );
            if !prev_test_kit::reading::pump(&mut app) {
                std::thread::yield_now();
            }
        }
        set_touch(Touch::Wheel);
        let filled: Vec<(String, u64, String)> = qpdf_fields(&path)
            .into_iter()
            .filter(|(_, _, value)| !value.is_empty())
            .collect();
        assert_eq!(
            filled,
            [("q3".to_owned(), 1, "A+".to_owned())],
            "{}",
            case.name
        );
    }
}

/// Twelve links, one per paragraph, above enough text to scroll.
fn linked_notes(width: f32) -> App {
    let links: String = (1..=12)
        .map(|k| format!("[Question {k}](#q{k})\n\n"))
        .collect();
    let mut app = App::open_with(
        "Linked notes.md",
        |path| std::fs::write(path, links + &SAMPLE_MD.repeat(6)).unwrap(),
        held,
    );
    app.frame(TITLE_BAR, Size::new(width, 700.), false);
    finish(&mut app);
    app
}

fn hovered_link(said: &[Message]) -> Option<String> {
    said.iter().rev().find_map(|m| match m {
        Message::Markdown(_, markdown::Message::LinkHovered(_, link)) => Some(link.clone()),
        _ => None,
    })?
}

fn clicked_link(said: &[Message]) -> Option<&str> {
    said.iter().find_map(|m| match m {
        Message::Markdown(_, markdown::Message::LinkClicked(link)) => Some(link.as_str()),
        _ => None,
    })
}

#[test]
fn ui_invariant_324_markdown_links_hover_and_click_where_they_are_drawn_during_a_stretch() {
    load_ui_fonts();
    for (lifted, wait) in [(false, 30), (true, 6)] {
        let mut stage = Stage::new(linked_notes(1100.), true);
        let (bounds, _, _) = content(&mut stage.app);
        let rest = picture(&mut stage);
        // Find where Question 3 is at rest, by hovering down the text.
        let x = (bounds.x as i32 + 40..bounds.x as i32 + 600)
            .step_by(8)
            .find(|&x| {
                (bounds.y as i32..bounds.y as i32 + 300).any(|y| {
                    let [r, g, b, _] = rest.get_pixel(x as u32 * 2, y as u32 * 2).0;
                    r.min(g).min(b) < 148
                })
            })
            .expect("ink in the text column") as f32
            + 12.;
        let link_at = |stage: &mut Stage, y: f32| {
            let at = iced::Point::new(x, y);
            stage.app.pointer = mouse::Cursor::Available(at);
            hovered_link(
                &stage
                    .frame(vec![Event::Mouse(mouse::Event::CursorMoved {
                        position: at,
                    })])
                    .0,
            )
        };
        let q3 = (bounds.y as i32..bounds.y as i32 + 400)
            .map(|y| y as f32)
            .find(|&y| link_at(&mut stage, y).as_deref() == Some("#q3"))
            .expect("Question 3 hovers at rest")
            + 4.;
        let _ = link_at(&mut stage, q3);
        let rest_shape = stage
            .app
            .probe(|p| p.cursor(mouse::Cursor::Available(iced::Point::new(x, q3))));
        // Off the page, so the next hover is reported afresh.
        let _ = link_at(&mut stage, bounds.y - 8.);
        let grab = iced::Point::new(bounds.x + bounds.width - 60., bounds.center_y());
        // About 50 pt of stretch: inside the range `shift` measures.
        push(&mut stage, grab, Touch::Fingers, &[9.; 12]);
        if lifted {
            lift(&mut stage);
        }
        for _ in 0..wait {
            stage.frame(vec![]);
        }
        let moved = shift(&rest, &picture(&mut stage), bounds) as f32;
        assert!(
            moved >= 20.,
            "lifted {lifted}: the picture is stretched {moved} pt"
        );
        let at = iced::Point::new(x, q3 + moved);
        // The link's shape follows the hover, which the move sets.
        let hovered = link_at(&mut stage, at.y);
        assert_eq!(hovered.as_deref(), Some("#q3"), "lifted {lifted}");
        let shape = stage.app.probe(|p| p.cursor(mouse::Cursor::Available(at)));
        assert_eq!(shape, rest_shape, "lifted {lifted}");
        let said = click(&mut stage, at);
        assert_eq!(
            clicked_link(&said),
            Some("#q3"),
            "lifted {lifted}: {said:?}"
        );
        set_touch(Touch::Wheel);
    }
}

#[test]
fn ui_invariant_324_settings_controls_click_where_they_are_drawn_during_a_stretch() {
    load_ui_fonts();
    let open = || {
        Stage::new(
            open_settings_tab(start_app(960., false), settings_view::SettingsTab::General),
            true,
        )
    };
    let mut stage = open();
    let (bounds, _, _) = content(&mut stage.app);
    let rest = picture(&mut stage);
    let initial = stage.app.prev.settings.clone();
    // Each row's switch or menu sits at its right edge, level with its name.
    let candidates: Vec<iced::Point> = laid_out_labels(&mut stage.app)
        .into_iter()
        .filter(|(_, b)| b.y > bounds.y + 20. && b.y < bounds.y + bounds.height - 200.)
        .map(|(_, b)| iced::Point::new(bounds.x + bounds.width - 60., b.center_y()))
        .collect();
    let (target, changed) = candidates
        .iter()
        .find_map(|&at| {
            let mut fresh = open();
            click(&mut fresh, at);
            let after = fresh.app.prev.settings.clone();
            (after != initial).then_some((at, after))
        })
        .expect("a control at rest that changes a setting");
    let grab = iced::Point::new(bounds.x + bounds.width - 40., bounds.center_y());
    // About 50 pt of stretch: inside the range `shift` measures.
    push(&mut stage, grab, Touch::Fingers, &[9.; 12]);
    let moved = shift(&rest, &picture(&mut stage), bounds) as f32;
    assert!(moved >= 20., "the sheet is stretched {moved} pt");
    click(&mut stage, target + Vector::new(0., moved));
    set_touch(Touch::Lifted);
    stage.rest();
    set_touch(Touch::Wheel);
    assert_eq!(
        stage.app.prev.settings, changed,
        "clicked {target:?} moved {moved}"
    );
}
