//! Wish 174: graded forms added to one another in Cove, by every way
//! pages go in (a file dropped on Add to This PDF, a file dropped between
//! pages, Insert Pages), keep a field of their own per grade. Headless,
//! through the real app and document threads; the saved file is read back
//! with qpdf and pdftk, which do not use MuPDF, as Preview and other PDF
//! apps would read it.
use super::*;
use crate::app::save_tests::{Driver, isolate_stores};
use prev::drag::{Action as DragAction, Dropped};
use prev::pdf::viewer::editing::AgentEdit;
use prev::pdf::window::DropTarget;
use std::process::Command;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);

/// A two-page graded form for `student`: each page headed with the
/// student's name and page, with a text field `grade1` / `grade2` holding
/// that page's grade.
fn graded(student: &str, grades: [&str; 2]) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".to_vec(),
    ];
    let stream = |text: String| {
        let mut body = format!("<< /Length {} >>\nstream\n", text.len()).into_bytes();
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(b"\nendstream");
        body
    };
    // 3, 4: page one and its text; 5: the font; 6: its grade.
    objects.push(
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>"
            .to_vec(),
    );
    objects.push(stream(format!(
        "BT /F1 24 Tf 72 700 Td ({student} page 1) Tj ET"
    )));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.push(
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade1) /V ({}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 3 0 R /F 4 >>",
            grades[0]
        )
        .into_bytes(),
    );
    // 7, 8: page two and its text; 9: its grade.
    objects.push(
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 8 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [9 0 R] >>"
            .to_vec(),
    );
    objects.push(stream(format!(
        "BT /F1 24 Tf 72 700 Td ({student} page 2) Tj ET"
    )));
    objects.push(
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade2) /V ({}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P 7 0 R /F 4 >>",
            grades[1]
        )
        .into_bytes(),
    );
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Each field in the file at `path` as qpdf reads it: (full name, page
/// counted from 1, value).
fn qpdf_fields(path: &Path) -> Vec<(String, u64, String)> {
    let out = Command::new("qpdf")
        .args(["--json=2", "--json-key=acroform"])
        .arg(path)
        .output()
        .expect("run qpdf");
    assert!(
        out.status.success(),
        "qpdf: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    json["acroform"]["fields"]
        .as_array()
        .expect("qpdf lists the form's fields")
        .iter()
        .map(|field| {
            (
                field["fullname"].as_str().unwrap_or_default().to_owned(),
                field["pageposfrom1"].as_u64().unwrap_or_default(),
                // qpdf's JSON marks text strings with a "u:" prefix.
                field["value"]
                    .as_str()
                    .unwrap_or_default()
                    .trim_start_matches("u:")
                    .to_owned(),
            )
        })
        .collect()
}

/// The full names pdftk finds in the file at `path`.
fn pdftk_names(path: &Path) -> Vec<String> {
    let out = Command::new("pdftk")
        .arg(path)
        .arg("dump_data_fields_utf8")
        .output()
        .expect("run pdftk");
    assert!(
        out.status.success(),
        "pdftk: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix("FieldName: ").map(str::to_owned))
        .collect()
}

/// Each page's form fields as Cove's document thread holds them, the
/// fields Cove shows and types into on that page.
fn page_fields(driver: &Driver, id: window::Id) -> Vec<Vec<prev_pdf::annotation::Field>> {
    let viewer = driver.pdf(id).unwrap().viewer().unwrap();
    (0..viewer.page_count())
        .map(|page| {
            prev_pdf::worker::flatten(iced::futures::executor::block_on(
                viewer.handle.markup(page),
            ))
            .unwrap()
            .fields
        })
        .collect()
}

fn settled(driver: &Driver, id: window::Id, pages: usize) -> bool {
    driver
        .pdf(id)
        .and_then(PdfWindow::viewer)
        .is_some_and(|viewer| viewer.page_count() == pages && !viewer.page_change_pending())
}

/// Ada's graded form gets Bo's dropped on Add to This PDF (at the end), Cy's
/// dropped between pages (first) and Di's added with Insert Pages. A grade
/// is then typed on Bo's first page and the file saved. Read back by qpdf
/// and pdftk, every field has a name of its own, each page holds its own
/// student's grades, and the typed grade is on Bo's page alone.
#[test]
fn graded_forms_added_by_every_route_keep_their_own_grades() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let students = [
        ("Ada", ["91", "88"]),
        ("Bo", ["84", "80"]),
        ("Cy", ["77", "79"]),
        ("Di", ["65", "70"]),
    ];
    let paths: Vec<PathBuf> = students
        .iter()
        .map(|(name, grades)| {
            let path = root.join(format!("{name}.pdf"));
            std::fs::write(&path, graded(name, *grades)).unwrap();
            path
        })
        .collect();
    let mut driver = Driver::new();
    let id = driver.open(&paths[0]);
    let doc = driver.prev.doc(id);
    let drop = |driver: &mut Driver, path: &Path, target: DropTarget| {
        let (task, left, taken) = driver.prev.pdf_mut(doc).unwrap().drop_in_with_target(
            200.0,
            200.0,
            Dropped::Files(vec![path.to_path_buf()]),
            DragAction::Copy,
            false,
            target,
        );
        assert!(taken && left.is_empty(), "the drop is taken");
        driver.add(task.map(move |message| Message::Pdf(doc, message)));
    };

    // A file dropped on Add to This PDF: Bo at the end.
    drop(&mut driver, &paths[1], DropTarget::AddToThisPdf);
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 4)));
    // A file dropped between pages: Cy first.
    drop(&mut driver, &paths[2], DropTarget::PagesGap(0));
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 6)));
    // Insert Pages: Di.
    driver.send(Message::Pdf(
        doc,
        pdf_window::Message::InsertChosen(Ok(vec![paths[3].clone()])),
    ));
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 8)));

    // Every page's grades, as Cove reads them: eight fields of eight names.
    let pages = page_fields(&driver, id);
    assert!(pages.iter().all(|fields| fields.len() == 1), "{pages:?}");
    let mut names: Vec<&str> = pages.iter().map(|fields| fields[0].name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        8,
        "eight fields of eight names in Cove: {pages:?}"
    );

    // A grade typed on Bo's first page (holding 84).
    let (bo_page, bo_field) = pages
        .iter()
        .enumerate()
        .find_map(|(page, fields)| {
            fields
                .iter()
                .find(|field| field.value == "84")
                .map(|field| (page, field.clone()))
        })
        .expect("Bo's first page");
    driver.edit(
        id,
        AgentEdit::Field {
            page: bo_page,
            field: Box::new(bo_field),
            value: "B+".into(),
        },
    );
    driver.send(Message::Perform(id, Action::Save));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.save_state(doc)
        == SaveState::Saved));

    let fields = qpdf_fields(&paths[0]);
    assert_eq!(fields.len(), 8, "qpdf finds eight fields: {fields:?}");
    let mut full: Vec<&str> = fields.iter().map(|(name, ..)| name.as_str()).collect();
    full.sort_unstable();
    full.dedup();
    assert_eq!(full.len(), 8, "each with a name of its own: {fields:?}");
    let mut pdftk = pdftk_names(&paths[0]);
    pdftk.sort();
    pdftk.dedup();
    assert_eq!(pdftk.len(), 8, "pdftk agrees: {pdftk:?}");
    // Each page holds on disk the grade Cove shows on it.
    let expected: Vec<(u64, String)> = page_fields(&driver, id)
        .iter()
        .enumerate()
        .map(|(page, fields)| (page as u64 + 1, fields[0].value.clone()))
        .collect();
    let mut on_disk: Vec<(u64, String)> = fields
        .iter()
        .map(|(_, page, value)| (*page, value.clone()))
        .collect();
    on_disk.sort_unstable();
    assert_eq!(on_disk, expected, "every page keeps its own grade on disk");
    let mut values: Vec<&str> = on_disk.iter().map(|(_, value)| value.as_str()).collect();
    values.sort_unstable();
    assert_eq!(
        values,
        ["65", "70", "77", "79", "80", "88", "91", "B+"],
        "every student's grades, Bo's first now B+, none lost or doubled"
    );
    assert_eq!(
        on_disk[bo_page].1, "B+",
        "the typed grade is on Bo's page alone"
    );
}

