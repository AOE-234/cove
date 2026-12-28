use crate::common::{assemble_pdf, stream_object};
use crate::covered_marks::{Parts, part, pdf};
use crate::harness::{
    cove_fields, display_of, edit_doc, markup_of, note, open_doc, open_handle, page_text,
    render_pixel, save_handle, set_field,
};
use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::annotation::{Annotation, Kind, Rgb, new_id};
use prev_pdf::geometry::Rect;
use prev_pdf::worker::{DocumentHandle, Edit, flatten};

const DA: &str = "/DA (/Helv 12 Tf 0 g)";

fn page_with(page: &str, marks: &str, others: &[String]) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> {page} /Annots [{marks}] >>"
        )
        .into_bytes(),
        stream_object("", b"BT /F1 14 Tf 72 700 Td (found) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(others.iter().map(|other| other.clone().into_bytes()));
    assemble_pdf(&objects)
}

fn mark(subtype: &str, entries: &str) -> String {
    format!("<< /Type /Annot /Subtype /{subtype} /F 4 /P 3 0 R {entries} >>")
}

fn words(handle: &DocumentHandle) -> Vec<String> {
    let marks = markup_of(handle, 0).annotations;
    marks.into_iter().map(|mark| mark.contents).collect()
}

fn update(handle: &DocumentHandle, mark: Annotation) {
    edit_doc(handle, 0, Edit::Update(mark, None));
}

fn saved(handle: &DocumentHandle, path: &std::path::Path) -> PdfDocument {
    save_handle(handle, path);
    PdfDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn entry(document: &PdfDocument, object: i32, key: &str) -> PdfObject {
    let object = document.new_indirect(object, 0).unwrap();
    object.get_dict(key).unwrap().expect(key)
}

#[test]
fn words_with_an_unreadable_letter_show_and_outlast_a_move() {
    let good = "/Contents <FEFF0047006F006F00640000>";
    let half = "/Contents <FEFF004F006BD83D> /Subj <FEFF004F006BD83D> /T <FEFF004F006BD83D>";
    let others = [
        mark("Text", &format!("/Rect [100 100 120 120] {good}")),
        mark("Square", &format!("/Rect [200 100 250 150] {half}")),
        mark("Stamp", &format!("/Rect [300 100 350 150] {half}")),
        mark("FreeText", &format!("/Rect [400 100 500 150] {DA} {half}")),
        mark(
            "Highlight",
            &format!(
                "/Rect [100 300 200 320] /QuadPoints [100 320 200 320 100 300 200 300] {half}"
            ),
        ),
    ];
    let bytes = page_with("", "6 0 R 7 0 R 8 0 R 9 0 R 10 0 R", &others);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "words.pdf", &bytes);
    let shown = words(&handle);
    assert_eq!(shown[0], "Good");
    assert!(
        shown[1..].iter().all(|words| words.starts_with("Ok")),
        "{shown:?}"
    );
    for mark in markup_of(&handle, 0).annotations {
        let mut changed = mark.translated(10., 0.);
        changed.style.color = Some(Rgb::new(0., 0., 1.));
        update(&handle, changed);
    }
    let document = saved(&handle, &path);
    let original = PdfDocument::from_bytes(&bytes).unwrap();
    for object in 6..=10 {
        for key in ["Contents", "Subj", "T"]
            .into_iter()
            .take(if object == 6 { 1 } else { 3 })
        {
            let bytes = |document| entry(document, object, key).as_bytes().unwrap();
            assert_eq!(bytes(&document), bytes(&original), "{object} {key}");
        }
        let side = |document| {
            let rect = entry(document, object, "Rect");
            rect.get_array(0).unwrap().unwrap().as_float().unwrap()
        };
        assert!(side(&document) > side(&original) + 5., "{object}");
    }
    let mut changed = markup_of(&handle, 0).annotations.remove(0);
    changed.contents = "Better".into();
    update(&handle, changed);
    let document = saved(&handle, &path);
    assert_eq!(
        entry(&document, 6, "Contents").as_string().unwrap(),
        "Better"
    );
}

