//! Pages added from one form PDF to another keep form fields of
//! their own so a grade typed on one student's page never leaks to another.
//! Each saved file is read back with pdftk, which does not use MuPDF.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    self, cove_fields, graded_form, insert_doc, open_handle, owned_pairs, pdftk_fields, qpdf_check,
    qpdf_whole_file, save_handle, set_field,
};

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, FieldKind, Kind, TextRun, new_id};
use prev_pdf::engine::{Engine, ExportOptions, Marks};
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, flatten};

/// Two pages that already share one field name, as a file combined by an
/// earlier Cove did: `grade` is "A" on page 1 and "B" on page 2.
fn combined_before() -> Vec<u8> {
    assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        stream_object("", b""),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (A) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (B) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
    ])
}

#[test]
fn pages_added_from_the_same_form_keep_fields_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "91", false));
    insert_doc(&handle, 1, graded_form("Bo", "84", false));
    insert_doc(&handle, 0, graded_form("Cy", "77", false));
    insert_doc(&handle, 3, graded_form("Di", "65", false));
    // Pages: Cy, Ada, Bo, Di.
    let names: Vec<_> = (0..4).map(|page| cove_fields(&handle, page)).collect();
    assert_eq!(
        names,
        [
            owned_pairs(&[("grade_3", "77")]),
            owned_pairs(&[("grade", "91")]),
            owned_pairs(&[("grade_2", "84")]),
            owned_pairs(&[("grade_4", "65")]),
        ]
    );
    save_handle(&handle, &path);
    qpdf_check(&path);
    let mut fields = pdftk_fields(&path, true);
    fields.sort();
    assert_eq!(
        fields,
        owned_pairs(&[
            ("grade", "91"),
            ("grade_2", "84"),
            ("grade_3", "77"),
            ("grade_4", "65"),
        ])
    );

    // A grade typed on Bo's page reaches Bo's field alone.
    set_field(&handle, 2, "grade_2", "B+");
    save_handle(&handle, &path);
    let mut fields = pdftk_fields(&path, true);
    fields.sort();
    assert_eq!(
        fields,
        owned_pairs(&[
            ("grade", "91"),
            ("grade_2", "B+"),
            ("grade_3", "77"),
            ("grade_4", "65"),
        ])
    );
    let (again, _, _) = open_handle(
        &tempfile::tempdir().unwrap(),
        "again.pdf",
        &std::fs::read(&path).unwrap(),
    );
    assert_eq!(cove_fields(&again, 2), owned_pairs(&[("grade_2", "B+")]));
}

#[test]
fn fields_under_a_container_follow_the_container_new_name() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "91", true));
    insert_doc(&handle, 1, graded_form("Bo", "84", true));
    assert_eq!(
        cove_fields(&handle, 1),
        owned_pairs(&[("page1_2.grade", "84")])
    );
    save_handle(&handle, &path);
    let mut fields = pdftk_fields(&path, true);
    fields.sort();
    assert_eq!(
        fields,
        owned_pairs(&[("page1.grade", "91"), ("page1_2.grade", "84")])
    );
    let plain = qpdf_whole_file(&path);
    for grade in ["(91) Tj", "(84) Tj"] {
        assert!(plain.contains(grade), "the look drawing {grade} is kept");
    }
}

#[test]
fn an_older_combined_file_keeps_each_grade() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "older.pdf", &combined_before());
    assert_eq!(cove_fields(&handle, 0), owned_pairs(&[("grade", "A")]));
    assert_eq!(cove_fields(&handle, 1), owned_pairs(&[("grade", "B")]));
    let id = flatten(block_on(handle.markup(1))).unwrap().fields[0].id;
    harness::edit_doc(
        &handle,
        1,
        Edit::SetField {
            id,
            value: "B-".into(),
        },
    );
    insert_doc(&handle, 2, graded_form("Cy", "77", false));
    save_handle(&handle, &path);
    qpdf_check(&path);
    let reopened = MupdfEngine.open(&path).unwrap();
    let value = |page| reopened.fields(page).unwrap()[0].value.clone();
    assert_eq!([value(0), value(1), value(2)], ["A", "B-", "77"]);
    let names: Vec<String> = (0..3)
        .map(|page| reopened.fields(page).unwrap()[0].name.clone())
        .collect();
    assert_eq!(names, ["grade", "grade", "grade_2"]);
}