/// The whole file at `path` as text, every stream and object stream
/// uncompressed by qpdf, with the bytes as written after it.
fn whole_file(path: &Path) -> String {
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
    assert!(
        out.status.success(),
        "qpdf: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&std::fs::read(path).unwrap()));
    text
}

/// Wish 179: Bo's graded form is dropped onto Ada's, a grade typed on Bo's
/// page and the file saved; then ⌘Z twice (the grade, then the added
/// pages) and the file saved again. Nothing of Bo's pages, grades or field
/// names is left anywhere in the file, and Ada keeps hers. Redo twice
/// brings Bo's pages back with the grade typed, and saving keeps them.
#[test]
fn an_added_student_undone_and_saved_leaves_no_trace_and_redo_brings_it_back() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let ada = root.join("Ada.pdf");
    let bo = root.join("Bo.pdf");
    std::fs::write(&ada, graded("Ada", ["Ada-one", "Ada-two"])).unwrap();
    std::fs::write(&bo, graded("Bo", ["Bo-one", "Bo-two"])).unwrap();
    let mut driver = Driver::timed(15);
    let id = driver.open(&ada);
    let doc = driver.prev.doc(id);
    let (task, left, taken) = driver.prev.pdf_mut(doc).unwrap().drop_in_with_target(
        200.0,
        200.0,
        Dropped::Files(vec![bo.clone()]),
        DragAction::Copy,
        false,
        DropTarget::AddToThisPdf,
    );
    assert!(taken && left.is_empty(), "the drop is taken");
    driver.add(task.map(move |message| Message::Pdf(doc, message)));
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 4)));
    let bo_field = page_fields(&driver, id)[2][0].clone();
    assert_eq!(bo_field.value, "Bo-one");
    driver.edit(
        id,
        AgentEdit::Field {
            page: 2,
            field: Box::new(bo_field),
            value: "Bo-typed".into(),
        },
    );
    let save = |driver: &mut Driver| {
        driver.send(Message::Perform(id, Action::Save));
        assert!(driver.run_until(LIMIT, |driver| driver.prev.save_state(doc)
            == SaveState::Saved));
    };
    save(&mut driver);
    assert!(
        whole_file(&ada).contains("Bo-typed"),
        "the file held Bo's grade"
    );

    // ⌘Z: the typed grade, then the added pages.
    for _ in 0..2 {
        let task = driver.prev.shortcut(doc, Action::Undo);
        driver.add(task);
        driver.run_for(Duration::from_millis(100));
    }
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 2)));
    save(&mut driver);
    let mut names = pdftk_names(&ada);
    names.sort();
    assert_eq!(names, ["grade1", "grade2"], "only Ada's fields are left");
    let file = whole_file(&ada);
    for trace in [
        "Bo-one", "Bo-two", "Bo-typed", "Bo page", "grade1_2", "grade2_2",
    ] {
        assert!(!file.contains(trace), "{trace} is still in the saved file");
    }
    assert!(file.contains("Ada-one") && file.contains("Ada-two"));

    // Redo: the pages, then the typed grade.
    for _ in 0..2 {
        let task = driver.prev.shortcut(doc, Action::Redo);
        driver.add(task);
        driver.run_for(Duration::from_millis(100));
    }
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 4)));
    assert!(driver.run_until(LIMIT, |driver| {
        page_fields(driver, id)
            .iter()
            .flatten()
            .any(|field| field.value == "Bo-typed")
    }));
    save(&mut driver);
    let mut values: Vec<String> = qpdf_fields(&ada)
        .into_iter()
        .map(|(_, _, value)| value)
        .collect();
    values.sort();
    assert_eq!(values, ["Ada-one", "Ada-two", "Bo-two", "Bo-typed"]);
}

