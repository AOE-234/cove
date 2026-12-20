//! An ordinary click lasts about 100 ms, and
//! a drag moves 9 pt a frame, so a page that keeps springing or bouncing
//! while the button is down moves the press and the release apart. Each
//! case acts on Q3's grade, saves, and reads the file back with qpdf
//! outside Cove: what a stretched gesture saves must equal what the same
//! gesture saves at rest. Set RECHECK_OUT to a folder to keep the copies
//! for readback.py.

use super::motion::Stage;
use super::stretch_324::{content, picture, shift};
use super::stretch_324_clicks::graded_form;
use super::*;
use crate::app::save_tests::{qpdf_fields, qpdf_run};
use prev::pdf::markup::Tool;
use prev::pdf::viewer::editing::{EditMessage, ToolSetting};
use winit::platform::scroll_touch::{Touch, set_touch};

fn swatch(k: usize) -> [u8; 3] {
    [30 + 18 * k as u8, 200, 60]
}

/// Twelve questions 34 pt apart, each with a coloured marker and a grade
/// text box (FreeText annotation q1…q12) beside it.
fn graded(path: &Path) {
    use std::fmt::Write as _;
    let (mut content, mut annots, mut notes) = (String::new(), String::new(), Vec::new());
    for k in 1..=12usize {
        let y0 = 740 - 34 * k as i32;
        let [r, g, b] = swatch(k).map(|c| f32::from(c) / 255.);
        writeln!(
            content,
            "{r} {g} {b} rg 110 {y0} 70 22 re f 0 g BT /F1 11 Tf 80 {} Td (Q{k}) Tj ET",
            y0 + 6
        )
        .unwrap();
        annots.push_str(&format!("{} 0 R ", 7 + k));
        notes.push(format!(
            "<< /Type /Annot /Subtype /FreeText /NM (q{k}) /Contents (Grade {k}) /Rect [200 {y0} 420 {}] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>", y0 + 22).into_bytes());
    }
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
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
    objects.extend(notes);
    std::fs::write(path, pdf_fixtures::assemble_pdf(&objects)).unwrap();
}

/// Where Q`k`'s marker is drawn, in window points.
fn drawn(img: &::image::RgbaImage, k: usize) -> Option<iced::Point> {
    let want = swatch(k);
    let (mut x0, mut x1, mut y0, mut y1, mut n) = (u32::MAX, 0, u32::MAX, 0, 0);
    for (x, y, p) in img.enumerate_pixels() {
        if (0..3).all(|c| p.0[c].abs_diff(want[c]) <= 5) {
            (x0, x1, y0, y1, n) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y), n + 1);
        }
    }
    (n > 200).then(|| iced::Point::new((x0 + x1) as f32 / 4., (y0 + y1) as f32 / 4.))
}

fn wheel(stage: &mut Stage, y: f32) {
    stage.frame(vec![Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0., y },
    })]);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pull {
    /// No stretch.
    None,
    /// Pressed 75 ms into the spring back after the fingers lift.
    Lift,
    /// Pressed while the fingers rest on a stretch.
    Held,
    /// Pressed while a glide's bounce is under way.
    Bounce,
}

const PULLS: [Pull; 3] = [Pull::Lift, Pull::Held, Pull::Bounce];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    /// A 100 ms click; `true` adds a 1 pt wobble near its end.
    Click(bool),
    /// 12 frames at 9 pt a frame to the right, then the release.
    Drag,
}

/// Stretches the page as `pull` says and waits until the press.
fn stretch(stage: &mut Stage, pull: Pull) {
    match pull {
        Pull::None => {}
        Pull::Lift | Pull::Held => {
            set_touch(Touch::Fingers);
            for _ in 0..18 {
                wheel(stage, 9.);
            }
            if pull == Pull::Lift {
                set_touch(Touch::Lifted);
                wheel(stage, 0.);
            }
        }
        Pull::Bounce => {
            set_touch(Touch::Coasting);
            for y in [30., 24., 18.] {
                wheel(stage, y);
            }
            set_touch(Touch::Lifted);
            wheel(stage, 0.);
        }
    }
    let wait = match pull {
        Pull::Held => 40,
        Pull::Bounce => 2,
        _ => 9,
    };
    for _ in 0..wait {
        stage.frame(vec![]);
    }
}