#[test]
fn a_page_pasted_into_its_own_form_gets_fields_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "form.pdf", &common::form_fixture());
    let bytes = flatten(block_on(handle.extract(vec![0]))).unwrap();
    insert_doc(&handle, 1, bytes);
    let mut names: Vec<String> = cove_fields(&handle, 1)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    names.sort();
    assert_eq!(names, ["agree_2", "color_2", "name_2", "size_2", "size_2"]);
    let pasted = flatten(block_on(handle.markup(1))).unwrap();
    let radio = pasted
        .fields
        .iter()
        .find(|field| field.kind == FieldKind::Radio)
        .unwrap()
        .clone();
    harness::edit_doc(
        &handle,
        1,
        Edit::SetField {
            id: radio.id,
            value: radio.on_value.clone().unwrap(),
        },
    );
    save_handle(&handle, &path);
    qpdf_check(&path);
    let fields = pdftk_fields(&path, true);
    let value = |name: &str| {
        fields
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("no {name} in {fields:?}"))
    };
    assert_eq!(value("size_2"), radio.on_value.unwrap());
    assert!(
        ["", "Off"].contains(&value("size").as_str()),
        "the original page's radio group is untouched: {fields:?}"
    );
}

/// Text fields, each given as its name, its `/Rect` and anything extra.
fn text_fields(form: &str, page: &str, fields: &[(&str, &str, &str)]) -> Vec<u8> {
    let ids: String = (0..fields.len())
        .map(|i| format!("{} 0 R ", i + 5))
        .collect();
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << {form} /Fields [{ids}] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> >> >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> {page} /Annots [{ids}] >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
    ];
    objects.extend(fields.iter().map(|(name, rect, extra)| {
        format!(
            "<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 /T ({name}) /Rect [{rect}] {extra} >>"
        )
        .into_bytes()
    }));
    assemble_pdf(&objects)
}

#[test]
fn tab_order_follows_each_row_even_when_its_boxes_are_a_little_uneven() {
    let dir = tempfile::tempdir().unwrap();
    let form = text_fields(
        "",
        "",
        &[
            ("date", "400 701 500 721", "/FT /Tx"),
            ("course", "72 660 200 680", "/FT /Tx"),
            ("name", "72 700 300 720", "/FT /Tx"),
            ("section", "400 661 500 681", "/FT /Tx"),
        ],
    );
    let (handle, _, _) = open_handle(&dir, "Review.pdf", &form);
    let names: Vec<_> = cove_fields(&handle, 0)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["name", "date", "course", "section"]);
}

#[test]
fn a_tick_box_without_its_own_picture_still_asks_readers_to_draw_it() {
    let dir = tempfile::tempdir().unwrap();
    for (extra, asks) in [
        ("", true),
        ("/AP << /N << /Yes 4 0 R /Off 4 0 R >> >>", false),
    ] {
        let form = text_fields(
            "/NeedAppearances true",
            "",
            &[
                ("name", "72 700 300 720", "/FT /Tx"),
                ("done", "72 660 92 680", &format!("/FT /Btn {extra}")),
            ],
        );
        let (handle, _, path) = open_handle(&dir, "Review.pdf", &form);
        set_field(&handle, 0, "name", "Sample");
        set_field(&handle, 0, "done", "Yes");
        save_handle(&handle, &path);
        assert_eq!(
            qpdf_whole_file(&path).contains("/NeedAppearances true"),
            asks
        );
    }
}

#[test]
fn values_other_readers_must_draw_still_ask_for_it_once_added_to_another_form() {
    let dir = tempfile::tempdir().unwrap();
    let grade = |form, value: &str| {
        let extra = format!("/FT /Tx /V ({value})");
        text_fields(form, "", &[("grade", "72 700 300 720", &extra)])
    };
    let (handle, _, path) = open_handle(&dir, "Review.pdf", &grade("", "91"));
    insert_doc(&handle, 1, grade("/NeedAppearances true", "84"));
    save_handle(&handle, &path);
    assert!(qpdf_whole_file(&path).contains("/NeedAppearances true"));
}

/// A form with such a tick box keeps asking to be drawn. Cove draws it once,
/// then only what changes, and must not take pages added later for drawn.
#[test]
fn a_form_still_asking_to_be_drawn_gets_the_pages_added_later_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let asking = |fields: &[_]| text_fields("/NeedAppearances true", "", fields);
    let form = asking(&[
        ("name", "72 700 300 720", "/FT /Tx /V (Ada)"),
        ("done", "72 660 92 680", "/FT /Btn"),
    ]);
    let (handle, _, path) = open_handle(&dir, "Review.pdf", &form);
    set_field(&handle, 0, "name", "Grace");
    insert_doc(
        &handle,
        1,
        asking(&[("grade", "72 700 300 720", "/FT /Tx /V (84)")]),
    );
    set_field(&handle, 0, "name", "Hedy");
    save_handle(&handle, &path);
    let saved = mupdf::pdf::PdfDocument::open(path.to_str().unwrap()).unwrap();
    for page in 0..2 {
        let boxes = saved.find_page(page).unwrap().get_dict("Annots").unwrap();
        let first = boxes.unwrap().get_array(0).unwrap().unwrap();
        assert!(first.get_dict("AP").unwrap().is_some(), "page {page}");
    }
}

