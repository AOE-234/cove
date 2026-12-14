//! Wish 196, found by the Council (Opus in Sol's seat) while checking wish
//! 192: undoing a page removal failed with "a form list changed" when the
//! form's field list held a PDF `null` after the page's field, and the page
//! came back without its field in the form. The PDF standard allows a
//! `null` there; MuPDF hands it back as no object. Here forms whose field
//! list, or a field's list of widgets, holds a `null` after the field lose
//! the page and get it back: the undo works, the field is back in its old
//! place with the `null` still after it, and its grade reads back after a
//! save, in a file qpdf finds sound.

use crate::common;

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use mupdf::pdf::PdfDocument;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Opened, PageEdit, PageOutcome, flatten};

/// A two-page form: page 1 holds the grade box (object 7), page 2 the
/// comment box (object 8). `fields` is the form's field list; with
/// `kids`, the grade box is a widget under field 9, whose widget list is
/// `kids`.
fn form(fields: &str, kids: Option<&str>) -> Vec<u8> {
    form_with_links(fields, kids, false)
}

fn form_with_links(fields: &str, kids: Option<&str>, linked: bool) -> Vec<u8> {
    let links = if linked {
        "/Outlines 10 0 R /StructTreeRoot 12 0 R"
    } else {
        ""
    };
    let grade = match kids {
        None => "/FT /Tx /T (grade) /V (Ada 91)".to_owned(),
        Some(_) => "/Parent 9 0 R".to_owned(),
    };
    let mut objects: Vec<Vec<u8>> = vec![
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R {links} /AcroForm << /Fields {fields} \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 6 0 R >> >> >> >>"
        )
        .into_bytes(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
        // 4
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [8 0 R] >>"
            .to_vec(),
        // 5
        common::stream_object("", b"BT /F1 20 Tf 72 720 Td (Essay) Tj ET\n"),
        // 6
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 7: the grade box
        format!(
            "<< /Type /Annot /Subtype /Widget {grade} /Rect [400 700 520 730] \
/DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
        )
        .into_bytes(),
        // 8: the comment box
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (comment) /V (Good) \
/Rect [72 600 520 640] /DA (/Helv 12 Tf 0 g) /P 4 0 R /F 4 >>"
            .to_vec(),
        // 9: the grade field above its widget, when there is one
        match kids {
            None => b"<< >>".to_vec(),
            Some(kids) => format!("<< /FT /Tx /T (grade) /V (Ada 91) /Kids {kids} >>").into_bytes(),
        },
    ];
    if linked {
        objects.extend([
            b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>".to_vec(),
            b"<< /Parent 10 0 R /Title (Essay) /Dest [3 0 R /Fit] >>".to_vec(),
            b"<< /Type /StructTreeRoot /K [13 0 R] >>".to_vec(),
            b"<< /Type /StructElem /S /P /P 12 0 R /Pg 3 0 R /K 0 >>".to_vec(),
        ]);
    }
    common::assemble_pdf(&objects)
}

