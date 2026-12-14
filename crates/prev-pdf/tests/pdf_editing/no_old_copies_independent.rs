//! Independent check of wish 181 (written by the reviewer in Sol's seat,
//! not the builder). A grading session on a two-field form: a score typed
//! over twice, a note written and reworded, a note deleted, undo and redo
//! across several saves. After every save the file, read by qpdf with
//! every stream uncompressed and also as written, must hold only the
//! current values; the other field and everything the file still uses
//! (bookmarks, an attachment, a link, the tag tree) must survive; and the
//! edits undone after a save must come back. Signed forms must still be
//! appended to.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, RemovalToken, flatten};

/// A one-page form with a `score` field holding `score` and a `kept`
/// field holding `Keep-me-99`, each with its drawn look, plus a bookmark,
/// an attached file, a web link, a tag tree and one object nothing uses
/// (`Orphan-junk-K`). `catalog_extra` goes into the catalog,
/// `fields_extra` into the form's field list; `more` objects follow from
/// number 16.
fn form_with(score: &str, catalog_extra: &str, fields_extra: &str, more: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        // 1: catalog
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R \
/Names << /EmbeddedFiles << /Names [(rubric.txt) 12 0 R] >> >> \
/StructTreeRoot 15 0 R /MarkInfo << /Marked true >> \
/AcroForm << /Fields [6 0 R 8 0 R{fields_extra}] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 5 0 R >> >> >>{catalog_extra} >>"
        )
        .into_bytes(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R 8 0 R 14 0 R] /StructParents 0 >>"
            .to_vec(),
        // 4
        common::stream_object("", b"BT /F1 20 Tf 72 700 Td (Lab report) Tj ET\n"),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the score
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (score) /V ({score}) \
/Rect [400 700 520 730] /DA (/Helv 14 Tf 0 g) /P 3 0 R /F 4 /AP << /N 7 0 R >> >>"
        )
        .into_bytes(),
        // 7: the score's look
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 14 Tf 2 8 Td ({score}) Tj ET EMC").as_bytes(),
        ),
        // 8: the field left alone
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (kept) /V (Keep-me-99) \
/Rect [400 650 520 680] /DA (/Helv 14 Tf 0 g) /P 3 0 R /F 4 /AP << /N 9 0 R >> >>"
            .to_vec(),
        // 9
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            b"/Tx BMC BT /Helv 14 Tf 2 8 Td (Keep-me-99) Tj ET EMC",
        ),
        // 10: outline
        b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>".to_vec(),
        // 11
        b"<< /Title (Outline-Chapter-Q) /Parent 10 0 R /Dest [3 0 R /Fit] >>".to_vec(),
        // 12: file spec of the attachment
        b"<< /Type /Filespec /F (rubric.txt) /UF (rubric.txt) /EF << /F 13 0 R >> >>".to_vec(),
        // 13: the attachment's bytes
        common::stream_object("/Type /EmbeddedFile", b"Attached-rubric-Z"),
        // 14: a web link
        b"<< /Type /Annot /Subtype /Link /Rect [72 600 300 620] /Border [0 0 0] \
/A << /S /URI /URI (https://example.invalid/Linked-rubric-L) >> >>"
            .to_vec(),
        // 15: tag tree
        b"<< /Type /StructTreeRoot /K << /S /Document /P 15 0 R /K [] /T (Tagged-tree-T) >> >>"
            .to_vec(),
    ];
    objects.extend(more.iter().cloned());
    objects.push(b"<< /Unused (Orphan-junk-K) >>".to_vec());
    common::assemble_pdf(&objects)
}

fn form(score: &str) -> Vec<u8> {
    form_with(score, "", "", &[])
}

fn open(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> (DocumentHandle, PathBuf) {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(_) => (handle, path),
        Opened::NeedsPassword => panic!("not encrypted"),
    }
}

fn save(handle: &DocumentHandle, path: &Path) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
}