#[test]
fn a_mark_without_a_place_hides_no_other_mark_or_field() {
    let others = [
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /F 4 {DA} /P 3 0 R /Rect [100 500 200 520] >>"
        ),
        mark(
            "Highlight",
            "/QuadPoints [100 320 200 320 100 300 200 300] /Contents (lost)",
        ),
        mark("Text", "/Rect [100 100 120 120] /Contents (good)"),
    ];
    let bytes = page_with("", "6 0 R 7 0 R 8 0 R", &others);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "place.pdf", &bytes);
    assert_eq!(words(&handle), ["good"]);
    set_field(&handle, 0, "grade", "A-");
    edit_doc(&handle, 0, Edit::Add(note("new", 40.), None));
    let all = flatten(block_on(handle.all_annotations())).unwrap();
    assert_eq!(all[0].1.len(), 2);
    let document = saved(&handle, &path);
    assert_eq!(entry(&document, 7, "Contents").as_string().unwrap(), "lost");
    let (again, ..) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(words(&again), ["good", "new"]);
    assert_eq!(cove_fields(&again, 0), [("grade".into(), "A-".into())]);
}

fn highlight(words: &str, x: i32) -> String {
    let end = x + 50;
    mark(
        "Highlight",
        &format!(
            "/C [1 0 0] /Rect [{x} 300 {end} 350] /Contents ({words}) \
/QuadPoints [{x} 350 {end} 350 {x} 300 {end} 300]"
        ),
    )
}

#[test]
fn marks_written_inside_the_pages_list_are_told_apart() {
    let link = "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>";
    let marks = [("one", 100), ("two", 200), ("three", 300)].map(|(words, x)| highlight(words, x));
    let bytes = page_with("", &format!("{link} {}", marks.join(" ")), &["null".into()]);
    let (_dir, document) = open_doc(&bytes);
    assert_eq!(document.annotations(0).unwrap().len(), 3);
    assert!(!document.has_changes());

    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "inside.pdf", &bytes);
    let ids: Vec<String> = markup_of(&handle, 0)
        .annotations
        .into_iter()
        .map(|mark| mark.id)
        .collect();
    let lifted = flatten(block_on(handle.lift(0, ids[1].clone()))).unwrap();
    let red = |display: &dyn prev_pdf::engine::PageDisplay| {
        [125, 225, 325].map(|x| matches!(render_pixel(display, x, 467), [200..=255, 0..200, _, _]))
    };
    assert_eq!(red(&*lifted.without), [true, false, true]);
    assert_eq!(red(&*lifted.alone), [false, true, false]);

    let removed = edit_doc(&handle, 0, Edit::Remove(ids[2].clone())).unwrap();
    assert_eq!(words(&handle), ["one", "two"]);
    let mut second = markup_of(&handle, 0).annotations.remove(1);
    second.id.clone_from(&ids[1]);
    second.contents = "changed".into();
    update(&handle, second);
    save_handle(&handle, &path);
    let read = || {
        let (_dir, document) = open_doc(&std::fs::read(&path).unwrap());
        let marks = document.annotations(0).unwrap();
        let words: Vec<String> = marks.into_iter().map(|mark| mark.contents).collect();
        (words, document.links(0).unwrap().len())
    };
    assert_eq!(read().0, ["one", "changed"]);
    edit_doc(&handle, 0, Edit::Restore(removed));
    save_handle(&handle, &path);
    assert_eq!(read().0, ["one", "changed", "three"]);
}

fn callout_line(document: &PdfDocument) -> Vec<f32> {
    let list = entry(document, 6, "CL");
    (0..list.len().unwrap() as i32)
        .map(|at| {
            list.get_array(at)
                .unwrap()
                .unwrap()
                .as_float()
                .unwrap()
                .round()
        })
        .collect()
}

#[test]
fn a_callout_keeps_its_arrow_and_bend_on_a_turned_and_cropped_page() {
    let page = "/Rotate 90 /CropBox [50 50 550 750]";
    for line in [
        vec![100., 100., 150., 250., 200., 250.],
        vec![100., 250., 200., 250.],
    ] {
        let text: String = line
            .iter()
            .map(|number: &f32| format!("{number} "))
            .collect();
        let callout = mark(
            "FreeText",
            &format!(
                "/IT /FreeTextCallout /Rect [200 200 300 300] /CL [{text}] {DA} /Contents (See)"
            ),
        );
        let bytes = page_with(page, "6 0 R", &[callout]);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "callout.pdf", &bytes);
        let mut mark = markup_of(&handle, 0).annotations.remove(0);
        mark.style.text_color = Rgb::new(1., 0., 0.);
        update(&handle, mark.clone());
        assert_eq!(callout_line(&saved(&handle, &path)), line);
        update(&handle, mark.translated(0., 40.));
        let moved = callout_line(&saved(&handle, &path));
        assert_eq!(moved.len(), line.len());
        assert_eq!(moved[..line.len() - 2], line[..line.len() - 2]);
        assert_eq!(moved[line.len() - 2..], [240., 250.]);
    }
}

