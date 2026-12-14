//! Wish 192: on iPad-made homeworks the first change saved
//! but the second failed ("Could not save: An FFI function call returned a
//! null ptr…"). Apple's PDF writer leaves the accessibility tags pointing
//! at objects it never wrote (`/ParentTree 51 0 R`, object 51 at offset
//! 0). Cove's first save writes the file whole, and MuPDF writes those
//! dangling pointers as plain `null`; reading such a `null` back stopped
//! the next save. Here a small made-up PDF built the same way, and one with
//! the `null` already in it, take page turns, typed grades, notes and a
//! form grade one after another, each saved; every saved file is sound
//! (qpdf) and reads back with all of them.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, PageEdit, flatten};

/// Assembles a PDF 1.3 from numbered object bodies the way Apple's PDF
/// writer on an iPad does: a `None` body is an object the file never
/// wrote, listed in use at offset 0.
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

/// A two-page homework with a grade box (form field `grade`), tagged for
/// accessibility as an iPad tags it: its structure tree's `ParentTree` and
/// `IDTree` are objects 12 and 13, which the file never wrote, or, with
/// `null_already`, are `null` in it, as Cove's own first save leaves them.
/// Like the homeworks, it also holds a link destination nothing leads to,
/// and its tags lead to its second page.
fn homework(null_already: bool) -> Vec<u8> {
    let trees = if null_already {
        "/ParentTree null /IDTree null"
    } else {
        "/ParentTree 12 0 R /IDTree 13 0 R"
    };
    let objects = vec![
        // 1
        Some(
            b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> \
/AcroForm << /Fields [7 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 6 0 R >> >> >> >>"
                .to_vec(),
        ),
        // 2
        Some(b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
        // 3
        Some(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [7 0 R] /StructParents 0 >>"
                .to_vec(),
        ),
        // 4
        Some(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 11 0 R \
/Resources << /Font << /F1 6 0 R >> >> /StructParents 1 >>"
                .to_vec(),
        ),
        // 5
        Some(common::stream_object(
            "",
            b"BT /F1 20 Tf 72 720 Td (Homework 2 - page 1) Tj ET\n",
        )),
        // 6
        Some(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec()),
        // 7: the grade box
        Some(
            b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V () \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
                .to_vec(),
        ),
        // 8: the tags' root
        Some(format!("<< /Type /StructTreeRoot /K 9 0 R {trees} >>").into_bytes()),
        // 9
        Some(b"<< /Type /StructElem /S /Document /P 8 0 R /Pg 4 0 R /K [] >>".to_vec()),
        // 10: a destination nothing leads to
        Some(b"[3 0 R /XYZ 0 792 0]".to_vec()),
        // 11
        Some(common::stream_object(
            "",
            b"BT /F1 20 Tf 72 720 Td (Homework 2 - page 2) Tj ET\n",
        )),
        // 12, 13: never written
        None,
        None,
    ];
    assemble_like_ipad(&objects)
}

fn open(dir: &tempfile::TempDir, bytes: &[u8]) -> (DocumentHandle, PathBuf) {
    let path = dir.path().join("Homework 2 (W24).pdf");
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(_) => (handle, path),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

/// Saves as Cove does, over the file, and checks the file written is sound.
fn save(handle: &DocumentHandle, path: &Path, what: &str) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap_or_else(|error| panic!("saving after {what}: {error:?}"));
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        check.status.success(),
        "qpdf --check after {what}: {}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

fn turn(handle: &DocumentHandle, page: usize, quarter_turns: i32) {
    flatten(block_on(handle.pages(PageEdit::Rotate {
        pages: vec![page],
        quarter_turns,
    })))
    .unwrap();
}

fn edit(handle: &DocumentHandle, page: usize, change: Edit) {
    flatten(block_on(handle.edit(page, change))).unwrap();
}

fn grade_field(handle: &DocumentHandle) -> i32 {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == "grade")
        .unwrap()
        .id
}

/// Page turns, typed grades, a note and a form grade, one after another,
/// each saved, on a homework as the iPad writes it and on one Cove has
/// saved once: every save works and the file is sound. Read back from the
/// last file, the pages are turned as left, the typed grade shows its
/// latest words, the note and the form grade are there.
#[test]
fn an_ipad_homework_saves_after_every_change_in_a_row() {
    for null_already in [false, true] {
        let case = if null_already {
            "a homework Cove saved once"
        } else {
            "a homework as the iPad wrote it"
        };
        let dir = tempfile::tempdir().unwrap();
        let (handle, path) = open(&dir, &homework(null_already));

        turn(&handle, 0, 1);
        save(&handle, &path, &format!("{case}: a page turn"));

        // A typed grade as the second change: everyday grading.
        let mut typed =
            Annotation::new(new_id(), Kind::FreeText, Rect::new(400., 640., 540., 670.));
        typed.contents = "87/100".into();
        edit(&handle, 0, Edit::Add(typed.clone(), None));
        save(&handle, &path, &format!("{case}: a typed grade"));

        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(560., 72., 580., 92.));
        note.contents = "See me about question 3".into();
        edit(&handle, 1, Edit::Add(note.clone(), None));
        save(&handle, &path, &format!("{case}: a note"));

        turn(&handle, 1, 1);
        save(&handle, &path, &format!("{case}: a second page turn"));

        let id = grade_field(&handle);
        edit(
            &handle,
            0,
            Edit::SetField {
                id,
                value: "A-".into(),
            },
        );
        save(&handle, &path, &format!("{case}: a form grade"));

        typed.contents = "91/100".into();
        edit(&handle, 0, Edit::Update(typed.clone(), None));
        save(&handle, &path, &format!("{case}: the typed grade changed"));

        turn(&handle, 0, -1);
        save(&handle, &path, &format!("{case}: a page turned back"));

        let document = MupdfEngine.open(&path).unwrap();
        assert_eq!(
            document.page_sizes().unwrap(),
            [Size::new(612., 792.), Size::new(792., 612.)],
            "{case}"
        );
        let first = document.annotations(0).unwrap();
        assert!(
            first
                .iter()
                .any(|annot| annot.id == typed.id && annot.contents == "91/100"),
            "{case}: the typed grade: {first:?}"
        );
        let second = document.annotations(1).unwrap();
        assert!(
            second
                .iter()
                .any(|annot| annot.id == note.id && annot.contents == note.contents),
            "{case}: the note: {second:?}"
        );
        let fields = document.fields(0).unwrap();
        assert!(
            fields
                .iter()
                .any(|field| field.name == "grade" && field.value == "A-"),
            "{case}: the form grade: {fields:?}"
        );
    }
}

/// Removing a page the tags lead to, and adding a homework's pages to
/// another, cut and copy the same kind of entries: on a homework Cove has
/// saved once, both save and read back.
#[test]
fn an_ipad_homework_saved_once_loses_and_gains_pages_and_saves() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, &homework(true));
    flatten(block_on(handle.pages(PageEdit::Remove(vec![1])))).unwrap();
    save(&handle, &path, "a page removed");
    flatten(block_on(handle.pages(PageEdit::Insert {
        at: 1,
        bytes: Arc::new(homework(true)),
    })))
    .unwrap();
    save(&handle, &path, "a homework's pages added");
    turn(&handle, 2, 1);
    save(&handle, &path, "a page turn after that");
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
