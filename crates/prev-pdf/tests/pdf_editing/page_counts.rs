use crate::common::stream_object;
use crate::covered_marks::{Parts, part, pdf};
use crate::harness::{
    display_of, edit_doc, export_handle, insert_doc, markup_of, note, open_doc, open_handle,
    page_edit, page_text, qpdf_check, save_handle,
};
use crate::nobody_edited::writes_on_close;
use futures::executor::block_on;
use prev_pdf::engine::{Document, Engine, Error, ExportOptions, LinkTarget};
use prev_pdf::geometry::Size;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, PageOutcome, flatten};
use std::path::Path;

type Change = (&'static str, &'static str, &'static str);

fn page(parts: &mut Parts, name: &str, group: &str, extra: &str) {
    let words = format!("BT /F1 12 Tf 20 100 Td ({name}) Tj ET");
    let words = String::from_utf8(stream_object("", words.as_bytes())).unwrap();
    part(
        parts,
        name,
        format!(
            "<< /Type /Page /Parent @{group}@ /MediaBox [0 0 200 200] /Contents @{name}words@ \
/Resources << /Font << /F1 @font@ >> >> {extra} >>"
        ),
    );
    part(parts, &format!("{name}words"), words);
}

fn nine_pages(changes: &[Change]) -> Vec<u8> {
    let mut parts = Parts::new();
    for (name, body) in [
        (
            "catalog",
            "<< /Type /Catalog /Pages @pages@ /Outlines @marks@ >>",
        ),
        (
            "pages",
            "<< /Type /Pages /Kids [@front@ @middle@ @back@] /Count 9 >>",
        ),
        (
            "front",
            "<< /Type /Pages /Parent @pages@ /Kids [@p1@ @p2@ @p3@] /Count 3 >>",
        ),
        (
            "middle",
            "<< /Type /Pages /Parent @pages@ /Kids [@p4@ @p5@ @p6@] /Count 3 >>",
        ),
        (
            "back",
            "<< /Type /Pages /Parent @pages@ /Kids [@p7@ @end@] /Count 3 >>",
        ),
        (
            "end",
            "<< /Type /Pages /Parent @back@ /Kids [@p8@ @p9@] /Count 2 >>",
        ),
        (
            "font",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ),
        ("marks", "<< /First @mark@ /Last @mark@ /Count 1 >>"),
        (
            "mark",
            "<< /Title (Five) /Parent @marks@ /Dest [@p5@ /Fit] >>",
        ),
        (
            "link",
            "<< /Type /Annot /Subtype /Link /Rect [20 20 60 40] /Dest [@p8@ /Fit] >>",
        ),
    ] {
        part(&mut parts, name, body);
    }
    for (number, group) in [
        "front", "front", "front", "middle", "middle", "middle", "back", "end", "end",
    ]
    .iter()
    .enumerate()
    {
        let link = if number == 0 { "/Annots [@link@]" } else { "" };
        page(&mut parts, &format!("p{}", number + 1), group, link);
    }
    for (name, from, to) in changes {
        let body = &mut parts.iter_mut().find(|part| part.0 == *name).unwrap().1;
        assert_eq!(body.matches(from).count(), 1, "{name} {from}");
        *body = body.replace(from, to);
    }
    pdf(parts)
}

fn one_page() -> Vec<u8> {
    let mut parts = Parts::new();
    for (name, body) in [
        ("catalog", "<< /Type /Catalog /Pages @pages@ >>"),
        ("pages", "<< /Type /Pages /Kids [@new@] /Count 1 >>"),
        (
            "font",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ),
    ] {
        part(&mut parts, name, body);
    }
    page(&mut parts, "new", "pages", "");
    pdf(parts)
}

const COUNTS: [(&str, &[Change]); 13] = [
    ("right", &[]),
    ("too low", &[("front", "/Count 3", "/Count 2")]),
    ("too high", &[("front", "/Count 3", "/Count 4")]),
    (
        "swapped",
        &[
            ("front", "/Count 3", "/Count 2"),
            ("middle", "/Count 3", "/Count 4"),
        ],
    ),
    (
        "low at the end",
        &[
            ("back", "/Count 3", "/Count 2"),
            ("end", "/Count 2", "/Count 1"),
        ],
    ),
    ("high at the end", &[("end", "/Count 2", "/Count 7")]),
    ("below nothing", &[("middle", "/Count 3", "/Count -3")]),
    ("not said", &[("middle", "/Count 3", "")]),
    ("total too low", &[("pages", "/Count 9", "/Count 7")]),
    ("total too high", &[("pages", "/Count 9", "/Count 12")]),
    ("no total", &[("pages", "/Count 9", "")]),
    (
        "a page that is not there",
        &[
            ("front", "[@p1@", "[99 0 R @p1@"),
            ("front", "/Count 3", "/Count 4"),
            ("middle", "@p5@", "null @p5@"),
        ],
    ),
    (
        "no group above",
        &[
            ("middle", "/Parent @pages@", ""),
            ("back", "/Parent @pages@", "/Parent @front@"),
        ],
    ),
];

const NO_TYPE: &[Change] = &[("middle", "/Type /Pages", "")];

fn words(document: &dyn Document) -> Vec<String> {
    (0..document.page_count().unwrap())
        .map(|page| page_text(&*document.display(page).unwrap()))
        .collect()
}

fn named(pages: &[usize]) -> Vec<String> {
    pages.iter().map(|page| format!("p{page}")).collect()
}

fn saved(handle: &DocumentHandle, path: &Path) -> Vec<String> {
    save_handle(handle, path);
    qpdf_check(path);
    words(&*MupdfEngine.open(path).unwrap())
}

fn changed(changes: &[Change], edit: PageEdit) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "counts.pdf", &nine_pages(changes));
    page_edit(&handle, edit);
    saved(&handle, &path)
}

