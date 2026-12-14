//! Wish 182: what a whole-file save left out (wish 181) is kept in memory
//! for undo, and an undo puts back only what it brings back: a note and
//! what it uses, never the rest, such as a page's text a redaction removed,
//! which a signed form's next save would append to the file. An undo that
//! needs something that was not kept says so instead of bringing back
//! nothing, and a signed form saved in place still keeps what an earlier
//! save left out.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, Removed, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, PageEdit, flatten};

/// A one-page form (or two pages, when `two`) with a score field, the page
/// text `Secret-text-X` near the top and `Public-text-Y` lower down; when
/// `signed`, with a filled signature field as well.
fn form(signed: bool, two: bool) -> Vec<u8> {
    let fields = if signed { "6 0 R 7 0 R" } else { "6 0 R" };
    let flags = if signed { " /SigFlags 3" } else { "" };
    let kids = if two { "[3 0 R 9 0 R]" } else { "[3 0 R]" };
    let count = if two { 2 } else { 1 };
    common::assemble_pdf(&[
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [{fields}] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >>{flags} >> >>"
        )
        .into_bytes(),
        // 2
        format!("<< /Type /Pages /Kids {kids} /Count {count} >>").into_bytes(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object(
            "",
            b"BT /F1 20 Tf 72 700 Td (Secret-text-X) Tj ET \
BT /F1 20 Tf 72 300 Td (Public-text-Y) Tj ET\n",
        ),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the score
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (score) /V (S1) \
/Rect [400 100 520 130] /P 3 0 R /F 4 >>"
            .to_vec(),
        // 7: a filled signature field
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 8 0 R \
/Rect [0 0 0 0] /P 3 0 R /F 132 >>"
            .to_vec(),
        // 8: the signature
        b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> >>"
            .to_vec(),
        // 9: a second page, when `two`
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 10 0 R >>".to_vec(),
        // 10
        common::stream_object("", b"BT /F1 20 Tf 72 700 Td (Page-two) Tj ET\n"),
    ])
}

fn open(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> (DocumentHandle, PathBuf) {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(_) => (handle, path),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

fn save(handle: &DocumentHandle, path: &Path) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
}

/// The file at `path` as qpdf finds it, every stream uncompressed, with
/// the bytes as written after it.
fn whole_file(path: &Path) -> String {
    let out = Command::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=disable",
            "--stream-data=uncompress",
        ])
        .arg(path)
        .arg("-")
        .output()
        .expect("run qpdf");
    assert!(
        out.status.success(),
        "qpdf: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    text
}

fn note(words: &str) -> Annotation {
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(40.0, 400.0, 60.0, 420.0));
    note.contents = words.into();
    note
}

fn add(handle: &DocumentHandle, annotation: &Annotation) {
    flatten(block_on(
        handle.edit(0, Edit::Add(annotation.clone(), None)),
    ))
    .unwrap();
}

fn remove(handle: &DocumentHandle, id: &str) -> Removed {
    flatten(block_on(handle.edit(0, Edit::Remove(id.into()))))
        .unwrap()
        .removed
        .expect("what undo needs")
}

fn notes(handle: &DocumentHandle) -> Vec<String> {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .annotations
        .into_iter()
        .map(|annotation| annotation.contents)
        .collect()
}

/// The reviewer's case (wish 182, Done when): a signed form is redacted
/// and saved, then a note added, deleted and brought back with ⌘Z, and
/// saved again. The redacted words stay out of the file, and the note is
/// back on the page. The same on an unsigned form.
#[test]
fn redacted_words_stay_out_after_a_note_is_deleted_undone_and_saved() {
    for signed in [true, false] {
        let what = if signed { "signed" } else { "unsigned" };
        let dir = tempfile::tempdir().unwrap();
        let (handle, path) = open(&dir, "Form.pdf", &form(signed, false));
        let mark = Annotation::new(new_id(), Kind::Redact, Rect::new(50.0, 70.0, 400.0, 110.0));
        add(&handle, &mark);
        flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).unwrap();
        save(&handle, &path);
        let file = whole_file(&path);
        assert!(
            !file.contains("Secret-text-X"),
            "{what}: the redaction left the words"
        );
        assert!(
            file.contains("Public-text-Y"),
            "{what}: the redaction took too much"
        );

        let later = note("Later-note");
        add(&handle, &later);
        let removed = remove(&handle, &later.id);
        flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
        assert_eq!(
            notes(&handle),
            ["Later-note"],
            "{what}: the note did not come back"
        );
        save(&handle, &path);
        let file = whole_file(&path);
        assert!(
            !file.contains("Secret-text-X"),
            "{what}: the redacted words came back into the file"
        );
        let (reopened, _) = open(&dir, "again.pdf", &std::fs::read(&path).unwrap());
        assert_eq!(
            notes(&reopened),
            ["Later-note"],
            "{what}: the saved file lost the note"
        );
    }
}

