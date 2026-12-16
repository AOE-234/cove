//! PDF `null` entries in dictionaries and arrays (`/Fields`,
//! `/Kids`, `/CO`, `/OpenAction`, `/Outlines`, `/StructTreeRoot`, `/Annots`)
//! survive page removal, save, undo/redo, and re-insertion without shifting
//! slots or losing grades.

use crate::common::{assemble_pdf, assemble_pdf_with_trailer, stream_object};
use crate::harness::{
    self, edit_doc, open_handle, page_edit, qpdf_check, qpdf_whole_file, save_handle, set_field,
};

use std::path::Path;
use std::sync::Arc;

use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::annotation::{Annotation, Kind, new_id};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, PageOutcome, RemovalToken, flatten};

#[cfg(test)]
#[path = "../../../test_rng.rs"]
mod random;

fn form_with_links(fields: &str, kids: Option<&str>, linked: bool) -> Vec<u8> {
    let links = if linked {
        "/Outlines 10 0 R /StructTreeRoot 12 0 R"
    } else {
        ""
    };
    let grade = match kids {
        None => "/FT /Tx /T (grade) /V (Ada 91)".to_owned(),
        Some(_) => "/Parent 9 0 R".to_owned(),
    };
    let mut objects: Vec<Vec<u8>> = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R {links} /AcroForm << /Fields {fields} \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 6 0 R >> >> >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
/Resources << /Font << /F1 6 0 R >> >> /Annots [8 0 R] >>"
            .to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 720 Td (Essay) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Widget {grade} /Rect [400 700 520 730] \
/DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
        )
        .into_bytes(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (comment) /V (Good) \
/Rect [72 600 520 640] /DA (/Helv 12 Tf 0 g) /P 4 0 R /F 4 >>"
            .to_vec(),
        match kids {
            None => b"<< >>".to_vec(),
            Some(kids) => format!("<< /FT /Tx /T (grade) /V (Ada 91) /Kids {kids} >>").into_bytes(),
        },
    ];
    if linked {
        objects.extend([
            b"<< /Type /Outlines /First 11 0 R /Last 11 0 R /Count 1 >>".to_vec(),
            b"<< /Parent 10 0 R /Title (Essay) /Dest [3 0 R /Fit] >>".to_vec(),
            b"<< /Type /StructTreeRoot /K [13 0 R] >>".to_vec(),
            b"<< /Type /StructElem /S /P /P 12 0 R /Pg 3 0 R /K 0 >>".to_vec(),
        ]);
    }
    assemble_pdf(&objects)
}

fn save_checked(handle: &DocumentHandle, path: &Path) -> PdfDocument {
    save_handle(handle, path);
    qpdf_check(path);
    PdfDocument::open(path.to_str().unwrap()).unwrap()
}

fn array_refs(list: PdfObject) -> Vec<i32> {
    assert!(list.is_array().unwrap());
    (0..list.len().unwrap())
        .map(|at| {
            list.get_array(at as i32)
                .unwrap()
                .map_or(0, |item| item.as_indirect().unwrap())
        })
        .collect()
}

fn owner_list(document: &PdfDocument, owner: Option<i32>, key: &str) -> Vec<i32> {
    let owner = match owner {
        Some(number) => document.new_indirect(number, 0).unwrap(),
        None => document
            .catalog()
            .unwrap()
            .get_dict("AcroForm")
            .unwrap()
            .unwrap(),
    };
    array_refs(owner.get_dict(key).unwrap().unwrap())
}

fn remove_pages(handle: &DocumentHandle, pages: &[usize]) -> PageEdit {
    let PageOutcome::Removed(tokens) = page_edit(handle, PageEdit::Remove(pages.to_vec())).outcome
    else {
        panic!("no removal tokens");
    };
    PageEdit::Restore(tokens)
}

