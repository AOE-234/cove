//! IPad-made PDFs with dangling structure-tree references (or `null`
//! entries left after Cove's first save) save cleanly across repeated edits.

use crate::common::{navigation_fixture, stream_object};
use crate::harness::{
    edit_doc, export_handle, note, open_handle, page_edit, qpdf_check, save_handle, set_field,
};

use std::path::Path;
use std::sync::Arc;

use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::{Engine, ExportOptions, Marks};
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit};

fn assemble_like_ipad(objects: &[Option<Vec<u8>>]) -> Vec<u8> {
    let mut out = b"%PDF-1.3\n%\xC4\xE5\xF2\xE5\xEB\xA7\xF3\xA0\xD0\xC4\xC6\n".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, body) in objects.iter().enumerate() {
        match body {
            Some(body) => {
                offsets.push(out.len());
                out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
                out.extend_from_slice(body);
                out.extend_from_slice(b"\nendobj\n");
            }
            None => offsets.push(0),
        }
    }
    let xref_offset = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /ID [<b71328a989d2e49aea66f2c4cc0afb5e> \
<b71328a989d2e49aea66f2c4cc0afb5e>] >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn homework(null_already: bool) -> Vec<u8> {
    let trees = if null_already {
        "/ParentTree null /IDTree null"
    } else {
        "/ParentTree 12 0 R /IDTree 13 0 R"
    };
    assemble_like_ipad(&[
        Some(
            b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> \
/AcroForm << /Fields [7 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 6 0 R >> >> >> >>"
                .to_vec(),
        ),
        Some(b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
        Some(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [7 0 R] /StructParents 0 >>"
                .to_vec(),
        ),
        Some(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 11 0 R \
/Resources << /Font << /F1 6 0 R >> >> /StructParents 1 >>"
                .to_vec(),
        ),
        Some(stream_object(
            "",
            b"BT /F1 20 Tf 72 720 Td (Homework 2 - page 1) Tj ET\n",
        )),
        Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec()),
        Some(
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V () \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
                .to_vec(),
        ),
        Some(format!("<< /Type /StructTreeRoot /K 9 0 R {trees} >>").into_bytes()),
        Some(b"<< /Type /StructElem /S /Document /P 8 0 R /Pg 4 0 R /K [] >>".to_vec()),
        Some(b"[3 0 R /XYZ 0 792 0]".to_vec()),
        Some(stream_object(
            "",
            b"BT /F1 20 Tf 72 720 Td (Homework 2 - page 2) Tj ET\n",
        )),
        None,
        None,
    ])
}

fn save_checked(handle: &DocumentHandle, path: &Path) {
    save_handle(handle, path);
    qpdf_check(path);
}

fn turn(handle: &DocumentHandle, page: usize, quarter_turns: i32) {
    page_edit(
        handle,
        PageEdit::Rotate {
            pages: vec![page],
            quarter_turns,
        },
    );
}

#[test]
fn an_ipad_homework_saves_after_every_change_in_a_row() {
    for null_already in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "Homework 2 (W24).pdf", &homework(null_already));

        turn(&handle, 0, 1);
        save_checked(&handle, &path);

        let mut typed =
            Annotation::new(new_id(), Kind::FreeText, Rect::new(400., 640., 540., 670.));
        typed.contents = "87/100".into();
        edit_doc(&handle, 0, Edit::Add(typed.clone(), None));
        save_checked(&handle, &path);

        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(560., 72., 580., 92.));
        note.contents = "See me about question 3".into();
        edit_doc(&handle, 1, Edit::Add(note.clone(), None));
        save_checked(&handle, &path);

        turn(&handle, 1, 1);
        save_checked(&handle, &path);

        set_field(&handle, 0, "grade", "A-");
        save_checked(&handle, &path);

        typed.contents = "91/100".into();
        edit_doc(&handle, 0, Edit::Update(typed.clone(), None));
        save_checked(&handle, &path);

        turn(&handle, 0, -1);
        save_checked(&handle, &path);

        let document = MupdfEngine.open(&path).unwrap();
        assert_eq!(
            document.page_sizes().unwrap(),
            [Size::new(612., 792.), Size::new(792., 612.)]
        );
        assert!(
            document
                .annotations(0)
                .unwrap()
                .iter()
                .any(|a| a.id == typed.id && a.contents == "91/100")
        );
        assert!(
            document
                .annotations(1)
                .unwrap()
                .iter()
                .any(|a| a.id == note.id && a.contents == note.contents)
        );
        assert!(
            document
                .fields(0)
                .unwrap()
                .iter()
                .any(|f| f.name == "grade" && f.value == "A-")
        );
    }
}

#[test]
fn an_ipad_homework_saved_once_loses_and_gains_pages_and_saves() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Homework 2 (W24).pdf", &homework(true));
    page_edit(&handle, PageEdit::Remove(vec![1]));
    save_checked(&handle, &path);
    page_edit(
        &handle,
        PageEdit::Insert {
            at: 1,
            bytes: Arc::new(homework(true)),
        },
    );
    save_checked(&handle, &path);
    turn(&handle, 2, 1);
    save_checked(&handle, &path);
    let document = MupdfEngine.open(&path).unwrap();
    assert_eq!(
        document.page_sizes().unwrap(),
        [
            Size::new(612., 792.),
            Size::new(612., 792.),
            Size::new(792., 612.)
        ]
    );
}

#[test]
fn a_flattened_locked_export_leaves_the_original_editable() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "original.pdf", &navigation_fixture());
    edit_doc(&handle, 0, Edit::Add(note("First", 30.0), None));
    let copy = dir.path().join("locked.pdf");
    let options = ExportOptions {
        password: Some("pw".into()),
        marks: Marks::Flatten,
        ..Default::default()
    };
    export_handle(&handle, options, &copy);
    let mut locked = MupdfEngine.open(&copy).unwrap();
    assert!(locked.needs_password() && locked.authenticate("pw"));
    assert!(locked.annotations(0).unwrap().is_empty());
    edit_doc(&handle, 1, Edit::Add(note("Second", 30.0), None));
    save_handle(&handle, &path);
    let original = MupdfEngine.open(&path).unwrap();
    assert!(!original.was_repaired() && !original.needs_password());
    assert_eq!(original.annotations(0).unwrap()[0].contents, "First");
    assert_eq!(original.annotations(1).unwrap()[0].contents, "Second");
}