/// Presses at `at`, holds for 100 ms or drags, and releases. Returns how
/// far Q3 is drawn from its resting place at the press and just before
/// the release.
fn gesture(stage: &mut Stage, at: iced::Point, act: Act, k: usize) -> (f32, f32, f32) {
    let rest_y = |stage: &mut Stage| drawn(&picture(stage), k).map_or(f32::NAN, |p| p.y);
    let at_press = rest_y(stage);
    stage.app.pointer = mouse::Cursor::Available(at);
    stage.frame(vec![
        Event::Mouse(mouse::Event::CursorMoved { position: at }),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
    ]);
    for i in 0..12 {
        let p = match act {
            Act::Click(true) if i >= 10 => at + Vector::new(1., 0.),
            Act::Click(_) => {
                stage.frame(vec![]);
                continue;
            }
            Act::Drag => at + Vector::new(9. * (i + 1) as f32, 0.),
        };
        stage.app.pointer = mouse::Cursor::Available(p);
        stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
            position: p,
        })]);
    }
    let before_release = rest_y(stage);
    stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
        mouse::Button::Left,
    ))]);
    (at_press, before_release, rest_y(stage))
}

fn save(mut app: App) -> App {
    finish(&mut app);
    app.shortcut(Action::Save);
    let t = std::time::Instant::now();
    while app.pdf().save_state() != prev::saving::SaveState::Saved {
        assert!(t.elapsed().as_secs() < 40, "{:?}", app.pdf().save_state());
        finish(&mut app);
    }
    app
}

/// Page 1's annotations as qpdf reads them: a name (the text of a text
/// box, or the kind of mark) and its rectangle.
fn annots(path: &Path) -> Vec<(String, [f32; 4])> {
    let json: serde_json::Value =
        serde_json::from_slice(&qpdf_run(path, &["--json=2", "--json-stream-data=none"])).unwrap();
    let objects = &json["qpdf"][1];
    let get = |r: &serde_json::Value| &objects[format!("obj:{}", r.as_str().unwrap())]["value"];
    let root = get(&objects["trailer"]["value"]["/Root"]);
    let page = get(&get(&root["/Pages"])["/Kids"][0]);
    let mut refs = &page["/Annots"];
    if refs.is_string() {
        refs = get(refs);
    }
    let mut found: Vec<(String, [f32; 4])> = refs
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|r| if r.is_string() { get(r) } else { r })
        .filter(|a| a["/Subtype"] != "/Popup")
        .map(|a| {
            let kind = a["/Subtype"].as_str().unwrap_or_default();
            let name = match kind {
                "/FreeText" => a["/Contents"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("u:")
                    .to_owned(),
                _ => kind.to_owned(),
            };
            let r: Vec<f32> = a["/Rect"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap() as f32)
                .collect();
            (name, [r[0], r[1], r[2], r[3]])
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1[1].total_cmp(&b.1[1])));
    found
}

/// What changed against the original, with rectangles to 1 pt.
fn changes(before: &[(String, [f32; 4])], after: &[(String, [f32; 4])]) -> Vec<String> {
    let near = |a: &[f32; 4], b: &[f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1.);
    let rounded = |r: &[f32; 4]| r.map(|v| v.round() as i32);
    let mut out = Vec::new();
    for (name, rect) in before {
        match after.iter().find(|(n, _)| n == name) {
            None => out.push(format!("deleted {name}")),
            Some((_, now)) if !near(rect, now) => {
                out.push(format!("moved {name} to {:?}", rounded(now)))
            }
            _ => {}
        }
    }
    for (name, rect) in after {
        if !before.iter().any(|(n, _)| n == name) {
            out.push(format!("added {name} {:?}", rounded(rect)));
        }
    }
    out
}

struct Run {
    changes: Vec<String>,
    at_press: f32,
    held_still: bool,
}