#[test]
fn a_removed_page_comes_back_with_its_field_where_a_list_holds_a_null() {
    for (case, fields, kids, expected_fields, expected_kids) in [
        (
            "null between fields",
            "[7 0 R null 8 0 R]",
            None,
            vec![7, 0, 8],
            None,
        ),
        (
            "trailing null in fields",
            "[8 0 R 7 0 R null]",
            None,
            vec![8, 7, 0],
            None,
        ),
        (
            "null in widget list",
            "[9 0 R 8 0 R]",
            Some("[7 0 R null]"),
            vec![9, 8],
            Some(vec![7, 0]),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "Ada.pdf", &form_with_links(fields, kids, false));
        let restore = remove_pages(&handle, &[0]);
        let restored = page_edit(&handle, restore);
        assert_eq!(restored.info.page_sizes.len(), 2, "{case}");
        let document = save_checked(&handle, &path);
        assert_eq!(
            owner_list(&document, None, "Fields"),
            expected_fields,
            "{case}"
        );
        if let Some(expected_kids) = expected_kids {
            assert_eq!(
                owner_list(&document, Some(9), "Kids"),
                expected_kids,
                "{case}"
            );
        }
        let reopened = MupdfEngine.open(&path).unwrap();
        let grades = reopened.fields(0).unwrap();
        assert!(
            grades
                .iter()
                .any(|field| field.name == "grade" && field.value == "Ada 91"),
            "{case}: {grades:?}"
        );
    }
}

#[test]
fn property_p2_null_widgets_survive_save_note_and_page_undo() {
    let mut rng = random::Rng::new(0xc06e_0002);
    for round in 0..6 {
        let dir = tempfile::tempdir().unwrap();
        let kids = ["[7 0 R null]", "[null 7 0 R]", "[null 7 0 R null]"][rng.usize(3)];
        let (handle, _, path) = open_handle(
            &dir,
            "essay.pdf",
            &form_with_links("[9 0 R 8 0 R]", Some(kids), round % 2 == 0),
        );
        let value = format!("Grade {}", rng.usize(101));
        set_field(&handle, 0, "grade", &value);
        let restore = remove_pages(&handle, &[0]);
        let after_remove = save_checked(&handle, &path);
        assert_eq!(owner_list(&after_remove, None, "Fields"), [8]);
        drop(after_remove);

        let note = harness::note(&format!("after save {round}"), 400.0);
        edit_doc(&handle, 0, Edit::Add(note.clone(), None));
        page_edit(&handle, restore);
        let reader = save_checked(&handle, &path);
        for index in 0..2 {
            assert!(
                reader
                    .load_page(index)
                    .unwrap()
                    .text(Default::default())
                    .unwrap()
                    .contains("Essay")
            );
        }
        let field = reader.new_indirect(9, 0).unwrap();
        assert_eq!(
            field.get_dict("V").unwrap().unwrap().as_string().unwrap(),
            value
        );
        let expected_kids: Vec<i32> = kids
            .trim_matches(['[', ']'])
            .split_whitespace()
            .filter(|t| *t != "0" && *t != "R")
            .map(|t| if t == "null" { 0 } else { t.parse().unwrap() })
            .collect();
        assert_eq!(owner_list(&reader, Some(9), "Kids"), expected_kids);
        let reopened = MupdfEngine.open(&path).unwrap();
        assert_eq!(reopened.fields(0).unwrap()[0].value, value);
        assert!(
            reopened
                .annotations(1)
                .unwrap()
                .iter()
                .any(|a| a.contents == note.contents)
        );
    }
}