/// A note deleted before a save, and so left out of the file, comes back
/// with ⌘Z only if what the save left out was kept; when it was not (more
/// than the memory limit, or setting it aside failed), the undo says so
/// rather than reporting success with nothing put back.
#[test]
fn an_undo_whose_note_was_not_kept_after_a_save_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Form.pdf");
    std::fs::write(&path, form(false, false)).unwrap();
    let mut document = MupdfEngine.open(&path).unwrap();
    let gone = note("Gone-note");
    document.add_annotation(0, &gone, None).unwrap();
    let _ = document.save().unwrap();
    let removed = document.remove_annotation(0, &gone.id).unwrap();
    let bytes = document.save().unwrap();
    assert!(document.left_out().is_some(), "the save left the note out");
    // Read back without what the save left out.
    let mut reopened = MupdfEngine.open_bytes(&bytes).unwrap();
    let undone = reopened.restore_annotation(0, &removed);
    // Shown after "Could not change the document: " (Neon's wording).
    assert_eq!(
        undone.map_err(|error| error.to_string()),
        Err("the deleted item wasn’t kept after saving and can’t be restored".to_owned()),
        "the undo reported success with nothing put back: {:?}",
        reopened.annotations(0).unwrap()
    );
    assert!(reopened.annotations(0).unwrap().is_empty());
}

/// A signed form: a note deleted, a page removed (a whole-file save that
/// leaves the note out), then a field typed and saved in place. ⌘Z on the
/// deletion still brings the note back, and saving keeps it.
#[test]
fn a_signed_form_saved_in_place_keeps_what_an_earlier_save_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Signed.pdf", &form(true, true));
    let kept = note("Kept-note");
    add(&handle, &kept);
    save(&handle, &path);
    let removed = remove(&handle, &kept.id);
    flatten(block_on(handle.pages(PageEdit::Remove(vec![1])))).unwrap();
    save(&handle, &path);
    assert!(!whole_file(&path).contains("Kept-note"));
    let score = flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == "score")
        .unwrap()
        .id;
    flatten(block_on(handle.edit(
        0,
        Edit::SetField {
            id: score,
            value: "S2".into(),
        },
    )))
    .unwrap();
    let before = std::fs::read(&path).unwrap();
    save(&handle, &path);
    assert!(
        std::fs::read(&path).unwrap().starts_with(&before),
        "the signed form was not saved in place"
    );
    flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
    assert_eq!(notes(&handle), ["Kept-note"]);
    save(&handle, &path);
    let (reopened, _) = open(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(notes(&reopened), ["Kept-note"]);
}

#[test]
fn a_saved_deletion_keeps_outline_target_objects_available_for_undo() {
    use prev_pdf::worker::PageOutcome;
    let bytes = common::assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 7 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
        b"<< /Type /Outlines /First 5 0 R /Last 5 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Second) /Parent 4 0 R /Dest [7 0 R /Fit] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 6 0 R >> >> /Contents 8 0 R >>".to_vec(),
        common::stream_object("", b"BT /F1 20 Tf 72 700 Td (Original grade) Tj ET\n"),
    ]);
    let dir = tempfile::tempdir().unwrap();
    // The outline is the only remaining path to the deleted page. Its
    // objects must be reserved even on engines that retain free tail slots.
    let mut original = MupdfEngine.open_bytes(&bytes).unwrap();
    original.remove_page(1).unwrap();
    original.save().unwrap();
    assert!(original.left_out().is_some());
    let (handle, path) = open(&dir, "paper.pdf", &bytes);
    let PageOutcome::Removed(removed) = flatten(block_on(handle.pages(PageEdit::Remove(vec![1]))))
        .unwrap()
        .outcome
    else {
        panic!()
    };
    save(&handle, &path);
    assert!(!whole_file(&path).contains("Original grade"));
    let grade = note("Later note");
    add(&handle, &grade);
    remove(&handle, &grade.id);
    flatten(block_on(handle.pages(PageEdit::Restore(removed)))).unwrap();
    save(&handle, &path);
    let reopened = MupdfEngine.open(&path).unwrap();
    assert_eq!(reopened.page_count().unwrap(), 2);
    let text = reopened.display(1).unwrap().text().unwrap();
    let words: String = text
        .lines
        .iter()
        .flat_map(|line| line.chars.iter().map(|ch| ch.character))
        .collect();
    assert_eq!(words, "Original grade");
}
