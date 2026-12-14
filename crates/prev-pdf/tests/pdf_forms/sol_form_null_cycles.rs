//! Independent Council regression for wish 196: inspect saved field trees,
//! calculation order, page membership and values after removal/undo/redo.
use crate::common;

use std::{path::Path, process::Command, sync::Arc};

use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::{
    engine::Engine,
    mupdf_engine::MupdfEngine,
    worker::{DocumentHandle, Edit, Opened, PageEdit, PageOutcome, flatten},
};

fn fixture(nested: bool) -> Vec<u8> {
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
        objects.push(format!("<< /Type /Annot /Subtype /Widget {owner} /Rect [72 {} 300 {}] /DA (/Helv 12 Tf 0 g) /P {} 0 R /F 4 >>", 700 - field * 30, 724 - field * 30, page + 3).into_bytes());
    }
    if nested {
        objects.extend([
            b"<< /T (student) /Kids [null 14 0 R null null 15 0 R null] >>".to_vec(),
            b"<< /Parent 13 0 R /FT /Tx /T (grade) /V (91) /Kids [null 8 0 R null 10 0 R null] >>".to_vec(),
            b"<< /Parent 13 0 R /FT /Tx /T (comment) /V (Good) /Kids [null 9 0 R null 11 0 R null] >>".to_vec(),
        ]);
    }
    common::assemble_pdf(&objects)
}

fn array(list: PdfObject) -> Vec<i32> {
    assert!(list.is_array().unwrap());
    (0..list.len().unwrap())
        .map(|at| {
            list.get_array(at as i32)
                .unwrap()
                .map_or(0, |item| item.as_indirect().unwrap())
        })
        .collect()
}

fn list(document: &PdfDocument, owner: Option<i32>, key: &str) -> Vec<i32> {
    let owner = match owner {
        Some(number) => document.new_indirect(number, 0).unwrap(),
        None => document
            .catalog()
            .unwrap()
            .get_dict("AcroForm")
            .unwrap()
            .unwrap(),
    };
    array(owner.get_dict(key).unwrap().unwrap())
}

fn saved(handle: &DocumentHandle, path: &Path) -> PdfDocument {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
    let check = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("qpdf must be installed");
    assert!(
        check.status.success(),
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
    PdfDocument::open(path.to_str().unwrap()).unwrap()
}

fn open(path: &Path, nested: bool) -> DocumentHandle {
    std::fs::write(path, fixture(nested)).unwrap();
    let (handle, receiver) = DocumentHandle::open(Arc::new(MupdfEngine), path.to_owned());
    assert!(matches!(
        flatten(block_on(receiver)).unwrap(),
        Opened::Ready(_)
    ));
    handle
}

fn remove(handle: &DocumentHandle, pages: &[usize]) -> PageEdit {
    let result = flatten(block_on(handle.pages(PageEdit::Remove(pages.to_vec())))).unwrap();
    let PageOutcome::Removed(tokens) = result.outcome else {
        panic!("no undo tokens")
    };
    PageEdit::Restore(tokens)
}

fn undo(handle: &DocumentHandle, edit: PageEdit) {
    let restored = flatten(block_on(handle.pages(edit)))
        .expect("undo must restore every field and blank slot");
    assert_eq!(restored.info.page_sizes.len(), 4);
}

fn check_values(path: &Path, nested: bool, live_pages: &[usize], edited: bool) {
    let document = MupdfEngine.open(path).unwrap();
    assert_eq!(document.page_count().unwrap(), live_pages.len());
    for (at, original) in live_pages.iter().copied().enumerate() {
        let mut actual: Vec<_> = document
            .fields(at)
            .unwrap()
            .into_iter()
            .map(|field| (field.name, field.value))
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

#[test]
fn sol_null_slots_and_two_fields_on_one_page_survive_repeated_saved_undo_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flat.pdf");
    let handle = open(&path, false);
    let fields = [0, 8, 0, 9, 0, 0, 12, 10, 0, 11, 0];
    let order = [0, 10, 0, 8, 0, 12, 9, 0, 11, 0];
    for round in 0..3 {
        // Repeating Remove after Undo is the page-edit operation used by Redo.
        let restore = remove(&handle, &[0, 2]);
        let document = saved(&handle, &path);
        for (key, before) in [("Fields", fields.as_slice()), ("CO", order.as_slice())] {
            let expected: Vec<_> = before
                .iter()
                .copied()
                .filter(|id| ![8, 10, 12].contains(id))
                .collect();
            assert_eq!(
                list(&document, None, key),
                expected,
                "round {round}: removed {key}"
            );
        }
        drop(document);
        check_values(&path, false, &[1, 3], false);
        undo(&handle, restore);
        let document = saved(&handle, &path);
        assert_eq!(
            list(&document, None, "Fields"),
            fields,
            "round {round}: restored fields"
        );
        assert_eq!(
            list(&document, None, "CO"),
            order,
            "round {round}: restored calculation order"
        );
        drop(document);
        check_values(&path, false, &[0, 1, 2, 3], round > 0);
        if round == 0 {
            flatten(block_on(handle.edit(
                0,
                Edit::SetField {
                    id: 8,
                    value: "Ada 97".into(),
                },
            )))
            .unwrap();
            drop(saved(&handle, &path));
            check_values(&path, false, &[0, 1, 2, 3], true);
        }
    }
}

#[test]
fn sol_nested_shared_fields_keep_widget_and_parent_order_across_saved_undo_redo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested.pdf");
    let handle = open(&path, true);
    for pages in [vec![0], vec![0, 2], vec![1, 3], vec![0]] {
        let restore = remove(&handle, &pages);
        let live: Vec<_> = (0..4).filter(|page| !pages.contains(page)).collect();
        let document = saved(&handle, &path);
        assert_eq!(list(&document, None, "Fields"), [0, 13, 0, 0]);
        let gone: Vec<_> = [(14, [0, 2]), (15, [1, 3])]
            .into_iter()
            .filter(|(_, group)| group.iter().all(|page| pages.contains(page)))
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
            assert_eq!(list(&document, owner, key), expected);
        }
        for (owner, original) in [(14, vec![0, 8, 0, 10, 0]), (15, vec![0, 9, 0, 11, 0])] {
            if !gone.contains(&owner) {
                let expected: Vec<_> = original
                    .into_iter()
                    .filter(|id| *id == 0 || !pages.contains(&((*id - 8) as usize)))
                    .collect();
                assert_eq!(list(&document, Some(owner), "Kids"), expected);
            }
        }
        drop(document);
        check_values(&path, true, &live, false);
        undo(&handle, restore);
        let document = saved(&handle, &path);
        assert_eq!(list(&document, None, "Fields"), [0, 13, 0, 0]);
        assert_eq!(list(&document, None, "CO"), [0, 14, 0, 15, 0]);
        assert_eq!(list(&document, Some(13), "Kids"), [0, 14, 0, 0, 15, 0]);
        assert_eq!(list(&document, Some(14), "Kids"), [0, 8, 0, 10, 0]);
        assert_eq!(list(&document, Some(15), "Kids"), [0, 9, 0, 11, 0]);
        drop(document);
        check_values(&path, true, &[0, 1, 2, 3], false);
    }
}