/// Three-page notebook laced with `null` dictionary/array entries and dangling
/// object references (objects 96..=99 never written).
fn null_notebook() -> Vec<u8> {
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 12 0 R \
/OpenAction [3 0 R /XYZ null null null] /Metadata null /PageMode null \
/StructTreeRoot 15 0 R /MarkInfo << /Marked true /Suspects null >> \
/Names << /Dests 17 0 R >> \
/AcroForm << /Fields [8 0 R null 98 0 R] /DA (/Helv 12 Tf 0 g) \
/DR << /Font << /Helv 7 0 R /Gone null >> >> /NeedAppearances null >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
/Resources << /Font << /F1 7 0 R /F9 null >> /XObject null /ProcSet [/PDF null /Text] >> \
/Annots [8 0 R null 10 0 R 99 0 R] /StructParents 0 /Thumb null /Group null >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 9 0 R \
/Resources << /Font << /F1 7 0 R >> /Shading null >> /Annots [11 0 R] /Thumb 97 0 R >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 16 0 R \
/Resources << /Font << /F1 7 0 R >> >> /Annots null >>"
            .to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-one) Tj ET\n"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V () /TU null /AA null \
/MK << /BG null /BC [0 0 0] >> /Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-two) Tj ET\n"),
        b"<< /Type /Annot /Subtype /Link /Rect [72 600 300 620] /Border [0 0 0] /OC null \
/A << /S /URI /URI (https://example.invalid/Kept-link-L) /Next null >> >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Text /Rect [500 700 520 720] /NM (note-with-nulls) \
/Contents (Note-with-nulls-N) /T (Teacher) /C [1 0.8 0] /Popup null /RC null /IRT 96 0 R \
/P 4 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Outlines /First 13 0 R /Last 14 0 R /Count 2 >>".to_vec(),
        b"<< /Title (Outline-Part-A) /Parent 12 0 R /Next 14 0 R \
/Dest [4 0 R /XYZ null 500 null] /C null >>"
            .to_vec(),
        b"<< /Title (Outline-Part-B) /Parent 12 0 R /Prev 13 0 R /Dest [5 0 R /Fit] /SE null >>"
            .to_vec(),
        b"<< /Type /StructTreeRoot /K [null 19 0 R 97 0 R] /ParentTree null /IDTree 96 0 R \
/RoleMap << /Heading null >> >>"
            .to_vec(),
        stream_object("", b"BT /F1 20 Tf 72 720 Td (Notebook-page-three) Tj ET\n"),
        b"<< /Names [(chapter-1) [3 0 R /XYZ null null null]] >>".to_vec(),
        b"<< /Title (Lab-notebook-title) /Producer null /Author (Notebook-author) >>".to_vec(),
        b"<< /Type /StructElem /S /Document /P 15 0 R /Pg 3 0 R /K [0 null] /Alt null \
/T (Tagged-doc-T) >>"
            .to_vec(),
    ];
    assemble_pdf_with_trailer(&objects, "/Info 18 0 R")
}

#[test]
fn a_notebook_full_of_nulls_saves_after_every_change_and_keeps_everything() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Lab notebook.pdf", &null_notebook());

    let mut typed = Annotation::new(new_id(), Kind::FreeText, Rect::new(400., 640., 540., 670.));
    typed.contents = "Typed-88-of-100".into();
    edit_doc(&handle, 0, Edit::Add(typed.clone(), None));
    save_checked(&handle, &path);

    set_field(&handle, 0, "grade", "Form-B-plus");
    save_checked(&handle, &path);

    page_edit(
        &handle,
        PageEdit::Rotate {
            pages: vec![2],
            quarter_turns: 1,
        },
    );
    save_checked(&handle, &path);

    let notes_on = |page| -> Vec<String> {
        flatten(block_on(handle.markup(page)))
            .unwrap()
            .annotations
            .into_iter()
            .filter(|a| a.kind == Kind::Note)
            .map(|a| a.contents)
            .collect()
    };

    let token = RemovalToken::default();
    edit_doc(
        &handle,
        1,
        Edit::RemoveForUndo("note-with-nulls".into(), token.clone()),
    );
    assert!(notes_on(1).is_empty());
    save_checked(&handle, &path);
    assert!(!qpdf_whole_file(&path).contains("Note-with-nulls-N"));

    edit_doc(&handle, 1, Edit::RestoreAfterRemoval(token));
    assert_eq!(notes_on(1), ["Note-with-nulls-N"]);
    save_checked(&handle, &path);
    assert!(qpdf_whole_file(&path).contains("Note-with-nulls-N"));

    let restore = remove_pages(&handle, &[1]);
    save_checked(&handle, &path);
    assert!(!qpdf_whole_file(&path).contains("Notebook-page-two"));
    page_edit(&handle, restore);
    assert_eq!(notes_on(1), ["Note-with-nulls-N"]);
    save_checked(&handle, &path);

    page_edit(
        &handle,
        PageEdit::Insert {
            at: 3,
            bytes: Arc::new(null_notebook()),
        },
    );
    save_checked(&handle, &path);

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
            .any(|a| a.id == typed.id && a.contents == "Typed-88-of-100")
    );
    assert!(
        document
            .fields(0)
            .unwrap()
            .iter()
            .any(|f| f.name == "grade" && f.value == "Form-B-plus")
    );
    let reopened_notes: Vec<String> = document
        .annotations(1)
        .unwrap()
        .into_iter()
        .filter(|a| a.kind == Kind::Note)
        .map(|a| a.contents)
        .collect();
    assert_eq!(reopened_notes, ["Note-with-nulls-N"]);
    let titles: Vec<String> = document
        .outline()
        .unwrap()
        .into_iter()
        .map(|i| i.title)
        .collect();
    assert_eq!(titles, ["Outline-Part-A", "Outline-Part-B"]);
    assert_eq!(document.metadata().title, "Lab-notebook-title");

    let file = qpdf_whole_file(&path);
    for kept in [
        "Notebook-page-one",
        "Notebook-page-two",
        "Notebook-page-three",
        "Kept-link-L",
        "Tagged-doc-T",
        "Notebook-author",
        "chapter-1",
    ] {
        assert!(file.contains(kept), "{kept} missing");
    }

    // Null slots inside `/OpenAction` and outline `/Dest` arrays stay in position.
    let raw = PdfDocument::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    let catalog = raw.catalog().unwrap();
    let items = |array: &PdfObject| -> Vec<Option<String>> {
        (0..array.len().unwrap() as i32)
            .map(|i| array.get_array(i).unwrap().map(|item| item.to_string()))
            .collect()
    };
    let open_action = items(&catalog.get_dict("OpenAction").unwrap().unwrap());
    assert_eq!(open_action.len(), 5);
    assert_eq!(open_action[1].as_deref(), Some("/XYZ"));
    assert_eq!(&open_action[2..], [None, None, None]);
    let first = catalog
        .get_dict("Outlines")
        .unwrap()
        .unwrap()
        .get_dict("First")
        .unwrap()
        .unwrap();
    let dest = items(&first.get_dict("Dest").unwrap().unwrap());
    assert_eq!(dest.len(), 5);
    assert_eq!(dest[1].as_deref(), Some("/XYZ"));
    assert_eq!(dest[2], None);
    assert_eq!(dest[3].as_deref(), Some("500"));
    assert_eq!(dest[4], None);
}