#[test]
fn a_new_entry_replaces_the_styled_copy_of_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let form = text_fields(
        "",
        "",
        &[(
            "grade",
            "72 700 300 720",
            "/FT /Tx /Ff 33554432 /V (Old) /RV (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Old</p></body>)",
        )],
    );
    let (handle, _, path) = open_handle(&dir, "Review.pdf", &form);
    set_field(&handle, 0, "grade", "94");
    save_handle(&handle, &path);
    let out = std::process::Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "94");
}

#[test]
fn a_new_entry_replaces_the_styled_copy_kept_by_each_place_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let old = "/RV (<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Old</p></body>)";
    let form = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 4 0 R >> >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [6 0 R 7 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        b"<< /FT /Tx /Ff 33554432 /T (grade) /V (Old) /Kids [6 0 R 7 0 R] >>".to_vec(),
        format!("<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 /Parent 5 0 R /Rect [72 700 300 720] {old} >>").into_bytes(),
        format!("<< /Type /Annot /Subtype /Widget /P 3 0 R /F 4 /Parent 5 0 R /Rect [72 600 300 620] {old} >>").into_bytes(),
    ]);
    let (handle, _, path) = open_handle(&dir, "Review.pdf", &form);
    set_field(&handle, 0, "grade", "94");
    save_handle(&handle, &path);
    let out = std::process::Command::new("pdftotext")
        .arg(&path)
        .arg("-")
        .output()
        .unwrap();
    let shown: Vec<_> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(shown, ["94", "94"]);
}

#[test]
fn windows_line_breaks_count_once() {
    let dir = tempfile::tempdir().unwrap();
    let form = text_fields(
        "",
        "",
        &[(
            "comments",
            "72 600 300 660",
            "/FT /Tx /Ff 4096 /DA (/Helv 0 Tf 0 g)",
        )],
    );
    let (handle, _, _) = open_handle(&dir, "Review.pdf", &form);
    let field = prev_pdf::worker::flatten(block_on(handle.markup(0)))
        .unwrap()
        .fields
        .remove(0);
    let lines = "one\ntwo\nthree\nfour\nfive";
    assert_eq!(
        field.text_size(&lines.replace('\n', "\r\n")),
        field.text_size(lines)
    );
    let height = |text: &str| {
        let mut mark = Annotation::new("box", Kind::FreeText, Rect::new(20., 20., 220., 30.));
        mark.contents = text.into();
        mark.fitted_text(Size::new(612., 792.)).height()
    };
    assert_eq!(height(&lines.replace('\n', "\r\n")), height(lines));
}

/// The form names no font that has these letters, so the Mac's own draw them
/// and stay out of the file.
#[test]
fn chinese_japanese_and_korean_entries_show_on_the_page() {
    use prev_pdf::geometry::PixelRect;
    let dir = tempfile::tempdir().unwrap();
    let ink_with = |words: &str| {
        let (handle, _, path) = open_handle(&dir, "form.pdf", &common::form_fixture());
        set_field(&handle, 0, "name", words);
        save_handle(&handle, &path);
        assert!(std::fs::metadata(&path).unwrap().len() < 20_000);
        let area = PixelRect {
            x: 0,
            y: 0,
            width: 612,
            height: 792,
        };
        let page = MupdfEngine.open(&path).unwrap().display(0).unwrap();
        let drawn = page.render(1.0, area).unwrap();
        let pixels = drawn.pixels.as_chunks::<4>().0.iter();
        pixels.filter(|px| px[..3].iter().all(|c| *c < 110)).count()
    };
    let empty = ink_with("");
    for words in ["안녕하세요", "你好世界", "こんにちは"] {
        let ink = ink_with(words) - empty;
        assert!(ink > 30, "{words}: {ink}");
    }
}

/// The added field names no style of its own: its form does, in a font the
/// first file has never heard of. Text typed later still needs both.
#[test]
fn a_field_from_another_form_keeps_its_font_and_size() {
    let mono = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] \
