//! The first click on the page beside, on every kind of thing a page can
//! have: what is typed next goes where that click went, or nowhere.
//! 28 Dec 2026: a grade typed after such a click went into the wrong field.
use super::*;
use prev::pdf::markup::frame;
use prev_pdf::annotation::{FieldKind, Kind};
use prev_pdf::geometry::Rect;
use std::collections::BTreeSet;

/// How many names `field` and `mark` give. A new kind fails to compile there;
/// it needs a name, one more here, and one of it in `one_of_each`.
const KINDS: usize = 6 + 12;

fn field(kind: &FieldKind) -> &'static str {
    match kind {
        FieldKind::Text { .. } => "text field",
        FieldKind::Checkbox => "tick box",
        FieldKind::Radio => "round button",
        FieldKind::Choice { .. } => "drop-down",
        FieldKind::Signature => "signature field",
        FieldKind::Button => "push button",
    }
}

fn mark(kind: &Kind) -> &'static str {
    match kind {
        Kind::Markup { .. } => "highlight",
        Kind::Ink(_) => "pen",
        Kind::Square => "rectangle",
        Kind::Circle => "ellipse",
        Kind::Line { .. } => "line",
        Kind::Polygon(_) => "shape",
        Kind::PolyLine(_) => "open shape",
        Kind::FreeText => "text box",
        Kind::Note => "note",
        Kind::Stamp => "stamp",
        Kind::Redact => "redaction",
        Kind::Other(_) => "another program's mark",
    }
}

fn one_of_each(path: &Path) {
    const LOOK: usize = 5;
    let field = |(row, (name, extra)): (usize, (&str, &str))| {
        let top = 752 - row * 30;
        format!(
            "/Subtype /Widget /T ({name}) /Rect [100 {} 300 {top}] /DA (/Helv 12 Tf 0 g) {extra}",
            top - 22
        )
    };
    let two = "/AP << /N << /Yes 5 0 R /Off 5 0 R >> >> /V /Off /AS /Off";
    let fields = [
        ("level", "/FT /Ch /Ff 131072 /Opt [(Low) (High)] /V (Low)"),
        ("grade", "/FT /Tx /V (71)"),
        ("comment", "/FT /Tx /V (72)"),
        ("tick", &format!("/FT /Btn {two}")),
        ("round", &format!("/FT /Btn /Ff 32768 {two}")),
        ("go", "/FT /Btn /Ff 65536"),
        ("name", "/FT /Sig"),
    ];
    let count = fields.len();
    let marks = [
        "/Subtype /Highlight /QuadPoints [X0 Y1 X1 Y1 X0 Y0 X1 Y0] /C [1 1 0]",
        "/Subtype /Ink /InkList [[X0 Y0 XM YM X1 Y1]] /C [1 0 0]",
        "/Subtype /Square /C [1 0 0]",
        "/Subtype /Circle /C [1 0 0]",
        "/Subtype /Line /L [X0 Y0 X1 Y1] /C [1 0 0]",
        "/Subtype /Polygon /Vertices [X0 Y0 X1 Y0 XM Y1] /C [1 0 0]",
        "/Subtype /PolyLine /Vertices [X0 Y0 XM YM X1 Y1] /C [1 0 0]",
        "/Subtype /FreeText /DA (/Helv 12 Tf 0 g) /Contents (Good work here)",
        "/Subtype /Text /Contents (See me)",
        "/Subtype /Stamp /AP << /N 5 0 R >>",
        "/Subtype /Redact /QuadPoints [X0 Y1 X1 Y1 X0 Y0 X1 Y0]",
        "/Subtype /Caret /C [1 0 0]",
    ];
    let marks = marks.into_iter().enumerate().map(|(at, mark)| {
        let (x, y) = (330 + at % 3 * 80, 720 - at / 3 * 50);
        let mut mark = format!("{mark} /Rect [X0 Y0 X1 Y1] /NM (mark {at})");
        for (name, value) in [
            ("X0", x),
            ("XM", x + 20),
            ("X1", x + 40),
            ("Y0", y),
            ("YM", y + 12),
            ("Y1", y + 24),
        ] {
            mark = mark.replace(name, &value.to_string());
        }
        mark
    });
    let things: Vec<_> = (fields.into_iter().enumerate().map(field))
        .chain(marks)
        .map(|thing| format!("<< /Type /Annot {thing} /P 3 0 R /F 4 >>"))
        .collect();
    let refs = |count: usize| {
        let refs: Vec<_> = (LOOK + 1..=LOOK + count)
            .map(|n| format!("{n} 0 R"))
            .collect();
        refs.join(" ")
    };
    let objects = [
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{}] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> >> >>",
            refs(count)
        ),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [{}] >>",
            refs(things.len())
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream"
            .into(),
    ];
    let objects: Vec<_> = objects
        .into_iter()
        .chain(things)
        .map(String::into_bytes)
        .collect();
    std::fs::write(path, prev_test_kit::PdfBuilder::V1_7.assemble(&objects)).unwrap();
}

