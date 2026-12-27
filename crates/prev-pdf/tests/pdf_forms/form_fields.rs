//! Pages added from one form PDF to another keep form fields of
//! their own so a grade typed on one student's page never leaks to another.
//! Each saved file is read back with pdftk, which does not use MuPDF.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    self, cove_fields, graded_form, insert_doc, open_handle, owned_pairs, pdftk_fields, qpdf_check,
    qpdf_whole_file, save_handle, set_field,
};

use futures::executor::block_on;
use prev_pdf::annotation::{Annotation, FieldKind, Kind};
use prev_pdf::engine::Engine;
use prev_pdf::geometry::{Rect, Size};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{Edit, flatten};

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
