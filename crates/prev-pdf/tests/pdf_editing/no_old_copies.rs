//! A saved PDF keeps no earlier copy of anything changed or
//! removed. A grade typed over, a note's old words, a deleted note: none
//! of it is left in the file, not in an earlier revision and not as an
//! object nothing leads to, while undo after the save still brings a
//! deleted note back. A signed or Reader-granted form is appended to
//! instead, so its signature stays valid.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    self, edit_doc, note, open_handle, pdftk_fields, qpdf_whole_file, save_handle, set_field,
};

use std::path::Path;

use futures::executor::block_on;
use prev_pdf::annotation::Removed;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, RemovalToken, flatten};

/// A one-page form holding `score` (`grade`) plus a second kept field,
/// outline, attachment, web link, tag tree, and an unreferenced orphan object.
fn rich_form(
    grade: &str,
    catalog_extra: &str,
    acro_extra: &str,
    fields_extra: &str,
    more: &[Vec<u8>],
) -> Vec<u8> {
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R \
/Names << /EmbeddedFiles << /Names [(rubric.txt) 12 0 R] >> >> \
/StructTreeRoot 15 0 R /MarkInfo << /Marked true >> \
/AcroForm << /Fields [6 0 R 8 0 R{fields_extra}] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 5 0 R >> >>{acro_extra} >>{catalog_extra} >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R 8 0 R 14 0 R] /StructParents 0 >>"
            .to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 700 Td (Lab report) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /AP << /N 7 0 R >> >>"
        )
        .into_bytes(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] /Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 16 Tf 2 8 Td ({grade}) Tj ET EMC").as_bytes(),
        ),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (kept) /V (Keep-me-99) \
/Rect [400 650 520 680] /DA (/Helv 14 Tf 0 g) /P 3 0 R /F 4 /AP << /N 9 0 R >> >>"
            .to_vec(),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] /Resources << /Font << /Helv 5 0 R >> >>",
            b"/Tx BMC BT /Helv 14 Tf 2 8 Td (Keep-me-99) Tj ET EMC",
        ),
        b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Outline-Chapter-Q) /Parent 10 0 R /Dest [3 0 R /Fit] >>".to_vec(),
        b"<< /Type /Filespec /F (rubric.txt) /UF (rubric.txt) /EF << /F 13 0 R >> >>".to_vec(),
        stream_object("/Type /EmbeddedFile", b"Attached-rubric-Z"),
        b"<< /Type /Annot /Subtype /Link /Rect [72 600 300 620] /Border [0 0 0] \
/A << /S /URI /URI (https://example.invalid/Linked-rubric-L) >> >>"
            .to_vec(),
        b"<< /Type /StructTreeRoot /K << /S /Document /P 15 0 R /K [] /T (Tagged-tree-T) >> >>"
            .to_vec(),
    ];
    objects.extend(more.iter().cloned());
    objects.push(b"<< /Unused (Orphan-junk-K) >>".to_vec());
    assemble_pdf(&objects)
}