/// The saved file, sound by `qpdf --check`, as qpdf writes it out with
/// every stream uncompressed, followed by its bytes as written.
fn everything_in(path: &Path) -> String {
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("qpdf");
    assert!(
        check.status.success(),
        "qpdf --check failed: {}",
        String::from_utf8_lossy(&check.stdout)
    );
    let qdf = Command::new("qpdf")
        .args([
            "--qdf",
            "--object-streams=disable",
            "--stream-data=uncompress",
            "--decode-level=all",
        ])
        .arg(path)
        .arg("-")
        .output()
        .expect("qpdf");
    assert!(qdf.status.success(), "qpdf could not write the file out");
    let mut all = String::from_utf8_lossy(&qdf.stdout).into_owned();
    all.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    all
}

/// How many times the file was written: one revision per `startxref`.
fn revisions(path: &Path) -> usize {
    let bytes = std::fs::read(path).unwrap();
    bytes.windows(9).filter(|w| w == b"startxref").count()
}

fn field_id(handle: &DocumentHandle, name: &str) -> i32 {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("field {name}"))
        .id
}

fn field_value(handle: &DocumentHandle, name: &str) -> String {
    flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("field {name}"))
        .value
}

fn edit(handle: &DocumentHandle, change: Edit) -> Option<prev_pdf::annotation::Removed> {
    flatten(block_on(handle.edit(0, change))).unwrap().removed
}

fn set(handle: &DocumentHandle, name: &str, value: &str) {
    let id = field_id(handle, name);
    edit(
        handle,
        Edit::SetField {
            id,
            value: value.into(),
        },
    );
}

fn note_words(handle: &DocumentHandle) -> Vec<String> {
    let mut words: Vec<String> = flatten(block_on(handle.markup(0)))
        .unwrap()
        .annotations
        .into_iter()
        .filter(|annotation| !annotation.contents.is_empty())
        .map(|annotation| annotation.contents)
        .collect();
    words.sort();
    words
}

fn absent(file: &str, gone: &[&str], when: &str) {
    for value in gone {
        assert!(
            !file.contains(value),
            "{when}: an earlier value {value:?} is still readable in the saved file"
        );
    }
}

fn present(file: &str, kept: &[&str], when: &str) {
    for value in kept {
        assert!(
            file.contains(value),
            "{when}: {value:?} is missing from the saved file"
        );
    }
}

/// Everything the file still uses, which a whole save must keep.
const STILL_USED: [&str; 5] = [
    "Keep-me-99",
    "Outline-Chapter-Q",
    "Attached-rubric-Z",
    "Linked-rubric-L",
    "Tagged-tree-T",
];