fn run(slug: &str, tool: Tool, pull: Pull, act: Act) -> Run {
    let mut app = pdf_fixture_with(1100., "Graded.pdf", graded);
    app.shortcut(Action::ActualSize);
    finish_sharp(&mut app);
    if matches!(tool, Tool::Highlight(_)) {
        // Highlighting drags over "Q3", which needs page 0's async text layer
        // to arrive before the drag begins (avoids load-sensitive flakes).
        let started = Instant::now();
        while !app.viewer().texts.contains_key(&0) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{slug}: page 0 text never loaded"
            );
            finish(&mut app);
        }
    }
    let path = app._dir.path().join("Graded.pdf");
    let original = annots(&path);
    if let Ok(out) = std::env::var("RECHECK_OUT") {
        std::fs::copy(&path, std::path::Path::new(&out).join("original.pdf")).unwrap();
    }
    app.send_pdf(P::Edit(EditMessage::SetTool(tool)));
    if tool == Tool::Eraser {
        //  protects text boxes by default; this test checks stretched-page eraser hit-testing on Grade 3.
        app.send_pdf(P::Edit(EditMessage::ToolSetting(
            ToolSetting::EraseTextBoxes(true),
            false,
        )));
    }
    finish(&mut app);
    let mut stage = Stage::new(app, true);
    let (bounds, _, _) = content(&mut stage.app);
    let grab = iced::Point::new(bounds.x + bounds.width - 120., bounds.center_y());
    stage.app.pointer = mouse::Cursor::Available(grab);
    let rest = drawn(&picture(&mut stage), 3).unwrap();
    stretch(&mut stage, pull);
    let seen = drawn(&picture(&mut stage), 3).unwrap();
    // The grade box starts 55 pt right of the marker's centre; the pen
    // and text box use the blank page to the right; the highlighter
    // starts left of the "Q3" label and crosses it.
    let dx = match tool {
        Tool::Draw => 470.,
        Tool::TextBox => 470.,
        Tool::Highlight(_) => -75.,
        _ => 165.,
    };
    let (pressed, released, after) =
        gesture(&mut stage, iced::Point::new(seen.x + dx, seen.y), act, 3);
    for _ in 0..120 {
        stage.frame(vec![]);
    }
    set_touch(Touch::Wheel);
    if tool == Tool::TextBox {
        use iced::widget::text_editor::{Action as TextAction, Edit};
        finish(&mut stage.app);
        assert!(
            stage.app.viewer().edit.text.is_some(),
            "{slug}: no text box opened"
        );
        stage.app.send_pdf_batch(vec![
            P::Edit(EditMessage::TextAction(TextAction::Edit(Edit::Insert('A')))),
            P::Edit(EditMessage::CommitText),
        ]);
    }
    let _app = save(stage.app);
    if let Ok(out) = std::env::var("RECHECK_OUT") {
        let out = std::path::PathBuf::from(out);
        std::fs::copy(&path, out.join(format!("{slug}.pdf"))).unwrap();
    }
    let run = Run {
        changes: changes(&original, &annots(&path)),
        at_press: pressed - rest.y,
        held_still: (released - pressed).abs() <= 0.5,
    };
    println!(
        "RECHECK {slug}: page shifted {:.1} pt at press, {:.1} just before release, {:.1} after; {:?}",
        pressed - rest.y,
        released - rest.y,
        after - rest.y,
        run.changes
    );
    run
}

/// Runs the gesture at rest, then pressed during each kind of stretch,
/// and checks every stretched run saved exactly what the resting one did.
fn same_as_at_rest(slug: &str, tool: Tool, act: Act, pulls: &[Pull]) -> Vec<String> {
    let rest = run(&format!("{slug}-rest"), tool, Pull::None, act);
    assert!(
        !rest.changes.is_empty() || matches!(act, Act::Click(_)),
        "{slug}: the gesture did nothing at rest"
    );
    for &pull in pulls {
        let got = run(&format!("{slug}-{pull:?}"), tool, pull, act);
        assert!(
            got.at_press.abs() >= 8.,
            "{slug} {pull:?}: the page was stretched only {} pt",
            got.at_press
        );
        assert!(
            got.held_still,
            "{slug} {pull:?}: the page moved while the button was down"
        );
        assert_eq!(
            got.changes, rest.changes,
            "{slug} {pull:?} saved something else than at rest"
        );
    }
    rest.changes
}

macro_rules! case {
    ($name:ident, $slug:literal, $tool:expr, $pull:expr, $act:expr) => {
        #[test]
        fn $name() {
            load_ui_fonts();
            same_as_at_rest($slug, $tool, $act, &[$pull]);
        }
    };
}