/// The list at `path` (keys from the catalog) in the file at `file`,
/// written as references and `null`s.
fn list_in(file: &Path, path: &[&str]) -> String {
    let document = PdfDocument::open(file.to_str().unwrap()).unwrap();
    let mut object = document.catalog().unwrap();
    for key in path {
        object = object.get_dict(*key).unwrap().unwrap();
    }
    (0..object.len().unwrap())
        .map(|index| match object.get_array(index as i32).unwrap() {
            Some(item) => format!("{}", item.as_indirect().unwrap()),
            None => "null".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn save(handle: &DocumentHandle, path: &Path) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        check.status.success(),
        "qpdf --check: {}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

#[test]
fn a_removed_page_comes_back_with_its_field_where_a_list_holds_a_null() {
    for (case, fields, kids, list, expected) in [
        (
            "the field list holds a null after the field",
            "[7 0 R null 8 0 R]",
            None,
            &["AcroForm", "Fields"][..],
            "7 null 8",
        ),
        (
            "the field list ends in a null, after the field",
            "[8 0 R 7 0 R null]",
            None,
            &["AcroForm", "Fields"][..],
            "8 7 null",
        ),
        (
            "the field's widget list holds a null after the widget",
            "[9 0 R 8 0 R]",
            Some("[7 0 R null]"),
            &["AcroForm", "Fields"][..],
            "9 8",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Ada.pdf");
        std::fs::write(&path, form(fields, kids)).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
        assert!(matches!(
            flatten(block_on(opened)).unwrap(),
            Opened::Ready(_)
        ));

        let removed = flatten(block_on(handle.pages(PageEdit::Remove(vec![0])))).unwrap();
        let PageOutcome::Removed(tokens) = removed.outcome else {
            panic!("{case}: no removal tokens");
        };
        let restored = flatten(block_on(handle.pages(PageEdit::Restore(tokens))))
            .unwrap_or_else(|error| panic!("{case}: undo failed: {error:?}"));
        assert_eq!(restored.info.page_sizes.len(), 2, "{case}");
        save(&handle, &path);

        assert_eq!(list_in(&path, list), expected, "{case}: the form's list");
        if let Some(kids) = kids {
            let widgets = list_in(&path, &["AcroForm", "Fields"]);
            assert!(widgets.starts_with('9'), "{case}: {widgets}");
            let document = PdfDocument::open(path.to_str().unwrap()).unwrap();
            let field = document.new_indirect(9, 0).unwrap();
            let kids_now = field.get_dict("Kids").unwrap().unwrap();
            let shown: Vec<String> = (0..kids_now.len().unwrap())
                .map(|index| match kids_now.get_array(index as i32).unwrap() {
                    Some(item) => format!("{}", item.as_indirect().unwrap()),
                    None => "null".to_owned(),
                })
                .collect();
            assert_eq!(
                shown.join(" "),
                kids.trim_matches(['[', ']']).replace(" 0 R", ""),
                "{case}: the widget list"
            );
        }
        let reopened = MupdfEngine.open(&path).unwrap();
        let grades = reopened.fields(0).unwrap();
        assert!(
            grades
                .iter()
                .any(|field| field.name == "grade" && field.value == "Ada 91"),
            "{case}: the grade on page 1: {grades:?}"
        );
    }
}

#[cfg(test)]
#[path = "../../../test_rng.rs"]
mod random;

#[test]
fn property_p2_null_widgets_survive_save_note_and_page_undo() {
    use prev_pdf::{
        annotation::{Annotation, Kind, new_id},
        geometry::Rect,
        worker::Edit,
    };
    let mut rng = random::Rng::new(0xc06e_0002);
    for round in 0..6 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("essay.pdf");
        let kids = ["[7 0 R null]", "[null 7 0 R]", "[null 7 0 R null]"][rng.usize(3)];
        eprintln!("round {round}, widgets {kids}");
        std::fs::write(
            &path,
            form_with_links("[9 0 R 8 0 R]", Some(kids), round % 2 == 0),
        )
        .unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
        assert!(matches!(
            flatten(block_on(opened)).unwrap(),
            Opened::Ready(_)
        ));
        let value = format!("Grade {}", rng.usize(101));
        super::form_fields_cleanup::set(&handle, 0, "grade", &value);
        let removed = flatten(block_on(handle.pages(PageEdit::Remove(vec![0])))).unwrap();
        let PageOutcome::Removed(tokens) = removed.outcome else {
            panic!("missing undo token")
        };
        save(&handle, &path);
        assert_eq!(list_in(&path, &["AcroForm", "Fields"]), "8");
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(40., 400., 60., 420.));
        note.contents = format!("after save {round}");
        flatten(block_on(handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
        flatten(block_on(handle.pages(PageEdit::Restore(tokens)))).unwrap();
        save(&handle, &path);
        let reader = PdfDocument::open(path.to_str().unwrap()).unwrap();
        for index in 0..2 {
            let page = reader.load_page(index).unwrap();
            assert!(page.text(Default::default()).unwrap().contains("Essay"));
        }
        let field = reader.new_indirect(9, 0).unwrap();
        assert_eq!(
            field.get_dict("V").unwrap().unwrap().as_string().unwrap(),
            value
        );
        let slots = field.get_dict("Kids").unwrap().unwrap();
        let widget_slot = usize::from(kids.starts_with("[null"));
        for i in 0..slots.len().unwrap() {
            let id = slots
                .get_array(i as i32)
                .unwrap()
                .map(|w| w.as_indirect().unwrap());
            assert_eq!(id, (i == widget_slot).then_some(7));
        }
        assert_eq!(
            slots.len().unwrap(),
            1 + kids.matches("null").count()
        );
        let reopened = MupdfEngine.open(&path).unwrap();
        assert_eq!(reopened.fields(0).unwrap()[0].value, value);
        assert!(
            reopened
                .annotations(1)
                .unwrap()
                .iter()
                .any(|a| a.contents == note.contents)
        );
    }
}