/// Appends an incremental update replacing object 6 (`grade`), leaving the older value above it.
fn with_update(bytes: &[u8], grade: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    let parse_after = |needle: &str| -> usize {
        let at = text.rfind(needle).unwrap();
        text[at + needle.len()..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let (previous, size) = (parse_after("startxref"), parse_after("/Size"));
    let mut out = bytes.to_vec();
    let offset = out.len();
    out.extend_from_slice(
        format!(
            "6 0 obj\n<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>\nendobj\n"
        )
        .as_bytes(),
    );
    let xref = out.len();
    out.extend_from_slice(
        format!(
            "xref\n6 1\n{offset:010} 00000 n \ntrailer\n<< /Size {size} /Root 1 0 R /Prev {previous} >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

fn revisions(path: &Path) -> usize {
    std::fs::read(path)
        .unwrap()
        .windows(9)
        .filter(|w| w == b"startxref")
        .count()
}

fn notes(handle: &DocumentHandle) -> Vec<String> {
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

fn remove(handle: &DocumentHandle, id: &str) -> Removed {
    edit_doc(handle, 0, Edit::Remove(id.into())).expect("what undo needs")
}

const STILL_USED: [&str; 5] = [
    "Keep-me-99",
    "Outline-Chapter-Q",
    "Attached-rubric-Z",
    "Linked-rubric-L",
    "Tagged-tree-T",
];

fn assert_clean(path: &Path, present: &[&str], absent: &[&str], when: &str) {
    let file = qpdf_whole_file(path);
    for value in present {
        assert!(file.contains(value), "{when}: missing {value:?}");
    }
    for value in absent {
        assert!(!file.contains(value), "{when}: leaked old {value:?}");
    }
}

/// Across an entire multi-save grading session, overwritten grades, reworded or
/// deleted notes, and orphan junk leave no trace in the saved file while all
/// still-used document structures survive and undo/redo works across saves.
#[test]
fn a_grading_session_leaves_only_current_values_and_undo_works_across_saves() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(
        &dir,
        "Student.pdf",
        &rich_form("Score-A71", "", "", "", &[]),
    );
    assert!(qpdf_whole_file(&path).contains("Orphan-junk-K"));

    // Save 1: grade overwritten and note added; orphan junk cleaned.
    set_field(&handle, 0, "grade", "Score-B72");
    let mut comment = note("Note-draft-alpha", 40.0);
    edit_doc(&handle, 0, Edit::Add(comment.clone(), None));
    save_handle(&handle, &path);
    assert_clean(
        &path,
        &["Score-B72", "Note-draft-alpha"],
        &["Score-A71", "Orphan-junk-K"],
        "save 1",
    );
    assert_clean(&path, &STILL_USED, &[], "save 1");
    assert_eq!(revisions(&path), 1);

    // Save 2: grade typed over again and note reworded.
    set_field(&handle, 0, "grade", "Score-C73");
    let before = comment.clone();
    comment.contents = "Note-final-omega".into();
    edit_doc(&handle, 0, Edit::Update(comment.clone(), None));
    save_handle(&handle, &path);
    assert_clean(
        &path,
        &["Score-C73", "Note-final-omega"],
        &["Score-A71", "Score-B72", "Note-draft-alpha"],
        "save 2",
    );
    assert_clean(&path, &STILL_USED, &[], "save 2");
    assert_eq!(revisions(&path), 1);
    assert_eq!(
        pdftk_fields(&path, false),
        harness::owned_pairs(&[("grade", "Score-C73"), ("kept", "Keep-me-99")])
    );

    // Save 3: undo rewording and grade.
    edit_doc(&handle, 0, Edit::Update(before, None));
    set_field(&handle, 0, "grade", "Score-B72");
    save_handle(&handle, &path);
    assert_clean(
        &path,
        &["Score-B72", "Note-draft-alpha"],
        &["Score-C73", "Note-final-omega"],
        "save 3",
    );

    // Saves 4 & 5: delete via RemoveForUndo, edit grade, then restore 2 saves later.
    let token = RemovalToken::default();
    edit_doc(
        &handle,
        0,
        Edit::RemoveForUndo(comment.id.clone(), token.clone()),
    );
    save_handle(&handle, &path);
    assert_clean(&path, &[], &["Note-draft-alpha"], "save 4");
    set_field(&handle, 0, "grade", "Score-D74");
    save_handle(&handle, &path);
    assert_clean(
        &path,
        &STILL_USED,
        &["Note-draft-alpha", "Score-B72", "Score-C73"],
        "save 5",
    );
    edit_doc(&handle, 0, Edit::RestoreAfterRemoval(token));
    assert_eq!(notes(&handle), ["Note-draft-alpha"]);

    // Saves 6 & 7: add second note, remove via Remove, save, restore both.
    let second = note("Note-second-beta", 90.0);
    edit_doc(&handle, 0, Edit::Add(second.clone(), None));
    let undone = remove(&handle, &second.id);
    save_handle(&handle, &path);
    assert_clean(&path, &[], &["Note-second-beta"], "save 6");
    edit_doc(&handle, 0, Edit::Restore(undone));
    assert_eq!(notes(&handle), ["Note-draft-alpha", "Note-second-beta"]);
    save_handle(&handle, &path);
    assert_clean(
        &path,
        &["Note-draft-alpha", "Note-second-beta", "Score-D74"],
        &["Score-A71", "Score-B72", "Score-C73"],
        "save 7",
    );
    assert_clean(&path, &STILL_USED, &[], "save 7");
    assert_eq!(revisions(&path), 1);

    let (reopened, _, _) = open_handle(&dir, "Reopened.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(
        harness::cove_fields(&reopened, 0),
        harness::owned_pairs(&[("grade", "Score-D74"), ("kept", "Keep-me-99")])
    );
    assert_eq!(notes(&reopened), ["Note-draft-alpha", "Note-second-beta"]);
}

/// A file arriving with an older grade in an earlier incremental revision is
/// cleaned by Cove's save.
#[test]
fn a_file_that_arrives_with_an_older_grade_inside_is_cleaned_by_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let arrived = with_update(&harness::graded_form("Bo", "Grade-61", false), "Grade-62");
    let (handle, _, path) = open_handle(&dir, "Bo.pdf", &arrived);
    assert!(qpdf_whole_file(&path).contains("Grade-61"));
    edit_doc(&handle, 0, Edit::Add(note("Checked", 40.0), None));
    save_handle(&handle, &path);
    assert_clean(&path, &["Grade-62"], &["Grade-61"], "cleaned revision");
    assert_eq!(
        pdftk_fields(&path, false),
        harness::owned_pairs(&[("grade", "Grade-62")])
    );
}

/// A note added after a save that left a deleted one out stays distinct when
/// the deleted note is restored across saves.
#[test]
fn a_note_added_after_a_save_keeps_apart_from_a_deleted_one_brought_back() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(
        &dir,
        "Ada.pdf",
        &harness::graded_form("Ada", "Grade-90", false),
    );
    let first = note("First-note-1", 40.0);
    edit_doc(&handle, 0, Edit::Add(first.clone(), None));
    save_handle(&handle, &path);
    let removed = remove(&handle, &first.id);
    save_handle(&handle, &path);
    edit_doc(&handle, 0, Edit::Add(note("Second-note-2", 80.0), None));
    save_handle(&handle, &path);
    edit_doc(&handle, 0, Edit::Restore(removed));
    assert_eq!(notes(&handle), ["First-note-1", "Second-note-2"]);
    save_handle(&handle, &path);
    let (reopened, _, _) = open_handle(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(notes(&reopened), ["First-note-1", "Second-note-2"]);
}

/// Carrying left-out undo objects to a reopened document does not mark it dirty.
#[test]
fn what_a_save_left_out_is_not_a_change_to_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Ada.pdf");
    std::fs::write(&path, harness::graded_form("Ada", "Grade-90", false)).unwrap();
    let mut document = MupdfEngine.open(&path).unwrap();
    let secret = note("Secret-note-55", 40.0);
    document.add_annotation(0, &secret, None).unwrap();
    let _ = document.save().unwrap();
    let removed = document.remove_annotation(0, &secret.id).unwrap();
    let bytes = document.save().unwrap();
    let kept = document.left_out().expect("the deleted note is kept");
    let mut reopened = MupdfEngine.open_bytes(&bytes).unwrap();
    reopened.carry(kept).unwrap();
    assert!(!reopened.has_changes());
    reopened.restore_annotation(0, &removed).unwrap();
    assert!(reopened.has_changes());
    assert_eq!(
        reopened.annotations(0).unwrap()[0].contents,
        "Secret-note-55"
    );
}

/// Signed forms (`/SigFlags`, filled `/FT /Sig` without `/SigFlags`, and
/// `/Perms << /UR3 ... >>` Reader grants) are appended to so signed bytes stay intact.
#[test]
fn signed_and_granted_forms_are_appended_to() {
    let sig_field = b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 17 0 R \
/Rect [0 0 0 0] /P 3 0 R /F 132 >>"
        .to_vec();
    let sig_dict = b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> >>"
        .to_vec();
    let ur3_dict = b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> /Reference [] >>"
        .to_vec();

    let cases = [
        (
            "SigFlags.pdf",
            rich_form(
                "Grade-70",
                "",
                " /SigFlags 3",
                " 16 0 R",
                &[sig_field.clone(), sig_dict.clone()],
            ),
        ),
        (
            "SigFieldOnly.pdf",
            rich_form("Grade-70", "", "", " 16 0 R", &[sig_field, sig_dict]),
        ),
        (
            "Granted.pdf",
            rich_form("Grade-70", " /Perms << /UR3 16 0 R >>", "", "", &[ur3_dict]),
        ),
    ];

    for (name, received) in cases {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, name, &received);
        set_field(&handle, 0, "grade", "Grade-71");
        save_handle(&handle, &path);
        let saved = std::fs::read(&path).unwrap();
        assert!(saved.starts_with(&received), "{name}: signed bytes changed");
        assert!(
            pdftk_fields(&path, false)
                .iter()
                .any(|(field, value)| field == "grade" && value == "Grade-71"),
            "{name}"
        );
        let (reopened, _, _) = open_handle(&dir, "Reopened.pdf", &saved);
        assert!(
            harness::cove_fields(&reopened, 0)
                .iter()
                .any(|(field, value)| field == "grade" && value == "Grade-71"),
            "{name}"
        );
    }
}
