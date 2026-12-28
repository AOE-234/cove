use crate::common::{assemble_pdf, stream_object};
use crate::harness::{
    display_of, edit_doc, export_handle, markup_of, note, open_doc, open_handle, page_text,
    qpdf_check, qpdf_whole_file, render_pixel, save_handle,
};
use futures::executor::block_on;
use mupdf::pdf::{PdfDocument, PdfObject};
use prev_pdf::annotation::Annotation;
use prev_pdf::engine::{Document, Engine, ExportOptions, Marks};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, PageEdit, flatten};
use std::path::PathBuf;

const LOOK: &str = "/Type /XObject /Subtype /Form /BBox [0 0 50 50]";
const FONT: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";

fn page(entries: &str) -> String {
    format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] {entries} >>")
}

fn two_pages(first: &str, second: &str, others: &[Vec<u8>]) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(first).into_bytes(),
        page(second).into_bytes(),
    ];
    objects.extend_from_slice(others);
    assemble_pdf(&objects)
}

fn red_stamp(at: &str) -> Vec<u8> {
    format!("<< /Type /Annot /Subtype /Stamp /F 4 /Rect [{at}] /AP << /N 5 0 R >> >>").into_bytes()
}

fn flat(bytes: &[u8]) -> Box<dyn Document> {
    let dir = tempfile::tempdir().unwrap();
    let (handle, ..) = open_handle(&dir, "marks.pdf", bytes);
    let path = dir.path().join("flat.pdf");
    let options = ExportOptions {
        marks: Marks::Flatten,
        ..Default::default()
    };
    export_handle(&handle, options, &path);
    qpdf_check(&path);
    let flat = MupdfEngine.open(&path).unwrap();
    for page in 0..flat.page_count().unwrap() {
        assert!(flat.annotations(page).unwrap().is_empty(), "page {page}");
    }
    flat
}

fn red(document: &dyn Document, page: usize, x: i32, y: i32) -> bool {
    render_pixel(&*document.display(page).unwrap(), x, y)[..3] == [255, 0, 0]
}

#[test]
fn marks_are_flattened_on_a_page_that_lacks_its_list_of_pictures() {
    let look = stream_object(LOOK, b"1 0 0 rg 0 0 50 50 re f");
    for resources in ["<< /XObject 99 0 R >>", "<< /XObject 7 >>", "99 0 R"] {
        let bytes = two_pages(
            &format!("/Resources {resources} /Annots [6 0 R]"),
            "/Resources << >> /Annots [7 0 R]",
            &[
                look.clone(),
                red_stamp("10 10 60 60"),
                red_stamp("10 10 60 60"),
            ],
        );
        let flat = flat(&bytes);
        for page in [0, 1] {
            assert!(red(&*flat, page, 30, 170), "{resources} {page}");
        }
    }
}

#[test]
fn a_flattened_mark_stays_off_a_page_that_shares_the_same_content() {
    let shared = "/Contents 7 0 R /Resources 8 0 R";
    let bytes = two_pages(
        &format!("{shared} /Annots [6 0 R]"),
        shared,
        &[
            stream_object(LOOK, b"1 0 0 rg 0 0 50 50 re f"),
            red_stamp("10 10 60 60"),
            b"[9 0 R]".to_vec(),
            b"<< /XObject << >> /Font << /F1 10 0 R >> >>".to_vec(),
            stream_object("", b"q BT /F1 12 Tf 20 120 Td (both) Tj ET"),
            FONT.into(),
        ],
    );
    let flat = flat(&bytes);
    assert!(red(&*flat, 0, 30, 170));
    assert!(!red(&*flat, 1, 30, 170));
    for page in [0, 1] {
        assert_eq!(page_text(&*flat.display(page).unwrap()), "both");
    }
}

#[test]
fn a_copy_of_the_whole_document_keeps_hundreds_of_bookmarks_in_a_row() {
    const COUNT: usize = 300;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page("/Resources << >>").into_bytes(),
        format!("<< /First 5 0 R /Last {} 0 R /Count {COUNT} >>", COUNT + 4).into_bytes(),
    ];
    for index in 0..COUNT {
        let next = if index + 1 < COUNT {
            format!("/Next {} 0 R", index + 6)
        } else {
            String::new()
        };
        objects.push(
            format!("<< /Title (Part {index}) /Parent 4 0 R {next} /Dest [3 0 R /Fit] >>")
                .into_bytes(),
        );
    }
    let (_dir, document) = open_doc(&assemble_pdf(&objects));
    let copy = MupdfEngine
        .open_bytes(&document.copy_whole().unwrap())
        .unwrap();
    let outline = copy.outline().unwrap();
    assert_eq!(outline.len(), COUNT);
    assert_eq!(outline[COUNT - 1].title, format!("Part {}", COUNT - 1));
}