#[test]
fn every_page_is_shown_whatever_the_counts_say() {
    for (name, changes) in COUNTS.into_iter().chain([("no type", NO_TYPE)]) {
        let (_dir, document) = open_doc(&nine_pages(changes));
        assert_eq!(
            words(&*document),
            named(&[1, 2, 3, 4, 5, 6, 7, 8, 9]),
            "{name}"
        );
    }
}

#[test]
fn the_page_deleted_is_the_page_shown_and_undo_brings_it_back() {
    let all = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    for (name, changes) in COUNTS {
        for gone in [vec![0], vec![3], vec![8], vec![2, 3, 7]] {
            for save_between in [false, true] {
                let case = format!("{name} {gone:?} {save_between}");
                let dir = tempfile::tempdir().unwrap();
                let (handle, _, path) = open_handle(&dir, "counts.pdf", &nine_pages(changes));
                let PageOutcome::Removed(removed) =
                    page_edit(&handle, PageEdit::Remove(gone.clone())).outcome
                else {
                    panic!("nothing to undo");
                };
                let left: Vec<usize> = all
                    .into_iter()
                    .filter(|page| !gone.contains(&(page - 1)))
                    .collect();
                if save_between {
                    assert_eq!(saved(&handle, &path), named(&left), "{case}");
                } else {
                    let first = page_text(&*display_of(&handle, 0));
                    assert_eq!(first, format!("p{}", left[0]), "{case}");
                }
                page_edit(&handle, PageEdit::Restore(removed));
                assert_eq!(saved(&handle, &path), named(&all), "{case}");
            }
        }
    }
}

#[test]
fn pages_go_where_they_are_put() {
    let orders = [
        [5, 1, 2, 3, 4, 6, 7, 8, 9],
        [2, 3, 4, 5, 6, 7, 8, 9, 1],
        [9, 8, 7, 6, 5, 4, 3, 2, 1],
        [1, 2, 4, 3, 5, 6, 9, 7, 8],
    ];
    for (name, changes) in COUNTS {
        for order in orders {
            let edit = PageEdit::Reorder(order.map(|page| page - 1).to_vec());
            assert_eq!(changed(changes, edit), named(&order), "{name} {order:?}");
        }
    }
}

#[test]
fn a_page_put_in_pushes_none_out() {
    let size = Size {
        width: 300.,
        height: 300.,
    };
    for (name, changes) in COUNTS {
        for at in [0, 3, 4, 8, 9] {
            let mut expected = named(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
            expected.insert(at, String::new());
            let blank = changed(changes, PageEdit::InsertBlank { at, size });
            assert_eq!(blank, expected, "{name} {at}");
            expected[at] = "new".into();
            let dir = tempfile::tempdir().unwrap();
            let (handle, _, path) = open_handle(&dir, "counts.pdf", &nine_pages(changes));
            insert_doc(&handle, at, one_page());
            assert_eq!(saved(&handle, &path), expected, "{name} {at}");
        }
    }
}

#[test]
fn a_mark_and_a_copy_get_the_page_shown() {
    for (name, changes) in COUNTS {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "counts.pdf", &nine_pages(changes));
        edit_doc(&handle, 3, Edit::Add(note("on four", 40.), None));
        let options = ExportOptions {
            pages: Some(vec![3, 8]),
            ..Default::default()
        };
        let copy = dir.path().join("copy.pdf");
        export_handle(&handle, options, &copy);
        qpdf_check(&copy);
        let copy = MupdfEngine.open(&copy).unwrap();
        assert_eq!(words(&*copy), named(&[4, 9]), "{name}");
        assert_eq!(copy.annotations(0).unwrap().len(), 1, "{name}");
        page_edit(&handle, PageEdit::Remove(vec![2]));
        assert_eq!(
            saved(&handle, &path),
            named(&[1, 2, 4, 5, 6, 7, 8, 9]),
            "{name}"
        );
        let file = MupdfEngine.open(&path).unwrap();
        let marks: Vec<usize> = (0..8)
            .map(|page| file.annotations(page).unwrap().len())
            .collect();
        assert_eq!(marks, [0, 0, 1, 0, 0, 0, 0, 0], "{name}");
    }
}