/DA (/Cour 9 Tf 0 g) /DR << /Font << /Cour 4 0 R >> /Encoding << /Own 6 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (code) /Rect [90 700 300 730] /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Encoding /BaseEncoding /WinAnsiEncoding >>".to_vec(),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "Ada.pdf", &graded_form("Ada", "91", false));
    insert_doc(&handle, 1, mono);
    save_handle(&handle, &path);

    let bytes = std::fs::read(&path).unwrap();
    let saved = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
    let form = (saved.catalog().unwrap())
        .get_dict("AcroForm")
        .unwrap()
        .unwrap();
    let style = |at: &mupdf::pdf::PdfObject| {
        let style = at.get_dict("DA").unwrap();
        style.map(|text| text.as_string().unwrap())
    };
    let resources = form.get_dict("DR").unwrap().unwrap();
    let fonts = resources.get_dict("Font").unwrap().unwrap();
    for font in ["Helv", "Cour"] {
        assert!(fonts.get_dict(font).unwrap().is_some(), "{font}");
    }
    assert!(resources.get_dict("Encoding").unwrap().is_some());
    assert_eq!(style(&form).as_deref(), Some("/Helv 12 Tf 0 g"));
    let fields = form.get_dict("Fields").unwrap().unwrap();
    let last = fields.len().unwrap() as i32 - 1;
    let code = fields.get_array(last).unwrap().unwrap();
    assert_eq!(style(&code).as_deref(), Some("/Cour 9 Tf 0 g"));
}

/// A `/V` in any letters.
fn answer(words: &str) -> String {
    let hex: String = words.encode_utf16().map(|c| format!("{c:04x}")).collect();
    format!("/V <feff{hex}>")
}

/// Two pages of fields, each given as its name, `/Rect` and anything extra.
/// `/AP << /N 7 0 R >>` is a picture that reads OLD, 8 an empty one, 9 a list
/// with its first entry in white on black.
fn two_page_form(catalog: &str, form: &str, pages: [&[(&str, &str, String)]; 2]) -> Vec<u8> {
    let ids = |from: usize, n: usize| -> String {
        (from..from + n).map(|i| format!("{i} 0 R ")).collect()
    };
    let first = ids(10, pages[0].len());
    let second = ids(10 + pages[0].len(), pages[1].len());
    let page = |ids: &str| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R /Resources << >> /Annots [{ids}] >>").into_bytes()
    };
    let look = |words: &str| {
        let head = "/Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << /Font << /Helv 5 0 R >> >>";
        stream_object(head, words.as_bytes())
    };
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} /AcroForm << {form} /Fields [{first}{second}] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>").into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(&first),
        page(&second),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        stream_object("", b""),
        look("BT /Helv 12 Tf 4 6 Td (OLD) Tj ET"),
        look(""),
        look("0 10 200 10 re f BT 1 g /Helv 8 Tf 4 12 Td (Red) Tj 0 g 0 -10 Td (Blue) Tj ET"),
    ];
    for (i, fields) in pages.iter().enumerate() {
        objects.extend(fields.iter().map(|(name, rect, extra)| {
            format!("<< /Type /Annot /Subtype /Widget /P {} 0 R /F 4 /T ({name}) /Rect [{rect}] {extra} >>", i + 3).into_bytes()
        }));
    }
    assemble_pdf(&objects)
}

/// The dark points of a saved page inside a `/Rect`, from its top left corner.
fn ink(path: &std::path::Path, page: usize, rect: &str) -> Vec<(f32, f32)> {
    let edges: Vec<f32> = rect.split(' ').map(|n| n.parse().unwrap()).collect();
    let (width, height) = (edges[2] - edges[0], edges[3] - edges[1]);
    let area = prev_pdf::geometry::PixelRect {
        x: (edges[0] * 4.) as i32,
        y: ((792. - edges[3]) * 4.) as i32,
        width: (width * 4.) as u32,
        height: (height * 4.) as u32,
    };
    let shown = MupdfEngine.open(path).unwrap().display(page).unwrap();
    let drawn = shown.render(4.0, area).unwrap();
    let pixels = drawn.pixels.as_chunks::<4>().0.iter().enumerate();
    pixels
        .filter(|(_, px)| px[..3].iter().all(|c| *c < 110))
        .map(|(i, _)| {
            (
                (i as u32 % area.width) as f32 / 4.,
                (i as u32 / area.width) as f32 / 4.,
            )
        })
        .collect()
}

fn text_of(path: &std::path::Path) -> String {
    let out = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap()
}

fn flat_copy(handle: &DocumentHandle, dir: &tempfile::TempDir) -> std::path::PathBuf {
    let flat = dir.path().join("flat.pdf");
    let options = ExportOptions {
        marks: Marks::Flatten,
        ..ExportOptions::default()
    };
    harness::export_handle(handle, options, &flat);
    flat
}

