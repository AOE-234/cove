//! Left-out undo objects restore only what is undone (never redacted
//! text), report an error if left-out objects were dropped, and survive signed
//! in-place saves and outline-referenced page deletions.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    edit_doc, export_handle, note, open_handle, page_edit, qpdf_whole_file, save_handle, set_field,
};

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, Removed, new_id};
use prev_pdf::engine::{Engine, ExportOptions};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, PageOutcome, flatten};

fn form(signed: bool, two: bool) -> Vec<u8> {
    let fields = if signed { "6 0 R 7 0 R" } else { "6 0 R" };
    let flags = if signed { " /SigFlags 3" } else { "" };
    let kids = if two { "[3 0 R 9 0 R]" } else { "[3 0 R]" };
    let count = if two { 2 } else { 1 };
    assemble_pdf(&[
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >>{flags} >> >>"
        )
        .into_bytes(),
        format!("<< /Type /Pages /Kids {kids} /Count {count} >>").into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        stream_object(
            "",
            b"BT /F1 20 Tf 72 700 Td (Secret-text-X) Tj ET \
BT /F1 20 Tf 72 300 Td (Public-text-Y) Tj ET\n",
        ),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (score) /V (S1) \
/Rect [400 100 520 130] /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 8 0 R \
/Rect [0 0 0 0] /P 3 0 R /F 132 >>"
            .to_vec(),
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 10 0 R >>".to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 700 Td (Page-two) Tj ET\n"),
    ])
}

fn remove(handle: &DocumentHandle, id: &str) -> Removed {
    edit_doc(handle, 0, Edit::Remove(id.into())).expect("what undo needs")
}

fn notes(handle: &DocumentHandle) -> Vec<String> {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .annotations
        .into_iter()
        .map(|annotation| annotation.contents)
        .collect()
}

#[test]
fn redacted_words_stay_out_after_a_note_is_deleted_undone_and_saved() {
    for signed in [true, false] {
        let what = if signed { "signed" } else { "unsigned" };
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "Form.pdf", &form(signed, false));
        let mark = Annotation::new(new_id(), Kind::Redact, Rect::new(50.0, 70.0, 400.0, 110.0));
        edit_doc(&handle, 0, Edit::Add(mark, None));
        page_edit(&handle, PageEdit::ApplyRedactions);
        save_handle(&handle, &path);
        let file = qpdf_whole_file(&path);
        assert!(!file.contains("Secret-text-X"), "{what}: redaction leaked");
        assert!(file.contains("Public-text-Y"), "{what}: took too much");

        let later = note("Later-note", 400.0);
        edit_doc(&handle, 0, Edit::Add(later.clone(), None));
        let removed = remove(&handle, &later.id);
        edit_doc(&handle, 0, Edit::Restore(removed));
        assert_eq!(notes(&handle), ["Later-note"], "{what}");
        save_handle(&handle, &path);
        assert!(
            !qpdf_whole_file(&path).contains("Secret-text-X"),
            "{what}: redacted words returned"
        );
        let (reopened, _, _) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
        assert_eq!(notes(&reopened), ["Later-note"], "{what}");
    }
}

#[test]
fn an_undo_whose_note_was_not_kept_after_a_save_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Form.pdf");
    std::fs::write(&path, form(false, false)).unwrap();
    let mut document = MupdfEngine.open(&path).unwrap();
    let gone = note("Gone-note", 400.0);
    document.add_annotation(0, &gone, None).unwrap();
    let _ = document.save().unwrap();
    let removed = document.remove_annotation(0, &gone.id).unwrap();
    let bytes = document.save().unwrap();
    assert!(document.left_out().is_some());
    let mut reopened = MupdfEngine.open_bytes(&bytes).unwrap();
    let undone = reopened.restore_annotation(0, &removed);
    assert_eq!(
        undone.map_err(|error| error.to_string()),
        Err("the deleted item wasn’t kept after saving and can’t be restored".to_owned()),
    );
    assert!(reopened.annotations(0).unwrap().is_empty());
}

#[test]
fn a_signed_form_saved_in_place_keeps_what_an_earlier_save_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Signed.pdf", &form(true, true));
    let kept = note("Kept-note", 400.0);
    edit_doc(&handle, 0, Edit::Add(kept.clone(), None));
    save_handle(&handle, &path);
    let removed = remove(&handle, &kept.id);
    page_edit(&handle, PageEdit::Remove(vec![1]));
    save_handle(&handle, &path);
    assert!(!qpdf_whole_file(&path).contains("Kept-note"));
    set_field(&handle, 0, "score", "S2");
    let before = std::fs::read(&path).unwrap();
    save_handle(&handle, &path);
    assert!(std::fs::read(&path).unwrap().starts_with(&before));
    edit_doc(&handle, 0, Edit::Restore(removed));
    assert_eq!(notes(&handle), ["Kept-note"]);
    save_handle(&handle, &path);
    let (reopened, _, _) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(notes(&reopened), ["Kept-note"]);
}

