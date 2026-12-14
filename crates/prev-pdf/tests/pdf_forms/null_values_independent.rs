//! Independent check of wish 192 (written by the reviewer in Sol's seat,
//! not the builder). A three-page lab notebook carries PDF `null` values
//! all over: in dictionaries (the catalog, a page's resources, a form
//! field, a note, a link's action, the tags, the document information)
//! and in arrays (destinations `[page /XYZ null null null]`, a page's
//! annotation list, the form's field list, the tags' kids), plus
//! references to objects the file never had, which a whole-file save
//! writes as `null`. A grading session then makes one change after
//! another, each saved: a typed grade, a form grade, a page turn, a note
//! deleted and brought back across saves, a page removed and brought back
//! across saves, and the notebook's own pages added at the end. Every save
//! must work and give a sound file (qpdf), and the last file must hold
//! every edit and everything the notebook had, with the `null`s inside
//! arrays kept in their places (a destination's `null` means "keep the
//! current zoom", so dropping one would move the others).

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{
    DocumentHandle, Edit, Opened, PageEdit, PageOutcome, RemovalToken, flatten,
};

/// The notebook. Objects 96 to 99 are referred to but never written.
fn notebook() -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        // 1: catalog
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 12 0 R \
/OpenAction [3 0 R /XYZ null null null] /Metadata null /PageMode null \
/StructTreeRoot 15 0 R /MarkInfo << /Marked true /Suspects null >> \
/Names << /Dests 17 0 R >> \
/AcroForm << /Fields [8 0 R null 98 0 R] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 7 0 R /Gone null >> >> /NeedAppearances null >> >>"
            .to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        // 3: page 1, with the grade box and a web link
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
/Resources << /Font << /F1 7 0 R /F9 null >> /XObject null /ProcSet [/PDF null /Text] >> \
/Annots [8 0 R null 10 0 R 99 0 R] /StructParents 0 /Thumb null /Group null >>"
            .to_vec(),
        // 4: page 2, with a note
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 9 0 R \
/Resources << /Font << /F1 7 0 R >> /Shading null >> /Annots [11 0 R] /Thumb 97 0 R >>"
            .to_vec(),
        // 5: page 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 16 0 R \
/Resources << /Font << /F1 7 0 R >> >> /Annots null >>"
            .to_vec(),
        // 6
        common::stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-one) Tj ET\n"),
        // 7
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 8: the grade box
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V () /TU null /AA null \
/MK << /BG null /BC [0 0 0] >> /Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) \
/P 3 0 R /F 4 >>"
            .to_vec(),
        // 9
        common::stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-two) Tj ET\n"),
        // 10: a web link
        b"<< /Type /Annot /Subtype /Link /Rect [72 600 300 620] /Border [0 0 0] /OC null \
/A << /S /URI /URI (https://example.invalid/Kept-link-L) /Next null >> >>"
            .to_vec(),
        // 11: a note with nulls of its own
        b"<< /Type /Annot /Subtype /Text /Rect [500 700 520 720] /NM (note-with-nulls) \
/Contents (Note-with-nulls-N) /T (Teacher) /C [1 0.8 0] /Popup null /RC null /IRT 96 0 R \
/P 4 0 R /F 4 >>"
            .to_vec(),
        // 12: outline
        b"<< /Type /Outlines /First 13 0 R /Last 14 0 R /Count 2 >>".to_vec(),
        // 13
        b"<< /Title (Outline-Part-A) /Parent 12 0 R /Next 14 0 R \
/Dest [4 0 R /XYZ null 500 null] /C null >>"
            .to_vec(),
        // 14
        b"<< /Title (Outline-Part-B) /Parent 12 0 R /Prev 13 0 R /Dest [5 0 R /Fit] /SE null >>"
            .to_vec(),
        // 15: tags
        b"<< /Type /StructTreeRoot /K [null 19 0 R 97 0 R] /ParentTree null /IDTree 96 0 R \
/RoleMap << /Heading null >> >>"
            .to_vec(),
        // 16
        common::stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-three) Tj ET\n"),
        // 17: named destinations
        b"<< /Names [(chapter-1) [3 0 R /XYZ null null null]] >>".to_vec(),
        // 18: document information
        b"<< /Title (Lab-notebook-title) /Producer null /Author (Notebook-author) >>".to_vec(),
        // 19: a tag
        b"<< /Type /StructElem /S /Document /P 15 0 R /Pg 3 0 R /K [0 null] /Alt null \
/T (Tagged-doc-T) >>"
            .to_vec(),
    ];
    common::assemble_pdf_with_trailer(&objects, "/Info 18 0 R")
}