/// Letters that only another font has took a way of their own, on which one
/// line had no size, or started too low.
#[test]
fn one_line_answers_in_letters_of_any_font_are_drawn_whole() {
    let dir = tempfile::tempdir().unwrap();
    let style = "/DS (font: Helvetica,sans-serif 12.0pt; text-align:left; color:#000000)";
    for (size, style) in [(0, ""), (12, ""), (0, style), (12, style)] {
        let field = |kind: &str| format!("{kind} /DA (/Helv {size} Tf 0 g) {style}");
        let kinds = [
            ("line", "72 700 272 720", field("/FT /Tx")),
            ("tall", "72 640 272 680", field("/FT /Tx")),
            ("right", "72 600 272 620", field("/FT /Tx /Q 2")),
            (
                "choice",
                "72 560 272 580",
                field("/FT /Ch /Ff 393216 /Opt [(One)]"),
            ),
            (
                "comb",
                "72 520 272 540",
                field("/FT /Tx /Ff 16777216 /MaxLen 10"),
            ),
        ];
        let (handle, _, path) =
            open_handle(&dir, "form.pdf", &two_page_form("", "", [&kinds, &[]]));
        for (name, ..) in &kinds {
            set_field(&handle, 0, name, "gyp ✓ ≤₂");
        }
        save_handle(&handle, &path);
        assert_eq!(text_of(&path).matches('≤').count(), kinds.len());
        for (name, rect, _) in &kinds {
            let ink = ink(&path, 0, rect);
            let edge = |at: fn(&(f32, f32)) -> f32, start: f32, pick: fn(f32, f32) -> f32| {
                ink.iter().map(at).fold(start, pick)
            };
            let (top, bottom) = (edge(|p| p.1, 99., f32::min), edge(|p| p.1, 0., f32::max));
            let middle = if *name == "tall" { 20. } else { 10. };
            assert!(
                top >= 1. && bottom <= 2. * middle - 1.,
                "{name} {size}: {top} to {bottom}"
            );
            assert!(
                top < middle - 3. && bottom > middle + 3.,
                "{name} {size}: {top} to {bottom}"
            );
            let (left, right) = (edge(|p| p.0, 999., f32::min), edge(|p| p.0, 0., f32::max));
            assert!(
                right - left > 40. && left >= 1. && right <= 199.,
                "{name} {size}: {left} to {right}"
            );
        }
    }
    // As wide as the box, down to the last word.
    let line = ("line", "72 700 272 720", "/FT /Tx".to_owned());
    let (handle, _, path) = open_handle(&dir, "form.pdf", &two_page_form("", "", [&[line], &[]]));
    set_field(&handle, 0, "line", "Łukasz → CO₂ and H₂O ✓ gyp jumps");
    save_handle(&handle, &path);
    let ink = ink(&path, 0, "72 700 272 720");
    assert!(ink.iter().any(|p| p.0 > 180.) && ink.iter().all(|p| p.0 < 199.));
    assert!(text_of(&path).contains("gyp jumps"));
}

/// A form can say that a field holds two billion letters, each in its own cell.
#[test]
fn an_answer_shows_though_its_cells_are_too_narrow_to_be_any() {
    let dir = tempfile::tempdir().unwrap();
    for answer in ["Grade 90", "Grade ≤ 90"] {
        for most in [5000, i32::MAX] {
            let comb = format!("/FT /Tx /Ff 16777216 /MaxLen {most} /DA (/Helv 12 Tf 0 g)");
            let form = two_page_form("", "", [&[("comb", "72 520 272 540", comb)], &[]]);
            let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
            set_field(&handle, 0, "comb", answer);
            save_handle(&handle, &path);
            let ink = ink(&path, 0, "72 520 272 540");
            let left = ink.iter().map(|p| p.0).fold(999., f32::min);
            let right = ink.iter().map(|p| p.0).fold(0., f32::max);
            assert!(right - left > 40., "{answer} {most}: {left} to {right}");
        }
    }
}

/// The letters around a sign decide its encoding. These have no `≤`, and a dot
/// took its place.
#[test]
fn a_text_box_shows_signs_its_letters_lack() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _, path) = open_handle(&dir, "form.pdf", &two_page_form("", "", [&[], &[]]));
    let mut mark = Annotation::new("box", Kind::FreeText, Rect::new(60., 60., 300., 100.));
    mark.contents = "≤ 5 g, α × β".into();
    harness::edit_doc(&handle, 0, Edit::Add(mark, None));
    save_handle(&handle, &path);
    assert_eq!(text_of(&path).trim(), "≤ 5 g, α × β");
}

