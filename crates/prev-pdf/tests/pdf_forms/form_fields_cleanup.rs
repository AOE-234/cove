//! Wish 179: pages taken out again (an added student's pages undone, or
//! pages deleted) leave no trace of their form fields or grades in the
//! saved file, while the pages kept keep their own grades and redo brings
//! the pages back with theirs. Each saved file is read back with pdftk and
//! qpdf, which do not use MuPDF, and searched whole, every stream
//! uncompressed, for the removed grades.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::engine::RemovedPage;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, PageEdit, PageOutcome, flatten};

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

fn page_edit(handle: &DocumentHandle, edit: PageEdit) -> PageOutcome {
    flatten(block_on(handle.pages(edit))).unwrap().outcome
}

fn insert(handle: &DocumentHandle, at: usize, bytes: Vec<u8>) {
    page_edit(
        handle,
        PageEdit::Insert {
            at,
            bytes: Arc::new(bytes),
        },
    );
}

/// Takes pages out, as ⌘Z on an added file or Delete Page does, and
/// returns what redo needs.
fn remove(handle: &DocumentHandle, pages: Vec<usize>) -> Vec<(usize, RemovedPage)> {
    match page_edit(handle, PageEdit::Remove(pages)) {
        PageOutcome::Removed(removed) => removed,
        other => panic!("pages were not removed: {other:?}"),
    }
}

/// One student's graded form: a page headed with the student's name and a
/// text field `grade` holding `grade`, under a container `page1` when
/// `nested`, with its look drawn.
fn graded(student: &str, grade: &str, nested: bool) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 72 700 Td ({student}) Tj ET\n");
    let (fields, parent, container) = if nested {
        (
            "[7 0 R]",
            " /Parent 7 0 R",
            b"<< /T (page1) /Kids [6 0 R] >>".to_vec(),
        )
    } else {
        ("[6 0 R]", "", b"<< >>".to_vec())
    };
    common::assemble_pdf(&[
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields {fields} \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
        )
        .into_bytes(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", content.as_bytes()),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the grade
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}){parent} \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /AP << /N 8 0 R >> >>"
        )
        .into_bytes(),
        // 7: the container, when nested
        container,
        // 8: the grade's look
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 16 Tf 2 8 Td ({grade}) Tj ET EMC").as_bytes(),
        ),
    ])
}

/// Two pages of one form: the student's name is one field `name` shown
/// on both pages (one widget each), and a calculated field `total` on the
/// second page only, listed in the form's calculation order.
fn two_page_form() -> Vec<u8> {
    common::assemble_pdf(&[
        // 1
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] /CO [9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Form) Tj ET\n"),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the name, one field with a widget on each page
        b"<< /FT /Tx /T (name) /V (Ada Lovelace) /Kids [7 0 R 10 0 R] >>".to_vec(),
        // 7
        b"<< /Type /Annot /Subtype /Widget /Parent 6 0 R /Rect [72 600 300 630] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        // 8
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [10 0 R 9 0 R] >>"
            .to_vec(),
        // 9: the total, on the second page only
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (total) /V (Total-4242) \
/Rect [72 500 300 530] /DA (/Helv 12 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        // 10
        b"<< /Type /Annot /Subtype /Widget /Parent 6 0 R /Rect [72 600 300 630] \
/DA (/Helv 12 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
    ])
}

