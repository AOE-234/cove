use crate::common::stream_object;
use crate::covered_marks::{Parts, part, pdf};
use crate::harness::{
    insert_doc, open_doc, open_handle, page_edit, page_text, qpdf_check, render_pixel, save_handle,
};
use prev_pdf::engine::{Document, Engine};
use prev_pdf::geometry::Size;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, PageEdit, PageOutcome};

const LABELS: &str = "/PageLabels << /Kids [@front@ @body@] >>";

fn stream(content: &str) -> String {
    String::from_utf8(stream_object("", content.as_bytes())).unwrap()
}

fn grouped(nested_labels: bool) -> Vec<u8> {
    let mut parts = Parts::new();
    let labels = if nested_labels { LABELS } else { "" };
    let font = |face: &str| format!("/Resources << /Font << /F1 @{face}@ >> >>");
    let group = |kids: &str, count: usize, entries: &str| {
        format!("<< /Type /Pages /Parent @pages@ /Kids [{kids}] /Count {count} {entries} >>")
    };
    for (name, body) in [
        (
            "catalog",
            format!("<< /Type /Catalog /Pages @pages@ {labels} >>"),
        ),
        (
            "pages",
            "<< /Type /Pages /Kids [@tall@ @wide@ @plain@] /Count 5 >>".into(),
        ),
        (
            "tall",
            group(
                "@one@ @two@",
                2,
                &format!("/MediaBox [0 0 200 400] {}", font("upright")),
            ),
        ),
        (
            "wide",
            group(
                "@three@ @four@",
                2,
                &format!(
                    "/MediaBox [0 0 600 300] /CropBox [50 0 600 300] /Rotate 90 {}",
                    font("symbols")
                ),
            ),
        ),
        ("plain", group("@five@", 1, "")),
        (
            "upright",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ),
        (
            "symbols",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /Differences [97 /b /c /d /e /f] >> >>"
                .into(),
        ),
        (
            "front",
            "<< /Limits [0 0] /Nums [0 << /S /r >>] >>".into(),
        ),
        (
            "body",
            "<< /Limits [1 3] /Nums [1 @prefixed@ 3 << /S /D /St 7 >>] >>".into(),
        ),
        ("prefixed", "<< /S /A /P <FEFF00E92013> >>".into()),
    ] {
        part(&mut parts, name, body);
    }
    for (index, name) in ["one", "two", "three", "four"].iter().enumerate() {
        let parent = if index < 2 { "tall" } else { "wide" };
        part(
            &mut parts,
            name,
            format!("<< /Type /Page /Parent @{parent}@ /Contents @{name}words@ >>"),
        );
        part(
            &mut parts,
            &format!("{name}words"),
            stream(&format!("BT /F1 12 Tf 80 40 Td (abc{index}) Tj ET")),
        );
    }
    part(
        &mut parts,
        "five",
        "<< /Type /Page /Parent @plain@ /MediaBox [0 0 100 100] /Resources << >> >>",
    );
    pdf(parts)
}

type Look = (Size, String, String);

fn looks(document: &dyn Document) -> Vec<Look> {
    (0..document.page_count().unwrap())
        .map(|page| {
            (
                document.page_size(page).unwrap(),
                page_text(&*document.display(page).unwrap()),
                document.page_label(page).unwrap_or_default(),
            )
        })
        .collect()
}

fn saved(handle: &DocumentHandle, path: &std::path::Path) -> Vec<Look> {
    save_handle(handle, path);
    qpdf_check(path);
    looks(&*MupdfEngine.open(path).unwrap())
}

fn without_labels(looks: &[Look]) -> Vec<(Size, String)> {
    looks
        .iter()
        .map(|(size, words, _)| (*size, words.clone()))
        .collect()
}

#[test]
fn a_page_moved_to_another_group_keeps_its_size_turn_and_letters() {
    let before = without_labels(&looks(&*open_doc(&grouped(false)).1));
    assert_eq!(
        before[0],
        (
            Size {
                width: 200.,
                height: 400.
            },
            "abc0".into()
        )
    );
    assert_eq!(
        before[2],
        (
            Size {
                width: 300.,
                height: 550.
            },
            "bcd2".into()
        )
    );
    for (from, to) in [(0, 3), (3, 0), (2, 4), (4, 2), (1, 0)] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _, path) = open_handle(&dir, "groups.pdf", &grouped(false));
        let mut order: Vec<usize> = (0..before.len()).collect();
        let page = order.remove(from);
        order.insert(to, page);
        let expected: Vec<_> = order.iter().map(|page| before[*page].clone()).collect();
        page_edit(&handle, PageEdit::Reorder(order));
        assert_eq!(
            without_labels(&saved(&handle, &path)),
            expected,
            "{from} {to}"
        );
    }
}