#[test]
fn a_tick_box_whose_state_is_no_name_leaves_its_page_readable() {
    let look = "/AP << /N << /Yes 4 0 R /Off 4 0 R >> >>";
    for state in ["(Yes)", "5"] {
        let field = format!(
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (tick) /F 4 /P 3 0 R /AS {state} {look} \
/Rect [100 500 120 520] >>"
        );
        let bytes = page_with("", "6 0 R", &[field]);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "tick.pdf", &bytes);
        assert_eq!(page_text(&*display_of(&handle, 0)), "found", "{state}");
        set_field(&handle, 0, "tick", "Yes");
        let document = saved(&handle, &path);
        assert_eq!(
            entry(&document, 6, "AS").as_name().unwrap(),
            b"Yes",
            "{state}"
        );
    }
}

const TWO_LOOKS: &str = "/Type /XObject /Subtype /Form /BBox [0 0 20 20]";

fn button(entries: &str, state: &str, left: u32) -> String {
    format!(
        "<< /Type /Annot /Subtype /Widget /FT /Btn /F 4 /P 3 0 R /Rect [{left} 500 {} 520] \
/AP << /N << /{state} 10 0 R /Off 11 0 R >> >> {entries} >>",
        left + 20
    )
}

fn states(document: &PdfDocument, objects: &[i32]) -> Vec<Vec<u8>> {
    let name = |(object, key)| entry(document, object, key).as_name().unwrap();
    let holder = (objects[0], "V");
    let shown = objects[1..].iter().map(|object| (*object, "AS"));
    std::iter::once(holder).chain(shown).map(name).collect()
}

#[test]
fn a_button_whose_state_has_an_old_accented_letter_is_ticked_and_cleared() {
    let look = |ink: &[u8]| String::from_utf8(stream_object(TWO_LOOKS, ink)).unwrap();
    let round = "/Parent 6 0 R /AS /Off";
    let others = [
        "<< /FT /Btn /Ff 49152 /T (kind) /V /Off /Kids [7 0 R 8 0 R] >>".into(),
        button(round, "M#E4nnlich", 100),
        button(round, "M#EFnnlich", 140),
        button("/T (seen) /V /Off /AS /Off", "Gepr#FCft", 200),
        look(b"0 0 20 20 re f"),
        look(b"0 0 20 20 re s"),
    ];
    let bytes = page_with("", "7 0 R 8 0 R 9 0 R", &others);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "states.pdf", &bytes);
    let field = |object: i32| {
        let fields = markup_of(&handle, 0).fields;
        fields.into_iter().find(|field| field.id == object).unwrap()
    };
    let set = |id: i32, value: String| {
        edit_doc(&handle, 0, Edit::SetField { id, value });
    };
    let on = |id: i32| field(id).on_value.unwrap();
    for (clicked, name, shown) in [
        (7, &b"M\xE4nnlich"[..], [&b"M\xE4nnlich"[..], b"Off"]),
        (8, b"M\xEFnnlich", [b"Off", b"M\xEFnnlich"]),
    ] {
        set(clicked, on(clicked));
        assert!(field(clicked).is_on() && !field(15 - clicked).is_on());
        let written = states(&saved(&handle, &path), &[6, 7, 8]);
        assert_eq!(written, [name, shown[0], shown[1]]);
    }
    set(8, on(7));
    assert!(field(7).is_on() && !field(8).is_on());
    set(9, on(9));
    assert!(field(9).is_on());
    let written = states(&saved(&handle, &path), &[9, 9]);
    assert_eq!(written, [b"Gepr\xFCft", b"Gepr\xFCft"]);
    let again = markup_of(
        &open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap()).0,
        0,
    );
    let ticked: Vec<i32> = again
        .fields
        .iter()
        .filter(|field| field.is_on())
        .map(|field| field.id)
        .collect();
    assert_eq!(ticked, [7, 9]);
    set(9, "Off".into());
    assert_eq!(states(&saved(&handle, &path), &[9, 9]), [b"Off", b"Off"]);
}