/// The form fields in the file at `path` as pdftk reads them, every one
/// the form lists (not only those on pages): full name and value.
fn pdftk_fields(path: &Path) -> Vec<(String, String)> {
    let out = Command::new("pdftk")
        .arg(path)
        .args(["dump_data_fields_utf8"])
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk could not read {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    text.split("---")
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

/// The whole file at `path` as text, every stream and object stream
/// uncompressed by qpdf, after qpdf finds it sound.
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
    // And the bytes as written, in case anything is outside what qpdf
    // follows (an earlier revision, an object nothing leads to).
    text.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    text
}

/// Whether the form's calculation order in `file` lists any field.
fn lists_a_calculation(file: &str) -> bool {
    file.match_indices("/CO [").any(|(at, found)| {
        file[at + found.len()..]
            .trim_start()
            .starts_with(|c: char| c.is_ascii_digit())
    })
}

fn page_count(path: &Path) -> usize {
    let out = Command::new("qpdf")
        .arg("--show-npages")
        .arg(path)
        .output()
        .expect("run qpdf");
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

/// Every field on `page` as Cove reads it: (name, value).
fn cove_fields(handle: &DocumentHandle, page: usize) -> Vec<(String, String)> {
    flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .map(|field| (field.name, field.value))
        .collect()
}

pub(super) fn set(handle: &DocumentHandle, page: usize, name: &str, value: &str) {
    let id = flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("no field {name} on page {page}"))
        .id;
    flatten(block_on(handle.edit(
        page,
        Edit::SetField {
            id,
            value: value.into(),
        },
    )))
    .unwrap();
}

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

/// Bo's graded page is added to Ada's form and taken back out again with
/// ⌘Z, and the form saved: nothing of Bo's field or grade is in the file,
/// and Ada keeps hers. Redo, even after that save, brings Bo's page back
/// with Bo's grade, and saving keeps it.
#[test]
fn an_added_student_undone_leaves_no_trace_and_redo_brings_the_grade_back() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Ada", "Ada-91", false));
    insert(&handle, 1, graded("Bo", "Bo-84", false));
    set(&handle, 1, "grade_2", "Bo-86");
    assert_eq!(cove_fields(&handle, 1), owned(&[("grade_2", "Bo-86")]));

    // ⌘Z: the added page goes again.
    let removed = remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(pdftk_fields(&path), owned(&[("grade", "Ada-91")]));
    let file = whole_file(&path);
    for trace in ["Bo-84", "Bo-86", "grade_2", "(Bo)"] {
        assert!(!file.contains(trace), "{trace} is still in the saved file");
    }
    assert!(file.contains("Ada-91"));

    // Redo: Bo's page and grade come back, in Cove and in the file.
    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 0), owned(&[("grade", "Ada-91")]));
    assert_eq!(cove_fields(&handle, 1), owned(&[("grade_2", "Bo-86")]));
    save(&handle, &path);
    assert_eq!(page_count(&path), 2);
    assert_eq!(
        pdftk_fields(&path),
        owned(&[("grade", "Ada-91"), ("grade_2", "Bo-86")])
    );
}

/// Ada's form with Bo's page added is saved, so the file holds Bo's grade;
/// then Bo's page is deleted and the form saved again: no earlier copy of
/// Bo's page, field or grade survives in the file. A grade nested under a
/// container goes with its container.
#[test]
fn a_saved_student_page_deleted_leaves_no_earlier_copy_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Ada", "Ada-91", true));
    insert(&handle, 1, graded("Bo", "Bo-84", true));
    save(&handle, &path);
    assert!(
        whole_file(&path).contains("Bo-84"),
        "the file held Bo's grade"
    );
    assert_eq!(
        pdftk_fields(&path),
        owned(&[("page1.grade", "Ada-91"), ("page1_2.grade", "Bo-84")])
    );

    let removed = remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(pdftk_fields(&path), owned(&[("page1.grade", "Ada-91")]));
    let file = whole_file(&path);
    for trace in ["Bo-84", "page1_2", "(Bo)"] {
        assert!(!file.contains(trace), "{trace} is still in the saved file");
    }

    // Undoing the delete brings it all back.
    page_edit(&handle, PageEdit::Restore(removed));
    save(&handle, &path);
    assert_eq!(
        pdftk_fields(&path),
        owned(&[("page1.grade", "Ada-91"), ("page1_2.grade", "Bo-84")])
    );
    assert_eq!(
        cove_fields(&handle, 1),
        owned(&[("page1_2.grade", "Bo-84")])
    );
}

/// A field shown on a page kept and on the page deleted stays, with its
/// value, losing only the deleted page's box; a field only on the deleted
/// page goes, from the calculation order too. Undo puts back both, in
/// their places.
#[test]
fn a_field_also_on_a_kept_page_stays_and_one_only_on_the_deleted_page_goes() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Form.pdf", &two_page_form());
    let removed = remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(pdftk_fields(&path), owned(&[("name", "Ada Lovelace")]));
    assert_eq!(cove_fields(&handle, 0), owned(&[("name", "Ada Lovelace")]));
    let file = whole_file(&path);
    assert!(
        !file.contains("Total-4242"),
        "the deleted page's total is still in the file"
    );
    assert!(
        !lists_a_calculation(&file),
        "the calculation order still lists the total"
    );

    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1).len(), 2);
    save(&handle, &path);
    assert_eq!(
        pdftk_fields(&path),
        owned(&[("name", "Ada Lovelace"), ("total", "Total-4242")])
    );
    let file = whole_file(&path);
    assert!(
        lists_a_calculation(&file),
        "the total is back in the calculation order"
    );
}

