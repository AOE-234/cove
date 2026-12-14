//! Wish 174: pages added from one form PDF to another keep form fields of
//! their own. Fields that share a name are one field to Preview, Acrobat
//! and pdftk, which show one value in all of them, so a grade typed on one
//! student's page would show on every student's page once the file left
//! Cove. Each saved file is read back with pdftk, which does not use MuPDF.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use futures::executor::block_on;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, Edit, Opened, PageEdit, flatten};

fn open(dir: &tempfile::TempDir, name: &str, bytes: &[u8]) -> (DocumentHandle, PathBuf) {
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(_) => (handle, path),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

fn save(handle: &DocumentHandle, path: &Path) {
    let target = path.to_owned();
    flatten(block_on(handle.save(Box::new(move |bytes| {
        std::fs::write(&target, bytes).map_err(|error| error.to_string())
    }))))
    .unwrap();
}

fn insert(handle: &DocumentHandle, at: usize, bytes: Vec<u8>) {
    flatten(block_on(handle.pages(PageEdit::Insert {
        at,
        bytes: Arc::new(bytes),
    })))
    .unwrap();
}

/// One student's graded form: a page headed with the student's name and a
/// text field `grade` holding `grade`, under a container `page1` when
/// `nested` (as the IRS's forms keep theirs), with its look drawn.
fn graded(student: &str, grade: &str, nested: bool) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 72 700 Td ({student}) Tj ET\n");
    let (fields, parent, container) = if nested {
        (
            "[7 0 R]",
            " /Parent 7 0 R",
            b"<< /T (page1) /Kids [6 0 R] >>".to_vec(),
        )
    } else {
        ("[6 0 R]", "", b"<< >>".to_vec())
    };
    common::assemble_pdf(&[
        // 1
        format!(
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields {fields} \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
        )
        .into_bytes(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", content.as_bytes()),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6: the grade
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V ({grade}){parent} \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 /AP << /N 8 0 R >> >>"
        )
        .into_bytes(),
        // 7: the container, when nested
        container,
        // 8: the grade's look
        common::stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 120 30] \
/Resources << /Font << /Helv 5 0 R >> >>",
            format!("/Tx BMC BT /Helv 16 Tf 2 8 Td ({grade}) Tj ET EMC").as_bytes(),
        ),
    ])
}

/// Two pages that already share one field name, as a file combined by an
/// earlier Cove did: `grade` is "A" on the first page and "B" on the
/// second, two fields of one name.
fn combined_before() -> Vec<u8> {
    common::assemble_pdf(&[
        // 1
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        // 2
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 >>".to_vec(),
        // 3
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
        // 4
        common::stream_object("", b""),
        // 5
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        // 6
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (A) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        // 7
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /V (B) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 8 0 R /F 4 >>"
            .to_vec(),
        // 8
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [7 0 R] >>"
            .to_vec(),
    ])
}