fn with_note(bytes: &[u8]) -> (tempfile::TempDir, DocumentHandle, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "odd.pdf", bytes);
    edit_doc(&handle, 0, Edit::Add(note("A grade", 40.), None));
    (dir, handle, path)
}

fn saved_with_note(bytes: &[u8]) -> PdfDocument {
    let (dir, handle, path) = with_note(bytes);
    save_handle(&handle, &path);
    let written = std::fs::read(&path).unwrap();
    let (again, info, _) = open_handle(&dir, "again.pdf", &written);
    assert!(!info.repaired);
    let marks = crate::harness::markup_of(&again, 0).annotations;
    assert_eq!(marks[0].contents, "A grade");
    PdfDocument::from_bytes(&written).unwrap()
}

#[test]
fn a_value_after_an_empty_name_is_saved() {
    let bytes = two_pages(
        "/Resources << >> /Odd [/ 5 / 5 0 R] /Pair << / 7 /Next 8 >>",
        "/Resources << >>",
        &[b"(kept)".to_vec()],
    );
    let saved = saved_with_note(&bytes);
    let page = saved.find_page(0).unwrap();
    let odd = page.get_dict("Odd").unwrap().unwrap();
    let text = |value: Option<PdfObject>| value.unwrap().as_string().unwrap();
    assert_eq!(odd.len().unwrap(), 4);
    assert_eq!(odd.get_array(1).unwrap().unwrap().as_int().unwrap(), 5);
    assert_eq!(text(odd.get_array(3).unwrap()), "kept");
    let pair = page.get_dict("Pair").unwrap().unwrap();
    assert_eq!(pair.dict_len().unwrap(), 2);
}

#[test]
fn pictures_that_share_one_filter_list_are_all_saved() {
    let samples = [*b"first picture", *b"other picture"];
    let picture = |samples: &[u8; 13]| {
        let mut data = vec![samples.len() as u8 - 1];
        data.extend_from_slice(samples);
        data.push(128);
        let mut hex: String = data.iter().map(|byte| format!("{byte:02x}")).collect();
        hex.push('>');
        stream_object(
            "/Type /XObject /Subtype /Image /Width 13 /Height 1 /BitsPerComponent 8 \
/ColorSpace /DeviceGray /Filter 7 0 R /DecodeParms 8 0 R",
            hex.as_bytes(),
        )
    };
    let bytes = two_pages(
        "/Resources << /XObject << /A 5 0 R >> >>",
        "/Resources << /XObject << /B 6 0 R >> >>",
        &[
            picture(&samples[0]),
            picture(&samples[1]),
            b"[/ASCIIHexDecode /RunLengthDecode]".to_vec(),
            b"[null << /Kept true >>]".to_vec(),
        ],
    );
    let saved = saved_with_note(&bytes);
    let read = [5, 6].map(|number| {
        saved
            .new_indirect(number, 0)
            .unwrap()
            .read_stream()
            .unwrap()
    });
    assert_eq!(read, samples.map(|samples| samples.to_vec()));
}

#[test]
fn an_unused_object_that_cannot_be_read_does_not_stop_a_save() {
    for broken in ["<< /A 1 2 3 4 >>", "(text)\nstream\nmore\nendstream"] {
        let bytes = two_pages("/Resources << >>", "/Resources << >>", &[broken.into()]);
        saved_with_note(&bytes);
        let used = two_pages(
            "/Resources << >> /Extra << /Deep [5 0 R] >>",
            "/Resources << >>",
            &[broken.into()],
        );
        let (_dir, handle, path) = with_note(&used);
        let target = path.clone();
        let result = futures::executor::block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        })));
        assert!(!matches!(result, Ok(Ok(_))), "{broken}");
        assert_eq!(std::fs::read(&path).unwrap(), used, "{broken}");
    }
}