#[test]
fn a_bookmark_and_a_link_lead_to_their_page() {
    let leads_to = |target: &Option<LinkTarget>| match target {
        Some(LinkTarget::Page { index, .. }) => Some(*index),
        _ => None,
    };
    for (name, changes) in COUNTS.into_iter().chain([("no type", NO_TYPE)]) {
        let (_dir, document) = open_doc(&nine_pages(changes));
        let bookmarks = document.outline().unwrap();
        assert_eq!(leads_to(&bookmarks[0].target), Some(4), "{name}");
        let link = document.links(0).unwrap().remove(0);
        assert_eq!(leads_to(&Some(link.target)), Some(7), "{name}");
    }
}

#[test]
fn pages_behind_a_group_without_a_type_are_changed_as_shown() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "counts.pdf", &nine_pages(NO_TYPE));
    page_edit(&handle, PageEdit::Remove(vec![4]));
    page_edit(&handle, PageEdit::Reorder(vec![7, 0, 1, 2, 3, 4, 5, 6]));
    save_handle(&handle, &path);
    let file = MupdfEngine.open(&path).unwrap();
    assert_eq!(words(&*file), named(&[9, 1, 2, 3, 4, 6, 7, 8]));
}

#[test]
fn one_of_two_places_of_a_page_is_taken_out() {
    let twice: &[Change] = &[("front", "[@p1@", "[@p1@ @p1@")];
    for at in [0, 1] {
        assert_eq!(
            changed(twice, PageEdit::Remove(vec![at])),
            named(&[1, 2, 3, 4, 5, 6, 7, 8, 9])
        );
    }
}

#[test]
fn a_file_that_lists_a_group_twice_keeps_its_pages_as_they_are() {
    let bytes = nine_pages(&[
        ("pages", "@back@]", "@back@ @front@]"),
        ("pages", "/Count 9", "/Count 12"),
    ]);
    let shown = named(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 2, 3]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, info, path) = open_handle(&dir, "counts.pdf", &bytes);
    assert_eq!(info.page_sizes.len(), shown.len());
    let size = Size {
        width: 300.,
        height: 300.,
    };
    let mut order: Vec<usize> = (0..shown.len()).collect();
    order.swap(0, 4);
    for edit in [
        PageEdit::Remove(vec![0]),
        PageEdit::Remove(vec![4]),
        PageEdit::Reorder(order),
        PageEdit::InsertBlank { at: 4, size },
        PageEdit::Insert {
            at: 12,
            bytes: one_page().into(),
        },
    ] {
        let refused = flatten(block_on(handle.pages(edit)));
        assert_eq!(refused.err(), Some(Error::PagesListedTwice));
    }
    assert!(!writes_on_close(&handle));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    edit_doc(&handle, 4, Edit::Add(note("on five", 40.), None));
    save_handle(&handle, &path);
    let file = MupdfEngine.open(&path).unwrap();
    assert_eq!(words(&*file), shown);
    assert_eq!(file.annotations(4).unwrap().len(), 1);
}

#[test]
fn a_file_with_wrong_counts_is_not_written_on_close() {
    for (name, changes) in COUNTS.into_iter().chain([("no type", NO_TYPE)]) {
        let bytes = nine_pages(changes);
        let dir = tempfile::tempdir().unwrap();
        let (handle, info, path) = open_handle(&dir, "counts.pdf", &bytes);
        flatten(block_on(handle.outline())).unwrap();
        for page in 0..info.page_sizes.len() {
            markup_of(&handle, page);
            page_text(&*display_of(&handle, page));
        }
        assert!(!writes_on_close(&handle), "{name}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "{name}");
    }
}
