//! Wish 181: a saved PDF keeps no earlier copy of anything changed or
//! removed. A grade typed over, a note's old words, a deleted note: none
//! of it is left in the file, not in an earlier revision and not as an
//! object nothing leads to, while undo after the save still brings a
//! deleted note back. A signed form is appended to instead, so its
//! signature stays valid. Each saved file is checked by qpdf and searched
//! whole, every stream uncompressed, and as written.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, Kind, Removed, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::Rect;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, flatten};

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

/// A one-page form whose text field `grade` holds `grade`, with its look
/// drawn; `extra` goes into the form's dictionary and `fields` adds to its
/// field list.
fn graded_with(grade: &str, extra: &str, fields: &str, more: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R{fields}] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >>{extra} >> >>"
        )
        .into_bytes(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Essay) Tj ET\n"),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the grade
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /AP << /N 7 0 R >> >>"
        )
        .into_bytes(),
        // 7: the grade's look
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 16 Tf 2 8 Td ({grade}) Tj ET EMC").as_bytes(),
        ),
    ];
    objects.extend(more.iter().cloned());
    common::assemble_pdf(&objects)
}

fn graded(grade: &str) -> Vec<u8> {
    graded_with(grade, "", "", &[])
}

/// `bytes` with an update appended, as another app's quick save writes
/// one: object 6 (the grade) replaced by one holding `grade`, the earlier
/// one still in the file above it.
fn with_update(bytes: &[u8], grade: &str) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    let start = text.rfind("startxref").unwrap();
    let previous: usize = text[start + 9..]
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let size: usize = {
        let at = text.rfind("/Size").unwrap();
        text[at + 5..]
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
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

/// The whole file at `path` as text, every stream and object stream
/// uncompressed by qpdf, after qpdf finds it sound, with the bytes as
/// written after it (an earlier revision, an object nothing leads to).
fn whole_file(path: &Path) -> String {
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
    assert!(out.status.success());
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    text
}

/// The form's fields as pdftk reads them: (name, value).
fn pdftk_fields(path: &Path) -> Vec<(String, String)> {
    let out = Command::new("pdftk")
        .arg(path)
        .args(["dump_data_fields_utf8"])
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk could not read {}",
        path.display()
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .split("---")
        .filter_map(|block| {
            let mut name = None;
            let mut value = String::new();
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("FieldName: ") {
                    name = Some(rest.to_owned());
                } else if let Some(rest) = line.strip_prefix("FieldValue: ") {
                    value = rest.to_owned();
                }
            }
            name.map(|name| (name, value))
        })
        .collect()
}

fn set_grade(handle: &DocumentHandle, value: &str) {
    let id = flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == "grade")
        .expect("the grade field")
        .id;
    flatten(block_on(handle.edit(
        0,
        Edit::SetField {
            id,
            value: value.into(),
        },
    )))
    .unwrap();
}

fn note(words: &str, y: f32) -> Annotation {
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(40.0, y, 60.0, y + 20.0));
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

fn restore(handle: &DocumentHandle, removed: Removed) {
    flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
}

fn notes(handle: &DocumentHandle) -> Vec<String> {
    let mut words: Vec<String> = flatten(block_on(handle.markup(0)))
        .unwrap()
        .annotations
        .into_iter()
        .map(|annotation| annotation.contents)
        .collect();
    words.sort();
    words
}

/// A grade typed over and saved, twice: the file holds only the newest
/// grade, as pdftk reads it and anywhere in its bytes.
#[test]
fn a_grade_typed_over_leaves_only_the_new_grade_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Grade-84"));
    set_grade(&handle, "Grade-86");
    save(&handle, &path);
    let file = whole_file(&path);
    assert!(file.contains("Grade-86"));
    assert!(
        !file.contains("Grade-84"),
        "the old grade is still in the file"
    );
    set_grade(&handle, "Grade-88");
    save(&handle, &path);
    let file = whole_file(&path);
    assert!(
        !file.contains("Grade-84") && !file.contains("Grade-86"),
        "an older grade is still in the file"
    );
    assert_eq!(
        pdftk_fields(&path),
        [("grade".to_owned(), "Grade-88".to_owned())]
    );
}