fn cycle_fixture(nested: bool) -> Vec<u8> {
    let (fields, order) = if nested {
        ("[null 13 0 R null null]", "[null 14 0 R null 15 0 R null]")
    } else {
        (
            "[null 8 0 R null 9 0 R null null 12 0 R 10 0 R null 11 0 R null]",
            "[null 10 0 R null 8 0 R null 12 0 R 9 0 R null 11 0 R null]",
        )
    };
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields {fields} /CO {order} /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> >> >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>".to_vec(),
    ];
    for page in 0..4 {
        let annots = if page == 0 && !nested {
            "8 0 R 12 0 R".to_owned()
        } else {
            format!("{} 0 R", page + 8)
        };
        objects.push(
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [{annots}] >>")
                .into_bytes(),
        );
    }
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    for field in 0..5 {
        let page = if field == 4 { 0 } else { field };
        let owner = if nested {
            format!("/Parent {} 0 R", if page % 2 == 0 { 14 } else { 15 })
        } else {
            format!("/FT /Tx /T (grade{field}) /V (value{field})")
        };
        objects.push(
            format!(
                "<< /Type /Annot /Subtype /Widget {owner} /Rect [72 {} 300 {}] /DA (/Helv 12 Tf 0 g) /P {} 0 R /F 4 >>",
                700 - field * 30,
                724 - field * 30,
                page + 3
            )
            .into_bytes(),
        );
    }
    if nested {
        objects.extend([
            b"<< /T (student) /Kids [null 14 0 R null null 15 0 R null] >>".to_vec(),
            b"<< /Parent 13 0 R /FT /Tx /T (grade) /V (91) /Kids [null 8 0 R null 10 0 R null] >>".to_vec(),
            b"<< /Parent 13 0 R /FT /Tx /T (comment) /V (Good) /Kids [null 9 0 R null 11 0 R null] >>".to_vec(),
        ]);
    }
    assemble_pdf(&objects)
}

fn check_cycle_values(path: &Path, nested: bool, live_pages: &[usize], edited: bool) {
    let document = MupdfEngine.open(path).unwrap();
    assert_eq!(document.page_count().unwrap(), live_pages.len());
    for (at, original) in live_pages.iter().copied().enumerate() {
        let mut actual: Vec<_> = document
            .fields(at)
            .unwrap()
            .into_iter()
            .map(|f| (f.name, f.value))
            .collect();
        actual.sort();
        let mut expected = if nested {
            if original % 2 == 0 {
                vec![(
                    "student.grade".into(),
                    if edited { "Ada 97" } else { "91" }.into(),
                )]
            } else {
                vec![("student.comment".into(), "Good".into())]
            }
        } else {
            let mut values = vec![(
                format!("grade{original}"),
                if original == 0 && edited {
                    "Ada 97".into()
                } else {
                    format!("value{original}")
                },
            )];
            if original == 0 {
                values.push(("grade4".into(), "value4".into()));
            }
            values
        };
        expected.sort();
        assert_eq!(actual, expected, "field values on original page {original}");
    }
}