#[test]
fn filling_one_field_keeps_every_other_answer_in_sight() {
    let dir = tempfile::tempdir().unwrap();
    let old = |kind: &str, words: &str| format!("{kind} {} /AP << /N 7 0 R >>", answer(words));
    let others = [
        // Drawing the fields after it must not bring its code (1) into sight.
        (
            "coded",
            "72 540 272 560",
            old("/FT /Ch /Ff 131072 /Opt [[(1) <feffd83dde00>]]", "1"),
        ),
        ("gas", "72 700 272 720", old("/FT /Tx", "CO₂")),
        (
            "done",
            "72 660 272 680",
            old("/FT /Ch /Ff 131072 /Opt [(One)]", "✓"),
        ),
        ("name", "72 620 272 640", old("/FT /Tx", "שלום")),
        (
            "mood",
            "72 580 272 600",
            old("/FT /Ch /Ff 131072 /Opt [(One)]", "😀"),
        ),
    ];
    let first = ("first", "72 700 272 720", "/FT /Tx".to_owned());
    let form = two_page_form("", "/NeedAppearances true", [&[first], &others]);
    let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
    let flat = flat_copy(&handle, &dir);
    set_field(&handle, 0, "first", "Ada");
    save_handle(&handle, &path);
    for (name, rect, _) in &others {
        assert!(ink(&path, 1, rect).len() > 100, "{name}");
    }
    // No font here has the last three, so they keep the picture they came with.
    let shown = ["Ada", "CO₂", "✓", "OLD", "OLD", "OLD"];
    assert!(
        text_of(&path).split_whitespace().eq(shown),
        "{}",
        text_of(&path)
    );
    assert!(
        text_of(&flat)
            .split_whitespace()
            .eq(shown[1..].iter().copied()),
        "{}",
        text_of(&flat)
    );
    // Filled in anew, they must not go on showing the old answer.
    set_field(&handle, 1, "name", "שלום רב");
    set_field(&handle, 1, "mood", "😀😀");
    save_handle(&handle, &path);
    assert_eq!(text_of(&path).matches("OLD").count(), 1);
}

/// Most forms name a language, and few of them Chinese.
#[test]
fn chinese_names_show_in_a_form_of_any_language() {
    let dir = tempfile::tempdir().unwrap();
    for language in ["", "/Lang (en-US)", "/Lang (ja)"] {
        let field = || ("name", "72 700 272 720", "/FT /Tx".to_owned());
        let there = (
            "there",
            "72 660 272 680",
            format!("/FT /Tx {}", answer("刘们")),
        );
        let form = two_page_form(language, "/NeedAppearances true", [&[field()], &[there]]);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
        set_field(&handle, 0, "name", "张伟");
        save_handle(&handle, &path);
        assert!(ink(&path, 0, "72 700 272 720").len() > 200, "{language}");
        let both = ink(&path, 1, "72 660 272 680");
        assert!(
            both.iter().any(|p| p.0 < 16.) && both.iter().any(|p| p.0 > 20.),
            "{language}"
        );
    }
    // Japanese and Korean ones keep the fonts they had.
    for (name, font) in [("山田", "/Mincho"), ("김민수", "/Batang")] {
        let field = ("name", "72 700 272 720", "/FT /Tx".to_owned());
        let form = two_page_form("/Lang (en-US)", "", [&[field], &[]]);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
        set_field(&handle, 0, "name", name);
        save_handle(&handle, &path);
        assert!(qpdf_whole_file(&path).contains(font), "{name}");
    }
}

/// Without a language, the name of the font a field asks for tells it.
#[test]
fn the_font_of_a_field_tells_the_language_of_its_letters() {
    let dir = tempfile::tempdir().unwrap();
    for (asked, drawn) in [
        ("MS-Mincho", "/Mincho"),
        ("MS-Gothic", "/Mincho"),
        ("SimSun", "/Song"),
        ("PMingLiU", "/Ming"),
        ("BatangChe", "/Batang"),
        ("Helv", "/Song"),
    ] {
        let style = format!("/FT /Tx /DA (/{asked} 12 Tf 0 g)");
        let field = ("name", "72 700 272 720", style);
        let form = two_page_form("", "", [&[field], &[]]);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
        set_field(&handle, 0, "name", "日本語");
        save_handle(&handle, &path);
        let file = qpdf_whole_file(&path);
        assert!(file.contains(&format!("{drawn} 12 Tf")), "{asked}");
        assert!(ink(&path, 0, "72 700 272 720").len() > 200, "{asked}");
        set_field(&handle, 0, "name", "张伟");
        save_handle(&handle, &path);
        assert!(ink(&path, 0, "72 700 272 720").len() > 200, "{asked}");
    }

    let caption = answer("张伟").replace("/V", "/Contents");
    let line = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Lang (en-US) >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << >> /Annots [4 0 R] >>"
            .to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Line /P 3 0 R /C [1 0 0] /Cap true /L [72 500 372 500] \
/Rect [72 480 372 520] {caption} >>"
        )
        .into_bytes(),
    ]);
    let path = dir.path().join("line.pdf");
    std::fs::write(&path, line).unwrap();
    assert!(ink(&path, 0, "72 480 372 520").len() > 200);
}