fn open(dir: &tempfile::TempDir) -> (DocumentHandle, PathBuf) {
    let path = dir.path().join("Lab notebook.pdf");
    std::fs::write(&path, notebook()).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(_) => (handle, path),
        Opened::NeedsPassword => panic!("not encrypted"),
    }
}

/// Saves over the file as Cove does; the file written must be sound.
fn save(handle: &DocumentHandle, path: &Path, step: &str) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap_or_else(|error| panic!("save {step}: {error:?}"));
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        check.status.success(),
        "qpdf --check after save {step}: {}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}

/// The saved file as qpdf writes it with every stream uncompressed.
fn uncompressed(path: &Path) -> String {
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
    assert!(out.status.success(), "qpdf --qdf");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn edit(handle: &DocumentHandle, page: usize, change: Edit) {
    flatten(block_on(handle.edit(page, change))).unwrap();
}

fn pages(handle: &DocumentHandle, change: PageEdit) -> PageOutcome {
    flatten(block_on(handle.pages(change))).unwrap().outcome
}

fn notes_on(handle: &DocumentHandle, page: usize) -> Vec<String> {
    flatten(block_on(handle.markup(page)))
        .unwrap()
        .annotations
        .into_iter()
        .filter(|annot| annot.kind == Kind::Note)
        .map(|annot| annot.contents)
        .collect()
}

/// `array`'s items: `None` for each `null`, else the item as PDF text.
fn items(array: &PdfObject) -> Vec<Option<String>> {
    (0..array.len().unwrap() as i32)
        .map(|index| array.get_array(index).unwrap().map(|item| item.to_string()))
        .collect()
}

#[test]
fn a_notebook_full_of_nulls_saves_after_every_change_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir);

    // 1. A typed grade.
    let mut typed = Annotation::new(new_id(), Kind::FreeText, Rect::new(400., 640., 540., 670.));
    typed.contents = "Typed-88-of-100".into();
    edit(&handle, 0, Edit::Add(typed.clone(), None));
    save(&handle, &path, "1 (a typed grade)");

    // 2. A grade in the form's grade box.
    let id = flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == "grade")
        .expect("the grade box")
        .id;
    edit(
        &handle,
        0,
        Edit::SetField {
            id,
            value: "Form-B-plus".into(),
        },
    );
    save(&handle, &path, "2 (a form grade)");

    // 3. A page turn.
    pages(
        &handle,
        PageEdit::Rotate {
            pages: vec![2],
            quarter_turns: 1,
        },
    );
    save(&handle, &path, "3 (a page turn)");

    // 4. The note, whose own dictionary holds nulls, deleted as Cove does
    // (kept for undo) and saved: the save leaves it out of the file.
    let token = RemovalToken::default();
    edit(
        &handle,
        1,
        Edit::RemoveForUndo("note-with-nulls".into(), token.clone()),
    );
    assert!(notes_on(&handle, 1).is_empty());
    save(&handle, &path, "4 (the note deleted)");
    assert!(
        !uncompressed(&path).contains("Note-with-nulls-N"),
        "the deleted note is still in the file"
    );

    // 5. Undo after the save: the note comes back, in Cove and the file.
    edit(&handle, 1, Edit::RestoreAfterRemoval(token));
    assert_eq!(notes_on(&handle, 1), ["Note-with-nulls-N"]);
    save(&handle, &path, "5 (the note brought back)");
    assert!(uncompressed(&path).contains("Note-with-nulls-N"));

    // 6. Page 2 (with the note) removed and saved, then brought back and
    // saved.
    let PageOutcome::Removed(removed) = pages(&handle, PageEdit::Remove(vec![1])) else {
        panic!("removing a page gives it back for undo");
    };
    save(&handle, &path, "6 (page 2 removed)");
    assert!(!uncompressed(&path).contains("Notebook-page-two"));
    pages(&handle, PageEdit::Restore(removed));
    assert_eq!(notes_on(&handle, 1), ["Note-with-nulls-N"]);
    save(&handle, &path, "7 (page 2 brought back)");

    // 7. The notebook's own pages, nulls and all, added at the end.
    pages(
        &handle,
        PageEdit::Insert {
            at: 3,
            bytes: Arc::new(notebook()),
        },
    );
    save(&handle, &path, "8 (the notebook's pages added)");

    // The last file, read back by Cove.
    let document = MupdfEngine.open(&path).unwrap();
    assert_eq!(
        document.page_sizes().unwrap(),
        [
            Size::new(612., 792.),
            Size::new(612., 792.),
            Size::new(792., 612.),
            Size::new(612., 792.),
            Size::new(612., 792.),
            Size::new(612., 792.),
        ]
    );
    assert!(
        document
            .annotations(0)
            .unwrap()
            .iter()
            .any(|annot| annot.id == typed.id && annot.contents == "Typed-88-of-100"),
        "the typed grade"
    );
    assert!(
        document
            .fields(0)
            .unwrap()
            .iter()
            .any(|field| field.name == "grade" && field.value == "Form-B-plus"),
        "the form grade"
    );
    let notes: Vec<String> = document
        .annotations(1)
        .unwrap()
        .into_iter()
        .filter(|annot| annot.kind == Kind::Note)
        .map(|annot| annot.contents)
        .collect();
    assert_eq!(notes, ["Note-with-nulls-N"], "the note");
    let titles: Vec<String> = document
        .outline()
        .unwrap()
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert_eq!(titles, ["Outline-Part-A", "Outline-Part-B"]);
    assert_eq!(document.metadata().title, "Lab-notebook-title");
    let file = uncompressed(&path);
    for kept in [
        "Notebook-page-one",
        "Notebook-page-two",
        "Notebook-page-three",
        "Kept-link-L",
        "Tagged-doc-T",
        "Notebook-author",
        "chapter-1",
    ] {
        assert!(file.contains(kept), "{kept} is missing from the last file");
    }

    // The nulls inside arrays stay in their places.
    let raw = PdfDocument::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let catalog = raw.catalog().unwrap();
    let open_action = catalog.get_dict("OpenAction").unwrap().expect("OpenAction");
    let open_action = items(&open_action);
    assert_eq!(open_action.len(), 5, "OpenAction: {open_action:?}");
    assert_eq!(open_action[1].as_deref(), Some("/XYZ"));
    assert_eq!(&open_action[2..], [None, None, None], "OpenAction");
    let first = catalog
        .get_dict("Outlines")
        .unwrap()
        .unwrap()
        .get_dict("First")
        .unwrap()
        .unwrap();
    let dest = items(
        &first
            .get_dict("Dest")
            .unwrap()
            .expect("Part A's destination"),
    );
    assert_eq!(dest.len(), 5, "Part A: {dest:?}");
    assert_eq!(dest[1].as_deref(), Some("/XYZ"));
    assert_eq!(dest[2], None, "Part A");
    assert_eq!(dest[3].as_deref(), Some("500"), "Part A");
    assert_eq!(dest[4], None, "Part A");
}
