//! Graded forms added by every route keep a field per
//! grade, undo leaves no trace, and saving leaves only the newest grade.
//! Verified externally with qpdf and pdftk.
use super::*;
use crate::app::save_tests::{Driver, isolate_stores, pdftk_names, qpdf_fields, qpdf_whole_file};
use prev::drag::{Action as DragAction, Dropped};
use prev::pdf::viewer::editing::AgentEdit;
use prev::pdf::window::DropTarget;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(20);

fn graded(student: &str, grades: [&str; 2]) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 9 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".to_vec(),
    ];
    let stream = |text: String| prev_test_kit::fixture::stream_object("", text.as_bytes());
    let page = |c: usize, a: usize| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {c} 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [{a} 0 R] >>"
        )
        .into_bytes()
    };
    let field = |name: &str, val: &str, p: usize| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T ({name}) /V ({val}) \
/Rect [400 700 520 730] /DA (/Helv 16 Tf 0 g) /P {p} 0 R /F 4 >>"
        )
        .into_bytes()
    };
    objects.push(page(4, 6));
    objects.push(stream(format!(
        "BT /F1 24 Tf 72 700 Td ({student} page 1) Tj ET"
    )));
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.push(field("grade1", grades[0], 3));
    objects.push(page(8, 9));
    objects.push(stream(format!(
        "BT /F1 24 Tf 72 700 Td ({student} page 2) Tj ET"
    )));
    objects.push(field("grade2", grades[1], 7));
    prev_test_kit::PdfBuilder::V1_7.assemble(&objects)
}

fn page_fields(driver: &Driver, id: window::Id) -> Vec<Vec<prev_pdf::annotation::Field>> {
    let viewer = driver.viewer(id);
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
        .is_some_and(|v| v.page_count() == pages && !v.page_change_pending())
}

fn drop_file(driver: &mut Driver, doc: DocId, path: &Path, target: DropTarget) {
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
}

fn save_and_wait(driver: &mut Driver, id: window::Id, doc: DocId) {
    driver.send(Message::Perform(id, Action::Save));
    assert!(driver.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
}

#[test]
fn graded_forms_added_by_every_route_keep_their_own_grades() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let paths: Vec<PathBuf> = [
        ("Ada", ["91", "88"]),
        ("Bo", ["84", "80"]),
        ("Cy", ["77", "79"]),
        ("Di", ["65", "70"]),
    ]
    .iter()
    .map(|(name, grades)| {
        let path = root.join(format!("{name}.pdf"));
        std::fs::write(&path, graded(name, *grades)).unwrap();
        path
    })
    .collect();
    let donors: Vec<_> = paths[1..]
        .iter()
        .map(|p| std::fs::read(p).unwrap())
        .collect();
    let (mut driver, id) = Driver::new().with_file(&paths[0]);
    let doc = driver.prev.doc(id);

    drop_file(&mut driver, doc, &paths[1], DropTarget::AddToThisPdf);
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 4)));
    drop_file(&mut driver, doc, &paths[2], DropTarget::PagesGap(0));
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 6)));
    driver.send_pdf(
        doc,
        pdf_window::Message::InsertChosen(Ok(vec![paths[3].clone()])),
    );
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 8)));

    let pages = page_fields(&driver, id);
    assert!(pages.iter().all(|f| f.len() == 1), "{pages:?}");
    let mut names: Vec<&str> = pages.iter().map(|f| f[0].name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        8,
        "eight unique field names in Cove: {pages:?}"
    );

    let printed = |page: usize| {
        let display = iced::futures::executor::block_on(driver.viewer(id).handle.display(page))
            .unwrap()
            .unwrap();
        let text = display.text().unwrap();
        text.text(text.select_all().unwrap())
    };
    let bo_page = (0..8).find(|&p| printed(p).contains("Bo page 1")).unwrap();
    let bo_field = pages[bo_page][0].clone();
    assert_eq!(bo_field.value, "84");
    driver.edit(
        id,
        AgentEdit::Field {
            page: bo_page,
            field: Box::new(bo_field),
            value: "B+".into(),
        },
    );
    save_and_wait(&mut driver, id, doc);

    let fields = qpdf_fields(&paths[0]);
    let mut full: Vec<&str> = fields.iter().map(|(n, ..)| n.as_str()).collect();
    full.sort_unstable();
    full.dedup();
    let mut pdftk = pdftk_names(&paths[0]);
    pdftk.sort();
    pdftk.dedup();
    assert_eq!((fields.len(), full.len(), pdftk.len()), (8, 8, 8));

    let sheets = std::process::Command::new("pdftotext")
        .arg(&paths[0])
        .arg("-")
        .output()
        .unwrap();
    assert!(sheets.status.success());
    let output = String::from_utf8(sheets.stdout).unwrap();
    let printed: Vec<_> = output.split_terminator('\x0c').collect();
    assert_eq!(printed.len(), 8);
    let mut on_disk: Vec<(u64, String)> = fields.iter().map(|(_, p, v)| (*p, v.clone())).collect();
    on_disk.sort_unstable();
    for (student, grades) in [
        ("Ada", ["91", "88"]),
        ("Bo", ["B+", "80"]),
        ("Cy", ["77", "79"]),
        ("Di", ["65", "70"]),
    ] {
        for (index, grade) in grades.iter().enumerate() {
            let label = format!("{student} page {}", index + 1);
            let sheet = printed
                .iter()
                .position(|text| text.contains(&label))
                .expect(&label);
            assert_eq!(
                on_disk[sheet],
                (sheet as u64 + 1, grade.to_string()),
                "{label}"
            );
        }
    }
    for (path, before) in paths[1..].iter().zip(donors) {
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    assert_eq!(on_disk[bo_page].1, "B+");
}