// The reviewer's nine cases.
#[test]
fn recheck_324_eraser_rest() {
    load_ui_fonts();
    assert_eq!(
        run("eraser-rest", Tool::Eraser, Pull::None, Act::Click(false)).changes,
        ["deleted Grade 3"]
    );
}
case!(
    recheck_324_eraser_springing,
    "eraser",
    Tool::Eraser,
    Pull::Lift,
    Act::Click(false)
);
case!(
    recheck_324_eraser_held,
    "eraser",
    Tool::Eraser,
    Pull::Held,
    Act::Click(false)
);
#[test]
fn recheck_324_select_rest() {
    load_ui_fonts();
    assert!(
        run(
            "select-wobble-rest",
            Tool::Select,
            Pull::None,
            Act::Click(true)
        )
        .changes
        .is_empty()
    );
}
case!(
    recheck_324_select_springing,
    "select-wobble",
    Tool::Select,
    Pull::Lift,
    Act::Click(true)
);
case!(
    recheck_324_select_springing_still,
    "select-still",
    Tool::Select,
    Pull::Lift,
    Act::Click(false)
);
case!(
    recheck_324_select_held,
    "select-wobble",
    Tool::Select,
    Pull::Held,
    Act::Click(true)
);
#[test]
fn recheck_324_pen_rest() {
    load_ui_fonts();
    let got = run("pen-rest", Tool::Draw, Pull::None, Act::Click(false)).changes;
    assert!(
        matches!(got.as_slice(), [one] if one.starts_with("added /Ink")),
        "{got:?}"
    );
}
case!(
    recheck_324_pen_springing,
    "pen",
    Tool::Draw,
    Pull::Lift,
    Act::Click(false)
);

// Every tool that acts between press and release, pressed during the
// spring back, a resting stretch and a bounce.
#[test]
fn recheck_324_eraser_click_and_drag_during_every_stretch() {
    load_ui_fonts();
    same_as_at_rest(
        "eraser-click",
        Tool::Eraser,
        Act::Click(false),
        &[Pull::Bounce],
    );
    let erased = same_as_at_rest("eraser-drag", Tool::Eraser, Act::Drag, &PULLS);
    assert_eq!(erased, ["deleted Grade 3"]);
}

#[test]
fn recheck_324_select_and_move_during_every_stretch() {
    load_ui_fonts();
    same_as_at_rest(
        "select-wobble",
        Tool::Select,
        Act::Click(true),
        &[Pull::Bounce],
    );
    let moved = same_as_at_rest("select-move", Tool::Select, Act::Drag, &PULLS);
    assert!(
        matches!(moved.as_slice(), [one] if one.starts_with("moved Grade 3 to [") && one.contains(", 638, ")),
        "{moved:?}"
    );
}

#[test]
fn recheck_324_pen_dot_and_stroke_during_every_stretch() {
    load_ui_fonts();
    same_as_at_rest(
        "pen-dot",
        Tool::Draw,
        Act::Click(false),
        &[Pull::Held, Pull::Bounce],
    );
    same_as_at_rest("pen-stroke", Tool::Draw, Act::Drag, &PULLS);
}

#[test]
fn recheck_324_highlighter_during_every_stretch() {
    load_ui_fonts();
    let tool = Tool::Highlight(prev_pdf::annotation::TextMarkup::Highlight);
    let marked = same_as_at_rest("highlight", tool, Act::Drag, &PULLS);
    assert!(
        matches!(marked.as_slice(), [one] if one.starts_with("added /Highlight")),
        "{marked:?}"
    );
}

#[test]
fn recheck_324_text_box_during_every_stretch() {
    load_ui_fonts();
    let placed = same_as_at_rest("text-box", Tool::TextBox, Act::Drag, &PULLS);
    assert!(
        matches!(placed.as_slice(), [one] if one.starts_with("added A ")),
        "{placed:?}"
    );
}