/// A tagged form, as Word or Acrobat makes one, with a bookmark: two
/// pages, a grade on the second, its widget named by the tags and the
/// bookmark leading to that page.
fn tagged_form() -> Vec<u8> {
    common::assemble_pdf(&[
        // 1
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> \
/StructTreeRoot 11 0 R /MarkInfo << /Marked true >> /Outlines 13 0 R >>"
            .to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] /StructParents 0 >>"
            .to_vec(),
        // 4
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Ada) Tj ET\n"),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (Ada-91) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /StructParent 1 >>"
            .to_vec(),
        // 7: the second page's text
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Cy-essay) Tj ET\n"),
        // 8
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 7 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [9 0 R] /StructParents 2 >>"
            .to_vec(),
        // 9
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade2) /V (Cy-77) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 /StructParent 3 >>"
            .to_vec(),
        // 10: the tags for the second page's form field
        b"<< /Type /StructElem /S /Form /P 12 0 R /Pg 8 0 R \
/K << /Type /OBJR /Obj 9 0 R /Pg 8 0 R >> >>"
            .to_vec(),
        // 11
        b"<< /Type /StructTreeRoot /K [12 0 R] \
/ParentTree << /Nums [1 [12 0 R] 3 10 0 R] >> /ParentTreeNextKey 4 >>"
            .to_vec(),
        // 12
        b"<< /Type /StructElem /S /Document /P 11 0 R /K [10 0 R] >>".to_vec(),
        // 13
        b"<< /Type /Outlines /First 14 0 R /Last 14 0 R /Count 1 >>".to_vec(),
        // 14
        b"<< /Title (Cy) /Parent 13 0 R /Dest [8 0 R /Fit] >>".to_vec(),
    ])
}

/// What leads to a deleted page besides the page list (the tags, a
/// bookmark) is cut, so its grade and text are not in the saved file;
/// undo brings the page and the grade back.
#[test]
fn a_deleted_page_of_a_tagged_form_leaves_no_trace_through_tags_or_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Tagged.pdf", &tagged_form());
    let removed = remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(pdftk_fields(&path), owned(&[("grade", "Ada-91")]));
    let file = whole_file(&path);
    for trace in ["Cy-77", "Cy-essay", "grade2"] {
        assert!(!file.contains(trace), "{trace} is still in the saved file");
    }
    assert!(file.contains("Ada-91"));

    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1), owned(&[("grade2", "Cy-77")]));
    save(&handle, &path);
    assert_eq!(
        pdftk_fields(&path),
        owned(&[("grade", "Ada-91"), ("grade2", "Cy-77")])
    );
}

/// A file an earlier Cove saved after taking an added student's page back
/// out: the form still lists that student's field, its widget leading to
/// the page no longer in the document. Exporting, or saving after a page
/// is removed, leaves it out.
fn older_file_with_leftovers() -> Vec<u8> {
    common::assemble_pdf(&[
        // 1
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 9 0 R] /Count 2 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Ada) Tj ET\n"),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (Ada-91) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        // 7: the removed student's grade, left behind
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade_2) /V (Bo-84) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        // 8: the removed student's page, in no page list
        b"<< /Type /Page /MediaBox [0 0 612 792] /Contents 10 0 R /Annots [7 0 R] >>".to_vec(),
        // 9: a blank second page still in the document
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
        // 10
        common::stream_object("", b"BT /F1 24 Tf 72 700 Td (Bo-essay) Tj ET\n"),
    ])
}