#[test]
fn an_added_student_undone_and_saved_leaves_no_trace_and_redo_brings_it_back() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let (ada, bo) = (root.join("Ada.pdf"), root.join("Bo.pdf"));
    std::fs::write(&ada, graded("Ada", ["Ada-one", "Ada-two"])).unwrap();
    std::fs::write(&bo, graded("Bo", ["Bo-one", "Bo-two"])).unwrap();
    let (mut driver, id) = Driver::timed(15).with_file(&ada);
    let doc = driver.prev.doc(id);
    drop_file(&mut driver, doc, &bo, DropTarget::AddToThisPdf);
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 4)));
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
    save_and_wait(&mut driver, id, doc);
    assert!(qpdf_whole_file(&ada).contains("Bo-typed"));

    for _ in 0..2 {
        let task = driver.prev.shortcut(doc, Action::Undo);
        driver.add(task);
        driver.run_for(Duration::from_millis(100));
    }
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 2)));
    save_and_wait(&mut driver, id, doc);
    let mut names = pdftk_names(&ada);
    names.sort();
    assert_eq!(names, ["grade1", "grade2"]);
    let file = qpdf_whole_file(&ada);
    for trace in [
        "Bo-one", "Bo-two", "Bo-typed", "Bo page", "grade1_2", "grade2_2",
    ] {
        assert!(!file.contains(trace), "{trace} remained in saved file");
    }
    assert!(file.contains("Ada-one") && file.contains("Ada-two"));

    for _ in 0..2 {
        let task = driver.prev.shortcut(doc, Action::Redo);
        driver.add(task);
        driver.run_for(Duration::from_millis(100));
    }
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 4)));
    assert!(driver.run_until(LIMIT, |d| {
        page_fields(d, id)
            .iter()
            .flatten()
            .any(|f| f.value == "Bo-typed")
    }));
    save_and_wait(&mut driver, id, doc);
    let mut values: Vec<String> = qpdf_fields(&ada).into_iter().map(|(_, _, v)| v).collect();
    values.sort();
    assert_eq!(values, ["Ada-one", "Ada-two", "Bo-two", "Bo-typed"]);
}

