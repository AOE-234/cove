//! Pages added from one form PDF to another keep form fields of
//! their own so a grade typed on one student's page never leaks to another.
//! Each saved file is read back with pdftk, which does not use MuPDF.

use crate::common::{self, assemble_pdf, stream_object};
use crate::harness::{
    self, cove_fields, graded_form, insert_doc, open_handle, owned_pairs, pdftk_fields, qpdf_check,
    qpdf_whole_file, save_handle, set_field,
};

use futures::executor::block_on;
use prev_pdf::annotation::FieldKind;
use prev_pdf::engine::Engine;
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