/// The form fields in the file at `path` as pdftk reads them: each
/// field's full name and value, in the file's order.
fn pdftk_fields(path: &Path) -> Vec<(String, String)> {
    let out = Command::new("pdftk")
        .arg(path)
        .args(["dump_data_fields_utf8"])
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk could not read {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    text.split("---")
        .filter_map(|block| {
            let mut name = None;
            let mut value = String::new();
            let mut terminal = false;
            for line in block.lines() {
                if let Some(rest) = line.strip_prefix("FieldName: ") {
                    name = Some(rest.to_owned());
                } else if let Some(rest) = line.strip_prefix("FieldValue: ") {
                    value = rest.to_owned();
                } else if line.starts_with("FieldType: ") {
                    terminal = true;
                }
            }
            name.filter(|_| terminal).map(|name| (name, value))
        })
        .collect()
}

fn qpdf_check(path: &Path) {
    let out = Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        out.status.success(),
        "qpdf --check: {}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// Every page's fields as Cove reads them: (name, value).
fn cove_fields(handle: &DocumentHandle, page: usize) -> Vec<(String, String)> {
    flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .map(|field| (field.name, field.value))
        .collect()
}

fn set(handle: &DocumentHandle, page: usize, name: &str, value: &str) {
    let id = flatten(block_on(handle.markup(page)))
        .unwrap()
        .fields
        .into_iter()
        .find(|field| field.name == name)
        .unwrap_or_else(|| panic!("no field {name} on page {page}"))
        .id;
    flatten(block_on(handle.edit(
        page,
        Edit::SetField {
            id,
            value: value.into(),
        },
    )))
    .unwrap();
}

/// Ada's form gets Bo's added at the end, Cy's before Ada's page and Di's
/// added again at the end, as dropped files or windows, or pasted pages,
/// go in. Saved and read back by pdftk, each of the four grades is a field
/// of its own name holding its own student's grade, and qpdf finds the file
/// sound. A grade typed on Bo's page afterwards changes Bo's only.
#[test]
fn pages_added_from_the_same_form_keep_fields_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Ada", "91", false));
    insert(&handle, 1, graded("Bo", "84", false));
    insert(&handle, 0, graded("Cy", "77", false));
    insert(&handle, 3, graded("Di", "65", false));
    // Pages: Cy, Ada, Bo, Di.
    let names: Vec<Vec<(String, String)>> = (0..4).map(|page| cove_fields(&handle, page)).collect();
    assert_eq!(
        names,
        [
            vec![("grade_3".to_owned(), "77".to_owned())],
            vec![("grade".to_owned(), "91".to_owned())],
            vec![("grade_2".to_owned(), "84".to_owned())],
            vec![("grade_4".to_owned(), "65".to_owned())],
        ]
        .map(|page| page.into_iter().collect::<Vec<_>>()),
        "Cove reads each page's own field (renamed in the order added)"
    );
    save(&handle, &path);
    qpdf_check(&path);
    let mut fields = pdftk_fields(&path);
    fields.sort();
    assert_eq!(
        fields,
        [
            ("grade".to_owned(), "91".to_owned()),
            ("grade_2".to_owned(), "84".to_owned()),
            ("grade_3".to_owned(), "77".to_owned()),
            ("grade_4".to_owned(), "65".to_owned()),
        ],
        "pdftk finds four fields of four names, each with its own grade"
    );

    // A grade typed on Bo's page reaches Bo's field alone.
    set(&handle, 2, "grade_2", "B+");
    save(&handle, &path);
    let mut fields = pdftk_fields(&path);
    fields.sort();
    assert_eq!(
        fields,
        [
            ("grade".to_owned(), "91".to_owned()),
            ("grade_2".to_owned(), "B+".to_owned()),
            ("grade_3".to_owned(), "77".to_owned()),
            ("grade_4".to_owned(), "65".to_owned()),
        ]
    );
    // Opened afresh, the names and grades are as saved.
    let (again, _) = open(
        &tempfile::tempdir().unwrap(),
        "again.pdf",
        &std::fs::read(&path).unwrap(),
    );
    assert_eq!(
        cove_fields(&again, 2),
        [("grade_2".to_owned(), "B+".to_owned())]
    );
}

/// A form keeping its fields under a container (`page1.grade`) gets the
/// container renamed, and the fields under it follow: `page1_2.grade`.
/// Its look (appearance stream) comes along unchanged.
#[test]
fn fields_under_a_container_follow_the_container_new_name() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "Ada.pdf", &graded("Ada", "91", true));
    insert(&handle, 1, graded("Bo", "84", true));
    assert_eq!(
        cove_fields(&handle, 1),
        [("page1_2.grade".to_owned(), "84".to_owned())]
    );
    save(&handle, &path);
    qpdf_check(&path);
    let mut fields = pdftk_fields(&path);
    fields.sort();
    assert_eq!(
        fields,
        [
            ("page1.grade".to_owned(), "91".to_owned()),
            ("page1_2.grade".to_owned(), "84".to_owned()),
        ]
    );
    // qpdf, writing every stream out uncompressed, finds both grades'
    // drawn looks.
    let out = Command::new("qpdf")
        .args(["--qdf", "--object-streams=disable"])
        .arg(&path)
        .arg("-")
        .output()
        .expect("run qpdf");
    let plain = String::from_utf8_lossy(&out.stdout);
    for grade in ["(91) Tj", "(84) Tj"] {
        assert!(plain.contains(grade), "the look drawing {grade} is kept");
    }
}

/// A file that already shares one name between two pages' fields, as one
/// combined by an earlier Cove did, opens with each page's own grade, and a
/// grade typed on one page changes only that page's field. Adding a page
/// of the same form to it gives that page a name of its own too.
#[test]
fn an_older_combined_file_keeps_each_grade() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "older.pdf", &combined_before());
    assert_eq!(
        cove_fields(&handle, 0),
        [("grade".to_owned(), "A".to_owned())]
    );
    assert_eq!(
        cove_fields(&handle, 1),
        [("grade".to_owned(), "B".to_owned())]
    );
    let id = flatten(block_on(handle.markup(1))).unwrap().fields[0].id;
    flatten(block_on(handle.edit(
        1,
        Edit::SetField {
            id,
            value: "B-".into(),
        },
    )))
    .unwrap();
    insert(&handle, 2, graded("Cy", "77", false));
    save(&handle, &path);
    qpdf_check(&path);
    let reopened = MupdfEngine.open(&path).unwrap();
    let value = |page| reopened.fields(page).unwrap()[0].value.clone();
    assert_eq!([value(0), value(1), value(2)], ["A", "B-", "77"]);
    let names: Vec<String> = (0..3)
        .map(|page| reopened.fields(page).unwrap()[0].name.clone())
        .collect();
    assert_eq!(names, ["grade", "grade", "grade_2"]);
}

/// Pages pasted into their own document (the copy of a page with a radio
/// group, a checkbox, a drop-down and a text field) get fields of their own:
/// turning on a radio button on the copy leaves the original's group alone.
#[test]
fn a_page_pasted_into_its_own_form_gets_fields_of_its_own() {
    use prev_pdf::annotation::FieldKind;
    let dir = tempfile::tempdir().unwrap();
    let (handle, path) = open(&dir, "form.pdf", &common::form_fixture());
    let bytes = flatten(block_on(handle.extract(vec![0]))).unwrap();
    insert(&handle, 1, bytes);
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
    flatten(block_on(handle.edit(
        1,
        Edit::SetField {
            id: radio.id,
            value: radio.on_value.clone().unwrap(),
        },
    )))
    .unwrap();
    save(&handle, &path);
    qpdf_check(&path);
    let fields = pdftk_fields(&path);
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