fn dark(display: &dyn prev_pdf::engine::PageDisplay, x: i32, y: i32) -> bool {
    let [red, _, blue, alpha] = render_pixel(display, x, y);
    alpha > 0 && red.min(blue) < 200
}

#[test]
fn a_mark_without_a_name_is_the_one_changed_while_it_is_dragged() {
    let quads = |y: u32| {
        format!(
            "/C [1 1 0] /Rect [100 {y} 300 {top}] /QuadPoints [100 {top} 300 {top} 100 {y} 300 {y}]",
            top = y + 20
        )
    };
    let others = [
        mark(
            "Square",
            "/C [0 0 0] /BS << /W 4 >> /Rect [100 600 200 700]",
        ),
        mark("Highlight", &quads(400)),
        mark("Highlight", &quads(300)),
    ];
    let (_dir, mut doc) = open_doc(&page_with("", "6 0 R 7 0 R 8 0 R", &others));
    let marks = doc.annotations(0).unwrap();
    assert!(marks.iter().all(|mark| !mark.named));
    let wider = marks[0].resized(Rect::new(100., 92., 400., 192.));
    let draft = doc.draft_annotation(0, &wider, true).unwrap();
    assert!(dark(&*draft, 398, 140) && !dark(&*draft, 200, 140));
    for (at, y) in [(1, 382), (2, 482)] {
        let shorter =
            marks[at].resized(Rect::new(100., marks[at].rect.y0, 200., marks[at].rect.y1));
        let draft = doc.draft_annotation(0, &shorter, true).unwrap();
        for (row, end) in [(382, 150), (382, 250), (482, 150), (482, 250)] {
            let marked = dark(&*draft, end, row);
            assert_eq!(marked, row != y || end == 150, "{at} {row} {end}");
        }
    }
    assert_eq!(doc.annotations(0).unwrap(), marks);
}

#[test]
fn a_mark_that_fails_half_way_is_not_left_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "half.pdf", &page_with("", "", &[]));
    let mut kept = note("kept", 40.);
    kept.style.color = Some(Rgb::new(0., 0., 1.));
    edit_doc(&handle, 0, Edit::Add(kept.clone(), None));
    let place = Rect::new(100., 100., 300., 140.);
    for kind in [Kind::FreeText, Kind::Square, Kind::Note] {
        let mut mark = Annotation::new(new_id(), kind, place);
        mark.contents = "a\0b".into();
        assert!(flatten(block_on(handle.edit(0, Edit::Add(mark, None)))).is_err());
        assert_eq!(words(&handle), ["kept"]);
    }
    let before = markup_of(&handle, 0).annotations;
    let mut moved = before[0].translated(50., 50.);
    moved.contents = "a\0b".into();
    assert!(flatten(block_on(handle.edit(0, Edit::Update(moved, None)))).is_err());
    assert_eq!(markup_of(&handle, 0).annotations, before);
    let document = saved(&handle, &path);
    let marks = document
        .find_page(0)
        .unwrap()
        .get_dict("Annots")
        .unwrap()
        .unwrap();
    let kinds = marks.array_iter().unwrap().map(|mark| {
        let kind = mark.unwrap().get_dict("Subtype").unwrap().unwrap();
        String::from_utf8(kind.as_name().unwrap().to_vec()).unwrap()
    });
    // A note has a window for its words.
    assert_eq!(kinds.collect::<Vec<_>>(), ["Text", "Popup"]);
}