/// The document's worker is held, so the pages are still changing when a key is
/// pressed again. One more press counts, and Undo and Redo take each other back.
#[test]
fn quick_undo_and_redo_pressed_again_while_the_pages_change_still_count() {
    use Action::{Redo, Undo};
    isolate_stores();
    let dir = crate::app::test_folder();
    let ada = std::fs::canonicalize(dir.path()).unwrap().join("Ada.pdf");
    std::fs::write(&ada, graded("Ada", ["none", "Ada-two"])).unwrap();
    let (mut driver, id) = Driver::timed(15).with_file(&ada);
    let doc = driver.prev.doc(id);
    let still = |driver: &mut Driver| {
        assert!(driver.run_until(LIMIT, |d| {
            let viewer = d.viewer(id);
            !viewer.has_edits_in_flight() && !viewer.page_change_pending()
        }));
    };
    let grade = |d: &Driver| page_fields(d, id)[0][0].value.clone();
    let press = |driver: &mut Driver, keys: &[Action]| {
        let release = prev_test_kit::save::hold_document(&driver.viewer(id).handle, LIMIT);
        for key in keys {
            let task = driver.prev.shortcut(doc, *key);
            driver.add(task);
        }
        release();
        still(driver);
        grade(driver)
    };
    // Turned, then graded 80, graded 90 and turned again.
    for value in ["", "80", "90", ""] {
        if value.is_empty() {
            driver.page_action(doc, pdf_window::PageAction::RotateRight);
        } else {
            let field = Box::new(page_fields(&driver, id)[0][0].clone());
            let (page, value) = (0, value.into());
            driver.edit(id, AgentEdit::Field { page, field, value });
        }
        still(&mut driver);
    }
    let shown: Vec<_> = [
        &[Undo, Undo][..],
        &[Redo],
        &[Redo],
        &[Undo, Undo, Undo, Undo],
        &[Redo],
        &[Redo],
        &[Undo, Undo, Redo],
        &[Undo],
        &[Undo],
        &[Undo],
        &[Redo, Redo],
    ]
    .iter()
    .map(|keys| press(&mut driver, keys))
    .collect();
    let right = [
        "80", "90", "90", "80", "90", "90", "90", "80", "none", "none", "80",
    ];
    assert_eq!(shown, right);
    save_and_wait(&mut driver, id, doc);
    assert!(qpdf_fields(&ada).iter().any(|(_, _, value)| value == "80"));
}

/// The second Undo waits for the pages, and Print waits for it.
#[test]
fn quick_print_waits_for_an_undo_pressed_while_the_pages_change() {
    use Action::{Print, Undo};
    isolate_stores();
    let dir = crate::app::test_folder();
    let ada = std::fs::canonicalize(dir.path()).unwrap().join("Ada.pdf");
    std::fs::write(&ada, graded("Ada", ["none", "Ada-two"])).unwrap();
    let (mut driver, id) = Driver::timed(15).with_file(&ada);
    let doc = driver.prev.doc(id);
    let field = Box::new(page_fields(&driver, id)[0][0].clone());
    let value = "80".into();
    driver.edit(
        id,
        AgentEdit::Field {
            page: 0,
            field,
            value,
        },
    );
    assert!(driver.run_until(LIMIT, |d| !d.viewer(id).has_edits_in_flight()));
    driver.page_action(doc, pdf_window::PageAction::RotateRight);
    assert!(driver.run_until(LIMIT, |d| !d.viewer(id).page_change_pending()));
    let release = prev_test_kit::save::hold_document(&driver.viewer(id).handle, LIMIT);
    for key in [Undo, Undo, Print] {
        let task = driver.prev.shortcut(doc, key);
        driver.add(task);
    }
    release();
    assert!(driver.run_until(LIMIT, |d| !d.printed.is_empty()));
    let print = dir.path().join("print.pdf");
    std::fs::write(&print, &driver.printed[0]).unwrap();
    assert!(
        !qpdf_fields(&print)
            .iter()
            .any(|(_, _, value)| value == "80")
    );
}

#[test]
fn a_grade_typed_over_and_saved_leaves_only_the_new_grade_in_the_file() {
    isolate_stores();
    let dir = crate::app::test_folder();
    let ada = std::fs::canonicalize(dir.path()).unwrap().join("Ada.pdf");
    std::fs::write(&ada, graded("Ada", ["Grade-old-84", "Ada-two"])).unwrap();
    let (mut driver, id) = Driver::timed(15).with_file(&ada);
    let doc = driver.prev.doc(id);
    assert!(driver.run_until(LIMIT, |d| settled(d, id, 2)));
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
        save_and_wait(&mut driver, id, doc);
    }
    let file = qpdf_whole_file(&ada);
    for old in ["Grade-old-84", "Grade-new-86"] {
        assert!(!file.contains(old), "{old} remained in saved file");
    }
    let mut values: Vec<String> = qpdf_fields(&ada).into_iter().map(|(_, _, v)| v).collect();
    values.sort();
    assert_eq!(values, ["Ada-two", "Grade-new-88"]);
}

mod boxes;
mod keyboard;