/// All fields with their answers, and all marks, of the file on disk.
fn read(split: &mut Split, doc: DocId) -> (Vec<(String, String)>, Vec<String>) {
    let file = MupdfEngine.open(&split.save(doc).unwrap()).unwrap();
    let fields = file.fields(0).unwrap().into_iter();
    let marks = file.annotations(0).unwrap().into_iter();
    (
        fields.map(|field| (field.name, field.value)).collect(),
        marks
            .map(|m| format!("{} {:?} {:?}", m.id, m.rect, m.contents))
            .collect(),
    )
}

#[test]
fn quick_first_click_beside_on_every_kind_of_thing_then_typing_stays_there() {
    let app = pdf_fixture_with(1240., "Other.pdf", one_of_each);
    let mut split = Split::with(app, true, one_of_each);
    let (front, beside) = (split.front, split.beside);
    let untouched = read(&mut split, front);
    let mut expected = read(&mut split, beside);
    let middle = |rect: Rect| ((rect.x0 + rect.x1) / 2., (rect.y0 + rect.y1) / 2.);
    let page = &viewer(&split.app, beside).markup[&0];
    let fields: Vec<_> = page
        .fields
        .iter()
        .map(|f| (f.name.clone(), f.kind.clone()))
        .collect();
    let things: Vec<_> = (page.fields.iter())
        .map(|f| (field(&f.kind), Some(f.name.clone()), middle(f.rect)))
        .chain(
            page.annotations
                .iter()
                .map(|m| (mark(&m.kind), None, middle(frame(m)))),
        )
        .collect();
    let seen: BTreeSet<_> = things.iter().map(|thing| thing.0).collect();
    assert_eq!(seen.len(), KINDS, "only {seen:?}");
    let is_text = |at: usize| matches!(fields.get(at), Some((_, FieldKind::Text { .. })));
    let mut wrong = vec![];
    for (name, own, at) in things {
        split.back_to_front();
        split.click(beside, at);
        write(&mut split.app, "5");
        press_named(&mut split.app, keyboard::key::Named::Tab);
        write(&mut split.app, "6");
        // A tick box or a mark is only brought into use, so Tab goes nowhere.
        if let Some(own) = own {
            let place = fields.iter().position(|field| field.0 == own).unwrap();
            let mut answer = |at: usize, words: &str| {
                let answer = expected.0.iter_mut().find(|had| had.0 == fields[at].0);
                answer.unwrap().1 = words.into();
            };
            if is_text(place) {
                answer(place, "5");
            }
            if is_text(place + 1) && (is_text(place) || name == "drop-down") {
                answer(place + 1, "6");
            }
        }
        let found = read(&mut split, beside);
        if found != expected {
            wrong.push(format!("{name}: {found:?}\n  not {expected:?}"));
            expected = found;
        }
        if read(&mut split, front) != untouched {
            wrong.push(format!("{name}: the other file changed"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn quick_first_click_beside_on_a_mark_on_a_photo_then_typing_changes_nothing() {
    let mut split = Split::with(photo_app(1240.), false, answers);
    let (form, photo) = (split.front, split.beside);
    let select = tabs::StripMessage::Select(photo);
    split.app.send(Message::Strip(split.app.id, select));
    finish(&mut split.app);
    split.app.send_image(I::ToggleMarkup);
    split
        .app
        .shortcut(Action::Tool(ToolKey::Draw(Shape::Rectangle)));
    finish(&mut split.app);
    let none = first_click::left_on_page(&mut split.app);
    let at = split.pane(photo).center();
    first_click::stroke(&mut split.app, at, 60.);
    let select = P::Edit(EditMessage::SetTool(Tool::Select));
    split.app.send_image(I::Markup(0, select));
    finish(&mut split.app);
    let drawn = first_click::left_on_page(&mut split.app);
    assert_ne!(drawn, none, "nothing was drawn");
    split.back_to_front();
    split.press(at + Vector::new(30., 15.));
    split.release();
    assert_eq!(split.app.doc(), photo);
    write(&mut split.app, "5");
    press_named(&mut split.app, keyboard::key::Named::Tab);
    write(&mut split.app, "6");
    assert_eq!(first_click::left_on_page(&mut split.app), drawn);
    let path = split.save(form).unwrap();
    let fields = MupdfEngine.open(&path).unwrap().fields(0).unwrap();
    let answers: Vec<_> = fields.iter().map(|field| field.value.as_str()).collect();
    assert_eq!(answers, ["71", "72", "73", "Off", "Low"]);
}