/// Some names have a letter beyond the first 65,536. It garbled what followed.
#[test]
fn rare_letters_of_names_are_drawn_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let name = "𠮷田さん";
    let read = |path: &std::path::Path| -> String {
        text_of(path)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    };
    let kinds = [
        ("line", "72 700 272 720", "/FT /Tx".to_owned()),
        ("lines", "72 640 272 680", "/FT /Tx /Ff 4096".to_owned()),
        (
            "choice",
            "72 600 272 620",
            "/FT /Ch /Ff 393216 /Opt [(One)]".to_owned(),
        ),
        (
            "comb",
            "72 560 272 580",
            "/FT /Tx /Ff 16777216 /MaxLen 10".to_owned(),
        ),
    ];
    let (handle, _, path) = open_handle(&dir, "form.pdf", &two_page_form("", "", [&kinds, &[]]));
    for (field, ..) in &kinds {
        set_field(&handle, 0, field, name);
    }
    save_handle(&handle, &path);
    assert_eq!(read(&path), name.repeat(kinds.len()));
    for (field, rect, _) in &kinds {
        assert!(ink(&path, 0, rect).len() > 200, "{field}");
    }

    let mut mark = Annotation::new(new_id(), Kind::FreeText, Rect::new(72., 400., 472., 440.));
    mark.style.font_size = 20.;
    mark.runs = vec![TextRun {
        text: "𠮷田ｱｲｳ".into(),
        bold: true,
        ..TextRun::default()
    }];
    mark.contents = prev_pdf::rich::plain(&mark.runs);
    let (handle, _, _) = open_handle(&dir, "box.pdf", &two_page_form("", "", [&[], &[]]));
    harness::edit_doc(&handle, 0, Edit::Add(mark, None));
    let flat = flat_copy(&handle, &dir);
    assert_eq!(read(&flat), "𠮷田ｱｲｳ");
    let shown = MupdfEngine.open(&flat).unwrap().display(0).unwrap();
    let text = shown.text().unwrap();
    let left = |letter: char| {
        let mut letters = text.lines.iter().flat_map(|line| &line.chars);
        let found = letters.find(|c| c.character == letter);
        found.expect("the letter").quad.bounds().x0
    };
    let step = left('ｲ') - left('ｱ');
    assert!((6.0..15.).contains(&step), "{step}");
}

/// Such a form's pictures can be empty or old. A flat copy has nothing else.
#[test]
fn a_flat_copy_shows_the_answers_and_not_old_pictures_of_them() {
    let dir = tempfile::tempdir().unwrap();
    let field = |kind: &str, words: &str, look: usize| {
        format!("{kind} {} /AP << /N {look} 0 R >>", answer(words))
    };
    let tick = "/FT /Btn /V /Yes /AS /Yes /AP << /N << /Yes 8 0 R /Off 8 0 R >> >>";
    let first = [
        ("old", "72 700 272 720", field("/FT /Tx", "Zeta", 7)),
        ("empty", "72 660 272 680", field("/FT /Tx", "CO₂", 8)),
        ("tick", "72 620 92 640", tick.to_owned()),
    ];
    let second = [
        (
            "choice",
            "72 700 272 720",
            field("/FT /Ch /Ff 131072 /Opt [(One) (Two)]", "Two", 7),
        ),
        (
            "list",
            "72 600 272 680",
            field("/FT /Ch /Opt [(Red) (Blue)]", "Red", 9),
        ),
    ];
    let form = two_page_form("", "/NeedAppearances true", [&first, &second]);
    let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
    let flat = flat_copy(&handle, &dir);
    let words = text_of(&flat);
    let shown: Vec<_> = words.split_whitespace().collect();
    assert_eq!(shown, ["Zeta", "CO₂", "✓", "Two", "Red", "Blue"]);
    assert!(ink(&flat, 0, "72 620 92 640").len() > 100);
    // The list still shows which entry was chosen.
    assert!(ink(&flat, 1, "72 600 272 680").len() > 100_000);
    // The form itself stays as it was.
    assert_eq!(std::fs::read(&path).unwrap(), form);
    set_field(&handle, 0, "old", "Eta");
    save_handle(&handle, &path);
    assert_eq!(cove_fields(&handle, 0)[0].1, "Eta");
}