#[test]
fn a_page_brought_back_keeps_its_size_letters_and_every_label() {
    let before = looks(&*open_doc(&grouped(true)).1);
    let labels: Vec<&str> = before.iter().map(|look| look.2.as_str()).collect();
    assert_eq!(labels, ["i", "é–A", "é–B", "7", "8"]);
    for page in 0..before.len() {
        for save_between in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (handle, _, path) = open_handle(&dir, "undo.pdf", &grouped(true));
            let PageOutcome::Removed(removed) =
                page_edit(&handle, PageEdit::Remove(vec![page])).outcome
            else {
                panic!("nothing to undo");
            };
            if save_between {
                assert_eq!(saved(&handle, &path).len(), 4);
            }
            page_edit(&handle, PageEdit::Restore(removed));
            assert_eq!(saved(&handle, &path), before, "{page} {save_between}");
        }
    }
}

#[test]
fn a_blank_page_among_cropped_ones_is_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "blank.pdf", &grouped(false));
    let size = Size {
        width: 400.,
        height: 500.,
    };
    page_edit(&handle, PageEdit::InsertBlank { at: 3, size });
    assert_eq!(saved(&handle, &path)[3].0, size);
}

fn layered(name: &str, settings: &str) -> Vec<u8> {
    let mut parts = Parts::new();
    for (part_name, body) in [
        (
            "catalog",
            format!("<< /Type /Catalog /Pages @pages@ /OCProperties << /OCGs [@key@ @hint@] /D << {settings} >> >> >>"),
        ),
        ("pages", "<< /Type /Pages /Kids [@page@] /Count 1 >>".into()),
        (
            "page",
            "<< /Type /Page /Parent @pages@ /MediaBox [0 0 100 100] /Contents @content@ /Resources << /Properties << /Key @key@ /Hint @hint@ >> >> >>".into(),
        ),
        (
            "content",
            stream("/OC /Key BDC 1 0 0 rg 0 0 50 100 re f EMC /OC /Hint BDC 0 1 0 rg 50 0 50 100 re f EMC"),
        ),
        ("key", format!("<< /Type /OCG /Name ({name}) >>")),
        ("hint", "<< /Type /OCG /Name (Hint) >>".into()),
    ] {
        part(&mut parts, part_name, body);
    }
    pdf(parts)
}

#[test]
fn a_hidden_answer_key_stays_hidden_in_the_pdf_it_is_added_to() {
    let hidden = "/OFF [@key@]";
    let only_hint = "/BaseState /OFF /ON [@hint@]";
    let shown = "";
    let own = |settings: &str| layered("Answer key", settings);
    let bare = grouped(false);
    for (base, hides_own) in [
        (bare, None),
        (own(shown), Some(false)),
        (own(hidden), Some(true)),
        (own(only_hint), Some(true)),
    ] {
        for added in [hidden, only_hint] {
            let dir = tempfile::tempdir().unwrap();
            let (handle, info, path) = open_handle(&dir, "answers.pdf", &base);
            let last = info.page_sizes.len();
            insert_doc(&handle, last, own(added));
            save_handle(&handle, &path);
            qpdf_check(&path);
            let saved = MupdfEngine.open(&path).unwrap();
            let whole = MupdfEngine
                .open_bytes(&saved.copy_whole().unwrap())
                .unwrap();
            let shows = |document: &dyn Document, page: usize| {
                let display = document.display(page).unwrap();
                [25, 75].map(|x| render_pixel(&*display, x, 50)[..3].to_vec())
            };
            let live = crate::harness::display_of(&handle, last);
            let live = [25, 75].map(|x| render_pixel(&*live, x, 50)[..3].to_vec());
            let hint_only = [vec![255; 3], vec![0, 255, 0]];
            assert_eq!(live, hint_only, "{added}");
            for document in [&saved, &whole] {
                assert_eq!(shows(&**document, last), hint_only, "{added}");
                if let Some(hidden) = hides_own {
                    let key = if hidden {
                        vec![255; 3]
                    } else {
                        vec![255, 0, 0]
                    };
                    assert_eq!(shows(&**document, 0), [key, vec![0, 255, 0]], "{added}");
                }
            }
        }
    }
}
