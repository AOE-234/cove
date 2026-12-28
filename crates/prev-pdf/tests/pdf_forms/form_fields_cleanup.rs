//! Removed or undone student pages leave no trace of their form
//! fields or grades in the saved or exported file, while kept pages keep
//! their grades and redo brings removed pages back with theirs.

use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    cove_fields, edit_doc, graded_form, insert_doc, open_handle, owned_pairs, page_edit,
    pdftk_fields, qpdf_whole_file, save_handle, set_field,
};

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::engine::{Engine, ExportOptions, RemovedPage};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, PageEdit, PageOutcome, flatten};

fn remove(handle: &DocumentHandle, pages: Vec<usize>) -> Vec<(usize, RemovedPage)> {
    match page_edit(handle, PageEdit::Remove(pages)).outcome {
        PageOutcome::Removed(removed) => removed,
        other => panic!("pages were not removed: {other:?}"),
    }
}

fn export_to(handle: &DocumentHandle, target: &Path) {
    let dest = target.to_owned();
    flatten(block_on(handle.export(
        ExportOptions::default(),
        Box::new(move |bytes| std::fs::write(&dest, bytes).map_err(|error| error.to_string())),
    )))
    .unwrap();
}

/// Two pages: `name` shown on both pages (one widget each) plus a calculated
/// `total` on page 2 only, listed in `/CO`.
fn two_page_form() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] /CO [9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Form) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /FT /Tx /T (name) /V (Ada Lovelace) /Kids [7 0 R 10 0 R] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 6 0 R /Rect [72 600 300 630] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [10 0 R 9 0 R] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (total) /V (Total-4242) \
/Rect [72 500 300 530] /DA (/Helv 12 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Parent 6 0 R /Rect [72 600 300 630] \
/DA (/Helv 12 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
    ])
}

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

fn assert_no_traces(path: &Path, traces: &[&str]) -> String {
    let file = qpdf_whole_file(path);
    for trace in traces {
        assert!(
            !file.contains(trace),
            "{trace} is still in {}",
            path.display()
        );
    }
    file
}

#[test]
fn an_added_student_undone_leaves_no_trace_and_redo_brings_the_grade_back() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "Ada-91", false));
    insert_doc(&handle, 1, graded_form("Bo", "Bo-84", false));
    set_field(&handle, 1, "grade_2", "Bo-86");
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("grade_2", "Bo-86")])
    );

    let removed = remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("grade", "Ada-91")])
    );
    let file = assert_no_traces(&path, &["Bo-84", "Bo-86", "grade_2", "(Bo)"]);
    assert!(file.contains("Ada-91"));

    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 0), owned_pairs(&[("grade", "Ada-91")]));
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("grade_2", "Bo-86")])
    );
    save_handle(&handle, &path);
    assert_eq!(page_count(&path), 2);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("grade", "Ada-91"), ("grade_2", "Bo-86")])
    );
}

#[test]
fn a_saved_student_page_deleted_leaves_no_earlier_copy_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "Ada-91", true));
    insert_doc(&handle, 1, graded_form("Bo", "Bo-84", true));
    save_handle(&handle, &path);
    assert!(qpdf_whole_file(&path).contains("Bo-84"));
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("page1.grade", "Ada-91"), ("page1_2.grade", "Bo-84")])
    );

    let removed = remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("page1.grade", "Ada-91")])
    );
    assert_no_traces(&path, &["Bo-84", "page1_2", "(Bo)"]);

    page_edit(&handle, PageEdit::Restore(removed));
    save_handle(&handle, &path);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("page1.grade", "Ada-91"), ("page1_2.grade", "Bo-84")])
    );
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("page1_2.grade", "Bo-84")])
    );
}

#[test]
fn find_updates_both_pages_of_a_shared_answer() {
    use futures::StreamExt;
    use prev_pdf::worker::{SearchEvent, Ticket};
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "shared.pdf", &two_page_form());
    let pages = |word: &str| {
        let events = block_on(
            handle
                .search(word.into(), Ticket::new())
                .collect::<Vec<_>>(),
        );
        assert!(matches!(events.last(), Some(SearchEvent::Finished)));
        events
            .into_iter()
            .filter_map(|event| match event {
                SearchEvent::Matches { page, .. } => Some(page),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    set_field(&handle, 0, "name", "Zebra");
    assert_eq!(pages("Zebra"), [0, 1]);
    set_field(&handle, 1, "name", "Gazelle");
    assert!(pages("Zebra").is_empty());
    assert_eq!(pages("Gazelle"), [0, 1]);
}

#[test]
fn a_field_also_on_a_kept_page_stays_and_one_only_on_the_deleted_page_goes() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Form.pdf", &two_page_form());
    let removed = remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("name", "Ada Lovelace")])
    );
    assert_eq!(
        cove_fields(&handle, 0),
        owned_pairs(&[("name", "Ada Lovelace")])
    );
    let file = assert_no_traces(&path, &["Total-4242"]);
    assert!(!lists_a_calculation(&file));

    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1).len(), 2);
    save_handle(&handle, &path);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("name", "Ada Lovelace"), ("total", "Total-4242")])
    );
    assert!(lists_a_calculation(&qpdf_whole_file(&path)));
}