#[test]
fn a_drop_down_in_two_places_shows_its_code_in_neither() {
    let dir = tempfile::tempdir().unwrap();
    for apart in [false, true] {
        let page = |ids: &str| {
            format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 9 0 R /Resources << >> /Annots [{ids}] >>")
                .into_bytes()
        };
        let place = |page: usize, rect: &str| {
            format!("<< /Type /Annot /Subtype /Widget /Parent 6 0 R /P {page} 0 R /F 4 /Rect [{rect}] >>")
                .into_bytes()
        };
        let form = assemble_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /DA (/Helv 0 Tf 0 g) \
/DR << /Font << /Helv 5 0 R >> >> >> >>"
                .to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
            page(if apart { "7 0 R" } else { "7 0 R 8 0 R" }),
            page(if apart { "8 0 R" } else { "" }),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
            b"<< /FT /Ch /Ff 131072 /T (mood) /Opt [[(1) <feffd83dde00>] [(2) (Two)]] \
/Kids [7 0 R 8 0 R] >>"
                .to_vec(),
            place(3, "72 700 272 720"),
            place(if apart { 4 } else { 3 }, "72 600 272 620"),
            stream_object("", b""),
        ]);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
        for (code, shown) in [("2", 2), ("1", 0), ("2", 2)] {
            set_field(&handle, 0, "mood", code);
            save_handle(&handle, &path);
            let words = text_of(&path);
            assert!(!words.contains(code), "{apart} {code}: {words}");
            assert_eq!(words.matches("Two").count(), shown, "{apart} {code}");
            assert_eq!(cove_fields(&handle, 0)[0].1, code);
            assert_eq!(pdftk_fields(&path, true)[0].1, code);
        }
    }
}

#[test]
fn a_flat_copy_shows_the_chosen_one_of_two_entries_with_one_code() {
    let dir = tempfile::tempdir().unwrap();
    for (chosen, shown) in [
        ("/I [1]", "Fair"),
        ("/I [0]", "Good"),
        ("/I [2]", "Good"),
        ("", "Good"),
    ] {
        let options = "/FT /Ch /Ff 131072 /Opt [[(1) (Good)] [(1) (Fair)] [(2) (Poor)]]";
        let field = format!("{options} /V (1) {chosen} /AP << /N 7 0 R >>");
        let field = ("mark", "72 700 272 720", field);
        let form = two_page_form("", "/NeedAppearances true", [&[field], &[]]);
        let (handle, _, path) = open_handle(&dir, "form.pdf", &form);
        assert_eq!(text_of(&flat_copy(&handle, &dir)).trim(), shown, "{chosen}");
        assert_eq!(std::fs::read(&path).unwrap(), form);
    }
}

#[test]
fn an_untouched_form_that_asks_for_its_pictures_shows_the_word_of_a_drop_down() {
    let dir = tempfile::tempdir().unwrap();
    let rect = "72 700 272 720";
    let form = |entries: &str| {
        let field = ("diet", rect, format!("/FT /Ch /Ff 131072 {entries}"));
        two_page_form("", "/NeedAppearances true", [&[field], &[]])
    };
    let drawn = |entries: &str| {
        let path = dir.path().join("untouched.pdf");
        std::fs::write(&path, form(entries)).unwrap();
        ink(&path, 0, rect)
    };
    for (entries, word) in [
        ("/Opt [[(1) (Protein)] [(2) (Fat)]] /V (2)", "Fat"),
        ("/Opt [[(1) (2)] [(2) (1)]] /V (2)", "1"),
        ("/Opt [[(1) (Good)] [(1) (Fair)]] /V (1) /I [1]", "Fair"),
        ("/Opt [[(1) (Good)] [(1) (Fair)]] /V (1) /I [7]", "Good"),
        ("/Opt [[(1) (Good)]] /V (Other)", "Other"),
    ] {
        let plain = drawn(&format!("/Opt [({word})] /V ({word})"));
        assert!(!plain.is_empty());
        assert_eq!(drawn(entries), plain, "{entries}");
    }
    let turned = form("/Opt [[(1) (2)] [(2) (1)]] /V (2)");
    let (handle, _, path) = open_handle(&dir, "form.pdf", &turned);
    set_field(&handle, 0, "diet", "1");
    save_handle(&handle, &path);
    assert_eq!(text_of(&path).trim(), "2");
    assert_eq!(pdftk_fields(&path, true)[0].1, "1");
}