/// A file that arrives with an older grade left in an earlier revision
/// (another app's quick save) holds only the current one once Cove saves
/// any change to it.
#[test]
fn a_file_that_arrives_with_an_older_grade_inside_is_cleaned_by_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let arrived = with_update(&graded("Grade-61"), "Grade-62");
    let (handle, path) = open(&dir, "Bo.pdf", &arrived);
    assert!(
        whole_file(&path).contains("Grade-61"),
        "the fixture holds it"
    );
    add(&handle, &note("Checked", 40.0));
    save(&handle, &path);
    let file = whole_file(&path);
    assert!(
        !file.contains("Grade-61"),
        "the older grade is still in the file"
    );
    assert_eq!(
        pdftk_fields(&path),
        [("grade".to_owned(), "Grade-62".to_owned())]
    );
}

/// A note's words changed: the old words are gone from the file.
#[test]
fn a_notes_old_words_leave_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Grade-90"));
    let mut first = note("Draft-words-17", 40.0);
    add(&handle, &first);
    save(&handle, &path);
    assert!(whole_file(&path).contains("Draft-words-17"));
    first.contents = "Final-words-18".into();
    flatten(block_on(handle.edit(0, Edit::Update(first, None)))).unwrap();
    save(&handle, &path);
    let file = whole_file(&path);
    assert!(file.contains("Final-words-18"));
    assert!(
        !file.contains("Draft-words-17"),
        "the old words are still in the file"
    );
}

/// A note saved, deleted and saved again leaves nothing of it in the file;
/// ⌘Z after that save brings it back, and saving keeps it.
#[test]
fn a_deleted_note_leaves_no_trace_and_undo_after_saving_brings_it_back() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Grade-90"));
    let secret = note("Secret-note-55", 40.0);
    add(&handle, &secret);
    save(&handle, &path);
    assert!(whole_file(&path).contains("Secret-note-55"));
    let removed = remove(&handle, &secret.id);
    save(&handle, &path);
    assert!(
        !whole_file(&path).contains("Secret-note-55"),
        "the deleted note is still in the file"
    );
    restore(&handle, removed);
    assert_eq!(notes(&handle), ["Secret-note-55"]);
    save(&handle, &path);
    assert!(whole_file(&path).contains("Secret-note-55"));
    let (reopened, _) = open(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(notes(&reopened), ["Secret-note-55"]);
}

/// A note added after a save that left a deleted one out does not take the
/// deleted one's place: undoing the deletion brings back both, each with
/// its own words, before and after saving.
#[test]
fn a_note_added_after_a_save_keeps_apart_from_a_deleted_one_brought_back() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Grade-90"));
    let first = note("First-note-1", 40.0);
    add(&handle, &first);
    save(&handle, &path);
    let removed = remove(&handle, &first.id);
    save(&handle, &path);
    add(&handle, &note("Second-note-2", 80.0));
    save(&handle, &path);
    restore(&handle, removed);
    assert_eq!(notes(&handle), ["First-note-1", "Second-note-2"]);
    save(&handle, &path);
    let (reopened, _) = open(&dir, "again.pdf", &std::fs::read(&path).unwrap());
    assert_eq!(notes(&reopened), ["First-note-1", "Second-note-2"]);
}

/// Carrying what a save left out to the document read back from it is not
/// itself a change: with nothing else done, there is nothing to save.
#[test]
fn what_a_save_left_out_is_not_a_change_to_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Ada.pdf");
    std::fs::write(&path, graded("Grade-90")).unwrap();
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

/// A signed form is appended to, so the bytes its signature covers stay
/// as they were and the signature stays valid.
#[test]
fn a_signed_form_is_appended_to_so_its_signature_holds() {
    let dir = tempfile::tempdir().unwrap();
    let signed = graded_with(
        "Grade-70",
        " /SigFlags 3",
        " 8 0 R",
        &[
            // 8: a signed signature field
            b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (signature) /V 9 0 R \
/Rect [0 0 0 0] /P 3 0 R /F 132 >>"
                .to_vec(),
            // 9: the signature
            b"<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
/ByteRange [0 0 0 0] /Contents <00> >>"
                .to_vec(),
        ],
    );
    let (handle, path) = open(&dir, "Signed.pdf", &signed);
    set_grade(&handle, "Grade-71");
    save(&handle, &path);
    let saved = std::fs::read(&path).unwrap();
    assert!(saved.starts_with(&signed), "the signed bytes changed");
    assert!(
        pdftk_fields(&path)
            .iter()
            .any(|(name, value)| name == "grade" && value == "Grade-71")
    );
}