fn tagged_form() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> \
/StructTreeRoot 11 0 R /MarkInfo << /Marked true >> /Outlines 13 0 R >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] /StructParents 0 >>"
            .to_vec(),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Ada) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (Ada-91) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /StructParent 1 >>"
            .to_vec(),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Cy-essay) Tj ET\n"),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 7 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [9 0 R] /StructParents 2 >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade2) /V (Cy-77) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 /StructParent 3 >>"
            .to_vec(),
        b"<< /Type /StructElem /S /Form /P 12 0 R /Pg 8 0 R /K << /Type /OBJR /Obj 9 0 R /Pg 8 0 R >> >>"
            .to_vec(),
        b"<< /Type /StructTreeRoot /K [12 0 R] /ParentTree << /Nums [1 [12 0 R] 3 10 0 R] >> /ParentTreeNextKey 4 >>"
            .to_vec(),
        b"<< /Type /StructElem /S /Document /P 11 0 R /K [10 0 R] >>".to_vec(),
        b"<< /Type /Outlines /First 14 0 R /Last 14 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Cy) /Parent 13 0 R /Dest [8 0 R /Fit] >>".to_vec(),
    ])
}

#[test]
fn a_deleted_page_of_a_tagged_form_leaves_no_trace_through_tags_or_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Tagged.pdf", &tagged_form());
    let removed = remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(page_count(&path), 1);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("grade", "Ada-91")])
    );
    let file = assert_no_traces(&path, &["Cy-77", "Cy-essay", "grade2"]);
    assert!(file.contains("Ada-91"));

    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1), owned_pairs(&[("grade2", "Cy-77")]));
    save_handle(&handle, &path);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("grade", "Ada-91"), ("grade2", "Cy-77")])
    );
}

fn older_file_with_leftovers() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 9 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Ada) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (Ada-91) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade_2) /V (Bo-84) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Page /MediaBox [0 0 612 792] /Contents 10 0 R /Annots [7 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> >>".to_vec(),
        stream_object("", b"BT /F1 24 Tf 72 700 Td (Bo-essay) Tj ET\n"),
    ])
}

#[test]
fn an_older_file_with_a_removed_students_grade_left_behind_is_cleaned() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Older.pdf", &older_file_with_leftovers());
    let exported = dir.path().join("Exported.pdf");
    export_to(&handle, &exported);
    assert_eq!(
        pdftk_fields(&exported, false),
        owned_pairs(&[("grade", "Ada-91")])
    );
    assert_no_traces(&exported, &["Bo-84", "Bo-essay", "grade_2"]);

    remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(
        pdftk_fields(&path, false),
        owned_pairs(&[("grade", "Ada-91")])
    );
    assert_no_traces(&path, &["Bo-84", "Bo-essay", "grade_2"]);
}

#[test]
fn a_save_after_a_removal_keeps_the_fields_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "Ada-91", false));
    insert_doc(&handle, 1, graded_form("Bo", "Bo-84", false));
    insert_doc(&handle, 2, graded_form("Cy", "Cy-77", false));
    let field_ids = |page| {
        flatten(block_on(handle.markup(page)))
            .unwrap()
            .fields
            .into_iter()
            .map(|field| (field.id, field.name))
            .collect::<Vec<_>>()
    };
    let (ada, cy) = (field_ids(0), field_ids(2));
    remove(&handle, vec![1]);
    save_handle(&handle, &path);
    assert_eq!(field_ids(0), ada);
    assert_eq!(field_ids(1), cy);
    edit_doc(
        &handle,
        1,
        Edit::SetField {
            id: cy[0].0,
            value: "Cy-80".into(),
        },
    );
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("grade_3", "Cy-80")])
    );
    assert_eq!(cove_fields(&handle, 0), owned_pairs(&[("grade", "Ada-91")]));
}

#[test]
fn export_after_a_removal_leaves_it_out_and_undo_still_works() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, _) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "Ada-91", false));
    insert_doc(&handle, 1, graded_form("Bo", "Bo-84", false));
    let removed = remove(&handle, vec![1]);
    let exported = dir.path().join("Exported.pdf");
    export_to(&handle, &exported);
    assert!(!qpdf_whole_file(&exported).contains("Bo-84"));
    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("grade_2", "Bo-84")])
    );
}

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
    save_handle(&handle, &path);
    let read = |password: &str| {
        Command::new("qpdf")
            .arg(format!("--password={password}"))
            .args(["--decrypt", "--qdf", "--object-streams=disable"])
            .arg(&path)
            .arg("-")
            .output()
            .expect("run qpdf")
    };
    assert!(!read("wrong").status.success());
    let opened = read("pw");
    assert!(opened.status.success());
    let text = String::from_utf8_lossy(&opened.stdout);
    assert!(!text.contains("Total-4242"));
    assert!(text.contains("Ada Lovelace"));
    page_edit(&handle, PageEdit::Restore(removed));
    assert_eq!(cove_fields(&handle, 1).len(), 2);
    save_handle(&handle, &path);
    assert!(!read("wrong").status.success());
    let restored = read("pw");
    assert!(restored.status.success());
    let text = String::from_utf8_lossy(&restored.stdout);
    assert!(text.contains("Total-4242") && text.contains("Ada Lovelace"));
    let mut reopened = MupdfEngine.open(&path).unwrap();
    assert!(reopened.needs_password() && reopened.authenticate("pw"));
    assert_eq!(reopened.fields(1).unwrap().len(), 2);
}