#[test]
fn a_wrong_place_in_the_table_never_costs_an_unsaved_mark() {
    let words = |marks: Vec<Annotation>| -> Vec<String> {
        marks.into_iter().map(|mark| mark.contents).collect()
    };
    let edits: [(Edit, &[&str]); 2] = [
        (Edit::Remove("old".into()), &[]),
        (Edit::Add(note("A grade", 100.), None), &["Old", "A grade"]),
    ];
    for (pictures, needed) in [("", false), ("/XObject << /X 6 0 R >>", true)] {
        let whole = two_pages(
            &format!("/Resources << {pictures} >>"),
            "/Resources << >> /Annots [7 0 R]",
            &[
                b"<< /Unused true >>".to_vec(),
                stream_object(LOOK, b"1 0 0 rg 0 0 50 50 re f"),
                b"<< /Type /Annot /Subtype /Text /Rect [9 9 29 29] /NM (old) /Contents (Old) >>"
                    .to_vec(),
            ],
        );
        let mut lines: Vec<&[u8]> = whole.split_inclusive(|byte| *byte == b'\n').collect();
        let table = lines.iter().position(|line| *line == b"xref\n").unwrap();
        let entry = |object: usize| table + 2 + object;
        lines[entry(6)] = lines[entry(5)];
        let bytes = lines.concat();
        for (edit, expected) in &edits {
            let dir = tempfile::tempdir().unwrap();
            let (handle, info, path) = open_handle(&dir, "marks.pdf", &bytes);
            assert!(!info.repaired);
            edit_doc(&handle, 1, edit.clone());
            drop(display_of(&handle, 0));
            let target = path.clone();
            let saved = flatten(block_on(handle.save(Box::new(move |bytes| {
                std::fs::write(&target, bytes).map_err(|error| error.to_string())
            }))));
            let file = std::fs::read(&path).unwrap();
            if needed {
                assert!(saved.is_err(), "says saved");
                assert_eq!(file, bytes);
            } else {
                saved.unwrap();
                let again = MupdfEngine.open_bytes(&file).unwrap();
                assert_eq!(words(again.annotations(1).unwrap()), **expected);
            }
            assert_eq!(words(markup_of(&handle, 1).annotations), **expected);
        }
    }
}

#[test]
fn a_wrong_place_in_the_table_never_brings_back_what_was_redacted() {
    let redact = b"<< /Type /Annot /Subtype /Redact /Rect [10 90 190 120] >>";
    let shown = "BT /F1 12 Tf 20 100 Td (SECRETword) Tj ET";
    for listed in ["", "/XObject << /X 6 0 R >>"] {
        let whole = two_pages(
            "/Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R /Annots [8 0 R]",
            &format!("/Resources << {listed} >>"),
            &[
                FONT.into(),
                stream_object(LOOK, b"1 0 0 rg 0 0 50 50 re f"),
                stream_object("", shown.as_bytes()),
                redact.to_vec(),
            ],
        );
        let mut lines: Vec<&[u8]> = whole.split_inclusive(|byte| *byte == b'\n').collect();
        let table = lines.iter().position(|line| *line == b"xref\n").unwrap();
        let entry = |object: usize| table + 2 + object;
        lines[entry(6)] = lines[entry(5)];
        let bytes = lines.concat();
        let dir = tempfile::tempdir().unwrap();
        let (handle, info, path) = open_handle(&dir, "marked.pdf", &bytes);
        assert!(!info.repaired);
        let applied = flatten(block_on(handle.pages(PageEdit::ApplyRedactions)));
        let target = path.clone();
        let saved = flatten(block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        }))));
        applied.unwrap();
        saved.unwrap();
        // The drawing of the other page is found in its right place.
        let written = qpdf_whole_file(&path);
        assert!(!written.contains("SECRETword"));
        assert_eq!(written.contains("0 0 50 50 re"), !listed.is_empty());
    }
}

#[test]
fn a_signed_pdf_with_bytes_before_it_is_saved() {
    let mut signed = b"mail-head\n".to_vec();
    signed.extend(assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /SigFlags 3 /Fields [4 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page("/Resources << >> /Annots [4 0 R]").into_bytes(),
        b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (sign) /V 5 0 R /Rect [0 0 0 0] /P 3 0 R >>"
            .to_vec(),
        b"<< /Type /Sig /Filter /Adobe.PPKLite /Contents <00> >>".to_vec(),
    ]));
    let (dir, handle, path) = with_note(&signed);
    save_handle(&handle, &path);
    let written = std::fs::read(&path).unwrap();
    assert!(written.starts_with(&signed));
    let (again, info, _) = open_handle(&dir, "again.pdf", &written);
    assert!(!info.repaired);
    let marks = crate::harness::markup_of(&again, 0).annotations;
    assert_eq!(marks[0].contents, "A grade");
}