/// A 100 ms click on Q3's form field during each stretch opens Q3's
/// field, and the grade typed is saved there and nowhere else.
#[test]
fn recheck_324_form_field_held_click_during_every_stretch() {
    load_ui_fonts();
    for pull in [Pull::None, Pull::Lift, Pull::Held, Pull::Bounce] {
        let mut app = pdf_fixture_with(1100., "Graded form.pdf", graded_form);
        app.shortcut(Action::ActualSize);
        finish_sharp(&mut app);
        let path = app._dir.path().join("Graded form.pdf");
        let mut stage = Stage::new(app, true);
        let (bounds, _, _) = content(&mut stage.app);
        stage.app.pointer = mouse::Cursor::Available(iced::Point::new(
            bounds.x + bounds.width - 120.,
            bounds.center_y(),
        ));
        let rest = drawn(&picture(&mut stage), 3).unwrap();
        stretch(&mut stage, pull);
        let seen = drawn(&picture(&mut stage), 3).unwrap();
        if pull != Pull::None {
            assert!(
                (seen.y - rest.y).abs() >= 8.,
                "{pull:?}: stretched {} pt",
                seen.y - rest.y
            );
        }
        let (pressed, released, _) = gesture(
            &mut stage,
            iced::Point::new(seen.x + 165., seen.y),
            Act::Click(false),
            3,
        );
        assert!(
            (released - pressed).abs() <= 0.5,
            "{pull:?}: the page moved while the button was down"
        );
        let opened = stage
            .app
            .viewer()
            .edit
            .field
            .as_ref()
            .map(|f| f.field.name.clone());
        assert_eq!(opened.as_deref(), Some("q3"), "{pull:?}");
        for ch in ["A", "+"] {
            stage.frame(vec![typed(ch)]);
        }
        set_touch(Touch::Wheel);
        let _app = save(stage.app);
        let filled: Vec<(String, u64, String)> = qpdf_fields(&path)
            .into_iter()
            .filter(|(_, _, value)| !value.is_empty())
            .collect();
        assert_eq!(filled, [("q3".to_owned(), 1, "A+".to_owned())], "{pull:?}");
    }
}

/// A Markdown text selection dragged during each stretch selects the same
/// text as the same drag at rest.
#[test]
fn recheck_324_markdown_selection_drag_during_every_stretch() {
    load_ui_fonts();
    let select = |pull: Pull| -> (String, i32, bool) {
        let mut app = App::open_with(
            "Notes.md",
            |path| std::fs::write(path, SAMPLE_MD.repeat(6)).unwrap(),
            held,
        );
        app.frame(TITLE_BAR, Size::new(1100., 700.), false);
        finish(&mut app);
        let mut stage = Stage::new(app, true);
        let (bounds, _, _) = content(&mut stage.app);
        let rest = picture(&mut stage);
        let (x, y) = markdown_para_band(&rest, rest.get_pixel(40, 200).0);
        stage.app.pointer = mouse::Cursor::Available(iced::Point::new(
            bounds.x + bounds.width - 60.,
            bounds.center_y(),
        ));
        stretch(&mut stage, pull);
        let moved = shift(&rest, &picture(&mut stage), bounds);
        let start = iced::Point::new(x, y + moved as f32);
        stage.app.pointer = mouse::Cursor::Available(start);
        stage.frame(vec![
            Event::Mouse(mouse::Event::CursorMoved { position: start }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ]);
        let mut still = true;
        for i in 1..=12 {
            let p = start + Vector::new(9. * i as f32, 0.);
            stage.app.pointer = mouse::Cursor::Available(p);
            stage.frame(vec![Event::Mouse(mouse::Event::CursorMoved {
                position: p,
            })]);
            still &= shift(&rest, &picture(&mut stage), bounds) == moved;
        }
        stage.frame(vec![Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        set_touch(Touch::Wheel);
        let doc = stage.app.doc();
        let text = stage
            .app
            .prev
            .markdown_mut(doc)
            .unwrap()
            .selected_text()
            .unwrap_or_default()
            .to_owned();
        (text, moved, still)
    };
    let (at_rest, _, _) = select(Pull::None);
    assert!(at_rest.len() > 10, "the drag selected {at_rest:?} at rest");
    for pull in PULLS {
        let (text, moved, still) = select(pull);
        assert!(moved.abs() >= 8, "{pull:?}: stretched {moved} pt");
        assert!(still, "{pull:?}: the page moved during the drag");
        assert_eq!(text, at_rest, "{pull:?}");
    }
}