#[test]
fn a_moved_text_box_keeps_the_style_of_each_word() {
    let rich = "/DS (font: Times 12pt; color: #000000) /RC (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>\
Well <span style=\"font-size:20pt;font-family:Courier\">done</span></p></body>)";
    let look = String::from_utf8(stream_object(
        "/Type /XObject /Subtype /Form /BBox [100 500 300 540] /Resources << /Font << /F1 5 0 R >> >>",
        b"1 0 0 rg 110 505 180 30 re f",
    ))
    .unwrap();
    for (page, turn) in [("", ""), ("/Rotate 90", "/Rotate 90")] {
        let others = [
            mark(
                "FreeText",
                &format!(
                    "/Rect [100 500 300 540] /Contents (Well done) {DA} {rich} /AP << /N 7 0 R >> {turn}"
                ),
            ),
            look.clone(),
        ];
        let bytes = page_with(page, "6 0 R", &others);
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "box.pdf", &bytes);
        let mark = markup_of(&handle, 0).annotations.remove(0);
        let middle = |mark: &Annotation| {
            let center = mark.rect.center();
            (center.x as i32, center.y as i32)
        };
        let red = |x, y| render_pixel(&*display_of(&handle, 0), x, y)[..3] == [255, 0, 0];
        let moved = mark.translated(150., 120.);
        let (old, new) = (middle(&mark), middle(&moved));
        assert!(red(old.0, old.1) && !red(new.0, new.1));
        update(&handle, moved.clone());
        assert!(!red(old.0, old.1) && red(new.0, new.1));
        let document = saved(&handle, &path);
        let original = PdfDocument::from_bytes(&bytes).unwrap();
        for key in ["RC", "DS", "DA", "Contents"] {
            let bytes = |document| entry(document, 6, key).as_bytes().unwrap();
            assert_eq!(bytes(&document), bytes(&original), "{key} {page}");
        }
        let again = markup_of(
            &open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap()).0,
            0,
        );
        let place = again.annotations[0].rect;
        assert!((place.x0 - moved.rect.x0).abs() < 0.1 && (place.y1 - moved.rect.y1).abs() < 0.1);
    }
}

#[test]
fn a_hidden_layer_stays_hidden_while_a_mark_is_dragged() {
    let quads = "/QuadPoints [300 320 400 320 300 300 400 300]";
    let mut parts = Parts::new();
    for (name, body) in [
        (
            "catalog",
            "<< /Type /Catalog /Pages @pages@ /OCProperties << /OCGs [@key@ @shown@] /D << /OFF [@key@] >> >> >>".into(),
        ),
        ("pages", "<< /Type /Pages /Kids [@page@] /Count 1 >>".into()),
        (
            "page",
            "<< /Type /Page /Parent @pages@ /MediaBox [0 0 612 792] /Contents @content@ /Annots [@square@ @light@ @answer@] \
/Resources << /Properties << /Key @key@ /Shown @shown@ >> >> >>"
                .into(),
        ),
        (
            "content",
            String::from_utf8(stream_object(
                "",
                b"/OC /Key BDC 1 0 0 rg 0 0 100 792 re f EMC /OC /Shown BDC 0 1 0 rg 500 0 112 792 re f EMC",
            ))
            .unwrap(),
        ),
        ("key", "<< /Type /OCG /Name (Answers) >>".into()),
        ("shown", "<< /Type /OCG /Name (Questions) >>".into()),
        (
            "square",
            "<< /Type /Annot /Subtype /Square /F 4 /NM (square) /C [0 0 1] /Rect [300 500 400 600] >>".into(),
        ),
        (
            "light",
            format!("<< /Type /Annot /Subtype /Highlight /F 4 /NM (light) /C [1 1 0] /Rect [300 300 400 320] {quads} >>"),
        ),
        (
            "answer",
            "<< /Type /Annot /Subtype /Square /F 4 /OC @key@ /IC [1 0 0] /C [1 0 0] /Rect [200 100 280 200] >>".into(),
        ),
    ] {
        part(&mut parts, name, body);
    }
    let (_dir, mut doc) = open_doc(&pdf(parts));
    let colors = |display: &dyn prev_pdf::engine::PageDisplay| {
        [(50, 400), (550, 400), (240, 642)].map(|(x, y)| {
            let [red, green, blue, _] = render_pixel(display, x, y);
            [red, green, blue]
        })
    };
    let whole = [[255; 3], [0, 255, 0], [255; 3]];
    assert_eq!(colors(&*doc.display(0).unwrap()), whole);
    let marks = doc.annotations(0).unwrap();
    for id in ["square", "light"] {
        let lifted = doc.lift_annotation(0, id).unwrap();
        assert_eq!(colors(&*lifted.without), whole, "{id}");
    }
    let light = marks.iter().find(|mark| mark.id == "light").unwrap();
    let draft = doc.draft_annotation(0, &light.translated(5., 0.), true);
    assert_eq!(colors(&*draft.unwrap()), whole);
}