#[test]
fn a_saved_deletion_keeps_outline_target_objects_available_for_undo() {
    let bytes = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 7 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
        b"<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Second) /Parent 4 0 R /Dest [7 0 R /Fit] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>".to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 700 Td (Original grade) Tj ET\n"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut original = MupdfEngine.open_bytes(&bytes).unwrap();
    original.remove_page(1).unwrap();
    original.save().unwrap();
    assert!(original.left_out().is_some());
    let (handle, _, path) = open_handle(&dir, "paper.pdf", &bytes);
    let PageOutcome::Removed(removed) = page_edit(&handle, PageEdit::Remove(vec![1])).outcome
    else {
        panic!()
    };
    save_handle(&handle, &path);
    assert!(!qpdf_whole_file(&path).contains("Original grade"));
    let grade = note("Later note", 400.0);
    edit_doc(&handle, 0, Edit::Add(grade.clone(), None));
    remove(&handle, &grade.id);
    page_edit(&handle, PageEdit::Restore(removed));
    save_handle(&handle, &path);
    let reopened = MupdfEngine.open(&path).unwrap();
    assert_eq!(reopened.page_count().unwrap(), 2);
    let words: String = reopened
        .display(1)
        .unwrap()
        .text()
        .unwrap()
        .lines
        .iter()
        .flat_map(|line| line.chars.iter().map(|ch| ch.character))
        .collect();
    assert_eq!(words, "Original grade");
}

/// The tag of a note repeats its words, and leads to the note.
#[test]
fn a_deleted_note_takes_the_words_of_its_tag_with_it_and_undo_brings_both_back() {
    let link = "<< /Type /OBJR /Obj 5 0 R >>";
    for kids in [link.to_owned(), format!("[0 {link}]"), "[7 0 R]".to_owned()] {
        let pdf = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
/Resources << >> /Annots [6 0 R 5 0 R] /StructParents 0 >>"
                .to_vec(),
            stream_object("", b"/Note << /MCID 0 >> BDC 10 10 50 50 re f EMC"),
            b"<< /Type /Annot /Subtype /Text /Rect [20 20 40 40] /Contents (SECRET-note) \
/StructParent 41 >>"
                .to_vec(),
            b"<< /Type /Annot /Subtype /Text /Rect [80 20 99 40] /Contents (KEEP-note) \
/StructParent 40 >>"
                .to_vec(),
            link.as_bytes().to_vec(),
            b"<< /Type /StructTreeRoot /K [9 0 R 10 0 R] /ParentTree << /Kids \
[<< /Limits [0 0] /Nums [0 [9 0 R]] >> << /Limits [40 41] /Nums [40 10 0 R 41 9 0 R] >>] >> >>"
                .to_vec(),
            format!(
                "<< /Type /StructElem /S /Note /P 8 0 R /Pg 3 0 R /Alt (SECRET-alt) \
/ActualText (SECRET-actual) /E 11 0 R /T <5345435245542D7469746C65> /K {kids} >>"
            )
            .into_bytes(),
            b"<< /Type /StructElem /S /Note /P 8 0 R /Pg 3 0 R /Alt (KEEP-alt) \
/K << /Type /OBJR /Obj 6 0 R >> >>"
                .to_vec(),
            b"(SECRET-long)".to_vec(),
        ]);
        let words = |path: &std::path::Path| {
            let file = qpdf_whole_file(path);
            let has = |word: &&str| file.contains(*word);
            let secret = [
                "SECRET-note",
                "SECRET-alt",
                "SECRET-actual",
                "SECRET-long",
                "SECRET-title",
            ];
            assert!(["KEEP-note", "KEEP-alt"].iter().all(&has));
            secret.iter().filter(|word| has(word)).count()
        };
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("copy.pdf");
        let (handle, _, path) = open_handle(&dir, "tagged.pdf", &pdf);
        assert_eq!(words(&path), 5);
        for saved in [false, true] {
            let marks = flatten(block_on(handle.markup(0))).unwrap().annotations;
            let secret = marks.iter().find(|mark| mark.contents == "SECRET-note");
            let removed = remove(&handle, &secret.unwrap().id);
            export_handle(&handle, ExportOptions::default(), &copy);
            assert_eq!(words(&copy), 0, "{kids}, saved {saved}");
            if saved {
                save_handle(&handle, &path);
                assert_eq!(words(&path), 0, "{kids}");
            }
            edit_doc(&handle, 0, Edit::Restore(removed));
            assert_eq!(notes(&handle), ["KEEP-note", "SECRET-note"]);
            save_handle(&handle, &path);
            assert_eq!(words(&path), 5, "{kids}, saved {saved}");
            let file = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
            let tag = file.new_indirect(9, 0).unwrap();
            let held = tag.get_dict("K").unwrap().unwrap();
            let last = if held.is_array().unwrap() {
                let last = held.len().unwrap() as i32 - 1;
                held.get_array(last).unwrap().unwrap()
            } else {
                held
            };
            let mark = last.get_dict("Obj").unwrap().unwrap();
            let contents = mark.get_dict("Contents").unwrap().unwrap();
            assert_eq!(contents.as_string().unwrap(), "SECRET-note", "{kids}");
        }
    }
}