/// A grading session across five saves: only the current score and note
/// words are ever left in the file, nothing still used is lost, and undo
/// and redo after a save (a score put back, a deleted note brought back
/// two saves later, an added note taken off and put back) all work.
#[test]
fn a_grading_session_leaves_only_current_values_and_undo_works_across_saves() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Student.pdf", &form("Score-A71"));
    assert!(everything_in(&path).contains("Orphan-junk-K"));

    // Save 1: a score and a note.
    set(&handle, "score", "Score-B72");
    let mut comment = Annotation::new(new_id(), Kind::Note, Rect::new(40.0, 40.0, 60.0, 60.0));
    comment.contents = "Note-draft-alpha".into();
    edit(&handle, Edit::Add(comment.clone(), None));
    save(&handle, &path);
    let file = everything_in(&path);
    absent(&file, &["Score-A71", "Orphan-junk-K"], "save 1");
    present(&file, &["Score-B72", "Note-draft-alpha"], "save 1");
    present(&file, &STILL_USED, "save 1");
    assert_eq!(revisions(&path), 1, "save 1 appended a revision");

    // Save 2: score typed over again, note reworded.
    set(&handle, "score", "Score-C73");
    let before = comment.clone();
    comment.contents = "Note-final-omega".into();
    edit(&handle, Edit::Update(comment.clone(), None));
    save(&handle, &path);
    let file = everything_in(&path);
    absent(
        &file,
        &["Score-A71", "Score-B72", "Note-draft-alpha"],
        "save 2",
    );
    present(&file, &["Score-C73", "Note-final-omega"], "save 2");
    present(&file, &STILL_USED, "save 2");
    assert_eq!(revisions(&path), 1, "save 2 appended a revision");

    // Undo the rewording and the score (as Cove's history does), save 3.
    edit(&handle, Edit::Update(before, None));
    let id = field_id(&handle, "score");
    edit(
        &handle,
        Edit::SetField {
            id,
            value: "Score-B72".into(),
        },
    );
    assert_eq!(field_value(&handle, "score"), "Score-B72");
    assert_eq!(note_words(&handle), ["Note-draft-alpha"]);
    save(&handle, &path);
    let file = everything_in(&path);
    absent(&file, &["Score-C73", "Note-final-omega"], "save 3 (undo)");
    present(&file, &["Score-B72", "Note-draft-alpha"], "save 3 (undo)");

    // Delete the note the way Cove does (kept for undo), save 4, then
    // change the score and save 5: the note is two saves gone.
    let token = RemovalToken::default();
    edit(
        &handle,
        Edit::RemoveForUndo(comment.id.clone(), token.clone()),
    );
    save(&handle, &path);
    absent(
        &everything_in(&path),
        &["Note-draft-alpha"],
        "save 4 (deleted)",
    );
    set(&handle, "score", "Score-D74");
    save(&handle, &path);
    let file = everything_in(&path);
    absent(
        &file,
        &["Note-draft-alpha", "Score-B72", "Score-C73"],
        "save 5",
    );
    present(&file, &STILL_USED, "save 5");

    // Undo the deletion two saves later: the note comes back with its words.
    edit(&handle, Edit::RestoreAfterRemoval(token));
    assert_eq!(note_words(&handle), ["Note-draft-alpha"]);

    // Add a second note, undo the addition (Cove removes it), save, redo.
    let mut second = Annotation::new(new_id(), Kind::Note, Rect::new(40.0, 90.0, 60.0, 110.0));
    second.contents = "Note-second-beta".into();
    edit(&handle, Edit::Add(second.clone(), None));
    let undone = edit(&handle, Edit::Remove(second.id.clone())).expect("undo data");
    save(&handle, &path);
    absent(
        &everything_in(&path),
        &["Note-second-beta"],
        "save 6 (undone add)",
    );
    edit(&handle, Edit::Restore(undone));
    assert_eq!(
        note_words(&handle),
        ["Note-draft-alpha", "Note-second-beta"]
    );
    save(&handle, &path);
    let file = everything_in(&path);
    present(
        &file,
        &["Note-draft-alpha", "Note-second-beta", "Score-D74"],
        "save 7",
    );
    present(&file, &STILL_USED, "save 7");
    absent(&file, &["Score-A71", "Score-B72", "Score-C73"], "save 7");
    assert_eq!(revisions(&path), 1, "save 7 appended a revision");

    // Read back on its own, the file holds exactly what the window showed.
    let (again, _) = open(&dir, "Reopened.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(field_value(&again, "score"), "Score-D74");
    assert_eq!(field_value(&again, "kept"), "Keep-me-99");
    assert_eq!(note_words(&again), ["Note-draft-alpha", "Note-second-beta"]);
}

/// A form signed only by a filled signature field (no `/SigFlags`), and
/// one carrying Adobe's Reader grant (`/Perms`), are appended to: the
/// bytes as received stay the start of the saved file, untouched.
#[test]
fn forms_signed_by_a_signature_value_or_a_reader_grant_are_appended_to() {
    let signed_field = form_with(
        "Score-S51",
        "",
        " 16 0 R",
        &[
            // 16: a filled signature field
            b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 17 0 R \
/Rect [0 0 0 0] /P 3 0 R /F 132 >>"
                .to_vec(),
            // 17
            b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> >>"
                .to_vec(),
        ],
    );
    let granted = form_with(
        "Score-S51",
        " /Perms << /UR3 16 0 R >>",
        "",
        &[
            b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> /Reference [] >>"
                .to_vec(),
        ],
    );
    for (name, received) in [("Signed.pdf", signed_field), ("Granted.pdf", granted)] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, path) = open(&dir, name, &received);
        set(&handle, "score", "Score-S52");
        save(&handle, &path);
        let saved = std::fs::read(&path).unwrap();
        assert!(
            saved.starts_with(&received),
            "{name}: the bytes as received were rewritten, which breaks a signature"
        );
        let (again, _) = open(&dir, "Reopened.pdf", &saved);
        assert_eq!(field_value(&again, "score"), "Score-S52", "{name}");
    }
}