#[test]
fn an_older_file_with_a_removed_students_grade_left_behind_is_cleaned() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Older.pdf", &older_file_with_leftovers());
    // Exported as it is.
    let exported = dir.path().join("Exported.pdf");
    let target = exported.clone();
    flatten(block_on(handle.export(
        prev_pdf::engine::ExportOptions::default(),
        Box::new(move |bytes| std::fs::write(&target, bytes).map_err(|error| error.to_string())),
    )))
    .unwrap();
    assert_eq!(pdftk_fields(&exported), owned(&[("grade", "Ada-91")]));
    let file = whole_file(&exported);
    for trace in ["Bo-84", "Bo-essay", "grade_2"] {
        assert!(
            !file.contains(trace),
            "{trace} is still in the exported file"
        );
    }
    // Saved after the blank page is deleted.
    remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(pdftk_fields(&path), owned(&[("grade", "Ada-91")]));
    let file = whole_file(&path);
    for trace in ["Bo-84", "Bo-essay", "grade_2"] {
        assert!(!file.contains(trace), "{trace} is still in the saved file");
    }
}

/// Saving after a page is removed keeps every other object's number, so
/// a grade typed before the save is still the one changed after it (an
/// undo of that typing names the field by number).
#[test]
fn a_save_after_a_removal_keeps_the_fields_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Ada", "Ada-91", false));
    insert(&handle, 1, graded("Bo", "Bo-84", false));
    insert(&handle, 2, graded("Cy", "Cy-77", false));
    let fields = |page| {
        flatten(block_on(handle.markup(page)))
            .unwrap()
            .fields
            .into_iter()
            .map(|field| (field.id, field.name))
            .collect::<Vec<_>>()
    };
    let (ada, cy) = (fields(0), fields(2));
    remove(&handle, vec![1]);
    save(&handle, &path);
    assert_eq!(fields(0), ada, "Ada's grade keeps its number");
    assert_eq!(fields(1), cy, "Cy's grade keeps its number");
    flatten(block_on(handle.edit(
        1,
        Edit::SetField {
            id: cy[0].0,
            value: "Cy-80".into(),
        },
    )))
    .unwrap();
    assert_eq!(cove_fields(&handle, 1), owned(&[("grade_3", "Cy-80")]));
    assert_eq!(cove_fields(&handle, 0), owned(&[("grade", "Ada-91")]));
}

/// Export after a removal leaves the removed grade out and does not stop
/// undo bringing the page back.
#[test]
fn export_after_a_removal_leaves_it_out_and_undo_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _path) = open(&dir, "Ada.pdf", &graded("Ada", "Ada-91", false));
    insert(&handle, 1, graded("Bo", "Bo-84", false));
    let removed = remove(&handle, vec![1]);
    let exported = dir.path().join("Exported.pdf");
    let target = exported.clone();
    flatten(block_on(handle.export(
        prev_pdf::engine::ExportOptions::default(),
        Box::new(move |bytes| std::fs::write(&target, bytes).map_err(|error| error.to_string())),
    )))
    .unwrap();
    assert!(!whole_file(&exported).contains("Bo-84"));
    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1), owned(&[("grade_2", "Bo-84")]));
}

/// A form with a password: after a page goes and the form is saved, the
/// file still asks for the same password, and has no trace of the page.
#[test]
fn a_protected_form_stays_protected_and_clean() {
    let dir = tempfile::tempdir().unwrap();
    let plain = dir.path().join("plain.pdf");
    std::fs::write(&plain, two_page_form()).unwrap();
    let path = dir.path().join("Locked.pdf");
    let status = Command::new("qpdf")
        .args(["--encrypt", "pw", "owner", "256", "--"])
        .arg(&plain)
        .arg(&path)
        .status()
        .expect("run qpdf");
    assert!(status.success());
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::NeedsPassword
    ));
    assert!(
        flatten(block_on(handle.authenticate("pw".into())))
            .unwrap()
            .is_some()
    );
    let removed = remove(&handle, vec![1]);
    save(&handle, &path);
    let read = |password: &str| {
        Command::new("qpdf")
            .arg(format!("--password={password}"))
            .args(["--decrypt", "--qdf", "--object-streams=disable"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run qpdf")
    };
    assert!(
        !read("wrong").status.success(),
        "the file still needs its password"
    );
    let opened = read("pw");
    assert!(opened.status.success());
    let text = String::from_utf8_lossy(&opened.stdout);
    assert!(!text.contains("Total-4242"));
    assert!(text.contains("Ada Lovelace"));
    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1).len(), 2);
}