/// Flat and nested shared fields with interspersed `null` slots keep exact
/// `/Fields`, `/Kids`, and `/CO` calculation order across repeated saved undo/redo.
#[test]
fn null_slots_and_shared_fields_keep_order_and_co_across_saved_undo_redo() {
    // Flat with two fields on page 0.
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "flat.pdf", &cycle_fixture(false));
    let fields = [0, 8, 0, 9, 0, 0, 12, 10, 0, 11, 0];
    let order = [0, 10, 0, 8, 0, 12, 9, 0, 11, 0];
    for round in 0..3 {
        let restore = remove_pages(&handle, &[0, 2]);
        let document = save_checked(&handle, &path);
        for (key, before) in [("Fields", fields.as_slice()), ("CO", order.as_slice())] {
            let expected: Vec<_> = before
                .iter()
                .copied()
                .filter(|id| ![8, 10, 12].contains(id))
                .collect();
            assert_eq!(
                owner_list(&document, None, key),
                expected,
                "round {round}: {key}"
            );
        }
        drop(document);
        check_cycle_values(&path, false, &[1, 3], false);
        assert_eq!(page_edit(&handle, restore).info.page_sizes.len(), 4);
        let document = save_checked(&handle, &path);
        assert_eq!(owner_list(&document, None, "Fields"), fields);
        assert_eq!(owner_list(&document, None, "CO"), order);
        drop(document);
        check_cycle_values(&path, false, &[0, 1, 2, 3], round > 0);
        if round == 0 {
            edit_doc(
                &handle,
                0,
                Edit::SetField {
                    id: 8,
                    value: "Ada 97".into(),
                },
            );
            save_checked(&handle, &path);
            check_cycle_values(&path, false, &[0, 1, 2, 3], true);
        }
    }

    // Nested shared fields across pages.
    let (handle, _, path) = open_handle(&dir, "nested.pdf", &cycle_fixture(true));
    for pages in [vec![0], vec![0, 2], vec![1, 3], vec![0]] {
        let restore = remove_pages(&handle, &pages);
        let live: Vec<_> = (0..4).filter(|p| !pages.contains(p)).collect();
        let document = save_checked(&handle, &path);
        assert_eq!(owner_list(&document, None, "Fields"), [0, 13, 0, 0]);
        let gone: Vec<_> = [(14, [0, 2]), (15, [1, 3])]
            .into_iter()
            .filter(|(_, group)| group.iter().all(|p| pages.contains(p)))
            .map(|(id, _)| id)
            .collect();
        for (owner, key, original) in [
            (Some(13), "Kids", vec![0, 14, 0, 0, 15, 0]),
            (None, "CO", vec![0, 14, 0, 15, 0]),
        ] {
            let expected: Vec<_> = original
                .into_iter()
                .filter(|id| !gone.contains(id))
                .collect();
            assert_eq!(owner_list(&document, owner, key), expected);
        }
        for (owner, original) in [(14, vec![0, 8, 0, 10, 0]), (15, vec![0, 9, 0, 11, 0])] {
            if !gone.contains(&owner) {
                let expected: Vec<_> = original
                    .into_iter()
                    .filter(|id| *id == 0 || !pages.contains(&((*id - 8) as usize)))
                    .collect();
                assert_eq!(owner_list(&document, Some(owner), "Kids"), expected);
            }
        }
        drop(document);
        check_cycle_values(&path, true, &live, false);
        assert_eq!(page_edit(&handle, restore).info.page_sizes.len(), 4);
        let document = save_checked(&handle, &path);
        assert_eq!(owner_list(&document, None, "Fields"), [0, 13, 0, 0]);
        assert_eq!(owner_list(&document, None, "CO"), [0, 14, 0, 15, 0]);
        assert_eq!(
            owner_list(&document, Some(13), "Kids"),
            [0, 14, 0, 0, 15, 0]
        );
        assert_eq!(owner_list(&document, Some(14), "Kids"), [0, 8, 0, 10, 0]);
        assert_eq!(owner_list(&document, Some(15), "Kids"), [0, 9, 0, 11, 0]);
        drop(document);
        check_cycle_values(&path, true, &[0, 1, 2, 3], false);
    }
}