/// Wish 181: a grade typed over in Cove and saved with ⌘S, twice, leaves
/// only the newest grade anywhere in the file's bytes; the other page's
/// grade is untouched.
#[test]
fn a_grade_typed_over_and_saved_leaves_only_the_new_grade_in_the_file() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let ada = root.join("Ada.pdf");
    std::fs::write(&ada, graded("Ada", ["Grade-old-84", "Ada-two"])).unwrap();
    let mut driver = Driver::timed(15);
    let id = driver.open(&ada);
    let doc = driver.prev.doc(id);
    assert!(driver.run_until(LIMIT, |driver| settled(driver, id, 2)));
    for value in ["Grade-new-86", "Grade-new-88"] {
        let field = page_fields(&driver, id)[0][0].clone();
        driver.edit(
            id,
            AgentEdit::Field {
                page: 0,
                field: Box::new(field),
                value: value.into(),
            },
        );
        driver.send(Message::Perform(id, Action::Save));
        assert!(driver.run_until(LIMIT, |driver| driver.prev.save_state(doc)
            == SaveState::Saved));
    }
    let file = whole_file(&ada);
    for old in ["Grade-old-84", "Grade-new-86"] {
        assert!(!file.contains(old), "{old} is still in the saved file");
    }
    let mut values: Vec<String> = qpdf_fields(&ada)
        .into_iter()
        .map(|(_, _, value)| value)
        .collect();
    values.sort();
    assert_eq!(values, ["Ada-two", "Grade-new-88"]);
}
