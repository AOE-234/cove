//! Headless end-to-end tests for simple rename from the name popover.

use super::*;
use crate::app::save_tests::{
    Driver, ReadOnlyFolder, click_field, field_on_disk, note, notes_on_disk, replace_on_disk,
};
use prev::pdf::viewer::PdfMessage;
use prev::pdf::viewer::editing::EditMessage;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::bookmarks::{self, BookmarkStore};
use prev_store::versions::VersionStore;
use std::os::unix::fs::MetadataExt;
use std::process::Command;
use std::time::Duration;

const AMPLE: Duration = Duration::from_secs(30);

fn text_form_pdf(body: &str) -> Vec<u8> {
    let stream = format!("BT /F1 16 Tf 72 640 Td ({body}) Tj ET\n");
    let content_obj = format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len());
    prev_test_kit::PdfBuilder::V1_7.assemble(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 5 0 R >> >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 6 0 R \
/Resources << /Font << /F1 5 0 R >> >> /Annots [4 0 R] >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [72 700 300 724] \
/DA (/Helv 12 Tf 0 g) /P 3 0 R /F 4 >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        content_obj.into_bytes(),
    ])
}

fn pdf_in_folder(name: &str, body: &str) -> (tempfile::TempDir, PathBuf) {
    prev_test_kit::file_in_folder(name, text_form_pdf(body))
}

fn inode_of(path: &Path) -> u64 {
    std::fs::symlink_metadata(path).unwrap().ino()
}

fn check_qpdf(path: &Path) {
    let out = Command::new("qpdf")
        .args(["--check", path.to_str().unwrap()])
        .output()
        .expect("run qpdf --check");
    assert!(
        out.status.success(),
        "qpdf --check {}:\n{}{}",
        path.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn extract_pdftotext(path: &Path) -> String {
    let out = Command::new("pdftotext")
        .args([path.to_str().unwrap(), "-"])
        .output()
        .expect("run pdftotext");
    assert!(out.status.success(), "pdftotext {}", path.display());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn verify_pdf_on_disk(path: &Path, expected_text: &str) {
    check_qpdf(path);
    let text = extract_pdftotext(path);
    assert!(text.contains(expected_text), "{}: {text:?}", path.display());
    assert!(!MupdfEngine.open(path).unwrap().was_repaired());
}

pub(super) use prev_test_kit::save::submit_rename;

#[track_caller]
fn assert_renamed(driver: &mut Driver, id: window::Id, expected: &Path) {
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == expected && !pdf.name_popover_open())
    }));
}

#[track_caller]
fn wait_error(driver: &mut Driver, id: window::Id, expected: &str) {
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id).and_then(|p| p.name_popover_error()).is_some()
    }));
    assert_eq!(driver.pdf(id).unwrap().name_popover_error(), Some(expected));
}

#[track_caller]
fn wait_settled(driver: &mut Driver, id: window::Id) {
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));
}

fn add_redaction_and_settle(driver: &mut Driver, id: window::Id, name: &str) {
    let redaction = prev_pdf::annotation::Annotation::new(
        name,
        prev_pdf::annotation::Kind::Redact,
        prev_pdf::geometry::Rect::new(0.0, 110.0, 611.0, 200.0),
    );
    driver.edit(
        id,
        prev::pdf::viewer::editing::AgentEdit::Add {
            page: 0,
            annotation: redaction,
        },
    );
    wait_settled(driver, id);
}

#[test]
fn rename_settled_file_preserves_contents_and_moves_versions_and_bookmarks() {
    let _file = super::place_tests::bookmark_file_lock();
    let (_dir, old) = pdf_in_folder("student.pdf", "Blue Cove original submission");
    let new = old.with_file_name("Blue Cove Graded.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);

    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ToggleBookmark(0));
    driver.edit(id, note("Initial comment"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && notes_on_disk(&old) == ["Initial comment"])
    }));

    let ino_before = inode_of(&old);
    let versions = VersionStore::default_location().unwrap();
    assert_eq!(versions.list(&old).len(), 1);
    let bookmarks_path = bookmarks::default_path().unwrap();
    assert_eq!(BookmarkStore::load_from(&bookmarks_path).get(&old).len(), 1);

    driver.send_viewer(
        driver.prev.doc(id),
        PdfMessage::GoTo {
            page: 0,
            point: Some(prev_pdf::geometry::Point::new(0.0, 120.0)),
        },
    );
    let (view_before, page_before) = (driver.viewer(id).view, driver.viewer(id).current);
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ToggleInspector);

    submit_rename(&mut driver, id, "Blue Cove Graded");
    assert_renamed(&mut driver, id, &new);

    assert!(!old.exists() && new.is_file());
    assert_eq!(inode_of(&new), ino_before);
    verify_pdf_on_disk(&new, "Blue Cove original submission");
    assert_eq!(notes_on_disk(&new), ["Initial comment"]);
    assert_eq!(driver.prev.title(id), "Blue Cove Graded.pdf");
    assert_eq!(driver.prev.tab_showing(&new), Some(driver.prev.doc(id)));
    assert_eq!(driver.prev.tab_showing(&old), None);
    assert_eq!(
        (driver.viewer(id).current, driver.viewer(id).view),
        (page_before, view_before)
    );
    let facts = prev::info::file_facts(driver.pdf(id).unwrap().path());
    assert!(facts.iter().any(|(_, v)| v == "Blue Cove Graded.pdf"));

    // Print produces a valid copy after rename.
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::Print);
    assert!(driver.run_until(AMPLE, |d| !d.printed.is_empty()));
    let printed_path = old.with_file_name("printed-check.pdf");
    std::fs::write(&printed_path, driver.printed.last().unwrap()).unwrap();
    verify_pdf_on_disk(&printed_path, "Blue Cove original submission");
    let _ = std::fs::remove_file(&printed_path);

    // Versions and bookmarks relocated cleanly.
    assert!(versions.list(&old).is_empty() && versions.list(&new).len() == 1);
    let bm = BookmarkStore::load_from(&bookmarks_path);
    assert!(bm.get(&old).is_empty() && bm.get(&new).len() == 1 && bm.get(&new)[0].page == 0);

    // Redactions erase versions under both paths.
    add_redaction_and_settle(&mut driver, id, "redact-after-rename");
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
    wait_settled(&mut driver, id);
    assert!(versions.list(&new).is_empty() && versions.list(&old).is_empty());
}

#[test]
fn type_grade_and_press_return_at_once_waits_then_renames_with_grade() {
    // Part A: live uncommitted form field + Return at once.
    let (_dir, old) = pdf_in_folder("paper.pdf", "Student form quiz");
    let new = old.with_file_name("Blue_Field.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);

    click_field(&mut driver, id, "name");
    driver.send_edit(
        driver.prev.doc(id),
        EditMessage::FieldInput("Grade 95/100".into()),
    );
    assert!(driver.pdf(id).unwrap().is_typing());
    submit_rename(&mut driver, id, "Blue_Field");
    assert!(matches!(
        driver.pdf(id).unwrap().name_popover_phase(),
        Some(pdf_window::RenamePhase::WaitingToSettle { .. })
    ));
    assert_renamed(&mut driver, id, &new);
    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Student form quiz");
    assert_eq!(field_on_disk(&new, "name").value, "Grade 95/100");

    driver.edit(id, note("Bonus +2"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && notes_on_disk(&new) == ["Bonus +2"])
    }));
    assert!(!old.exists());
    check_qpdf(&new);

    // Part B: FreeText grade pasted + Return at once.
    let (_dir2, old2) = pdf_in_folder("essay.pdf", "Essay body text");
    let new2 = old2.with_file_name("Graded_Essay.pdf");
    let id2 = driver.open(&old2);
    driver.send_edit(
        driver.prev.doc(id2),
        EditMessage::PasteText("Grade 98 A+".into(), None),
    );
    submit_rename(&mut driver, id2, "Graded_Essay.pdf");
    assert!(matches!(
        driver.pdf(id2).unwrap().name_popover_phase(),
        Some(pdf_window::RenamePhase::WaitingToSettle { .. })
    ));
    assert_renamed(&mut driver, id2, &new2);
    assert!(!old2.exists());
    verify_pdf_on_disk(&new2, "Essay body text");
    verify_pdf_on_disk(&new2, "Grade 98 A+");
    assert!(
        notes_on_disk(&new2)
            .iter()
            .any(|n| n.contains("Grade 98 A+"))
    );
}

#[test]
fn taken_name_and_external_replacement_are_refused_without_touching_files() {
    let (dir, path_a) = pdf_in_folder("student_a.pdf", "Student A work");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let path_b = root.join("student_b.pdf");
    std::fs::write(&path_b, text_form_pdf("Student B work")).unwrap();
    let hardlink = root.join("link_a.pdf");
    std::fs::hard_link(&path_a, &hardlink).unwrap();
    let (ino_a, ino_b) = (inode_of(&path_a), inode_of(&path_b));
    let (bytes_a, bytes_b) = (
        std::fs::read(&path_a).unwrap(),
        std::fs::read(&path_b).unwrap(),
    );
    let (mut driver, id) = Driver::timed(15).with_file(&path_a);

    let taken = prev::fl!("rename-taken");
    for name in ["student_b.pdf", "link_a.pdf"] {
        submit_rename(&mut driver, id, name);
        wait_error(&mut driver, id, &taken);
    }
    let _id_b = driver.open(&path_b);
    submit_rename(&mut driver, id, "student_b.pdf");
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(taken.as_str())
    );
    assert_eq!(driver.pdf(id).unwrap().path(), path_a);
    assert_eq!(driver.prev.title(id), "student_a.pdf");
    assert_eq!((inode_of(&path_a), inode_of(&path_b)), (ino_a, ino_b));
    assert_eq!(std::fs::read(&path_a).unwrap(), bytes_a);
    assert_eq!(std::fs::read(&path_b).unwrap(), bytes_b);
    verify_pdf_on_disk(&path_a, "Student A work");
    verify_pdf_on_disk(&path_b, "Student B work");

    // External replacement before Return refuses and leaves replacement untouched.
    let (_dir, old) = pdf_in_folder("student.pdf", "Student A original");
    let target = old.with_file_name("Renamed_A.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    let replacement = text_form_pdf("Student B external replacement");
    replace_on_disk(&old, &replacement);
    let replacement_ino = inode_of(&old);
    submit_rename(&mut driver, id, "Renamed_A.pdf");
    wait_error(&mut driver, id, &prev::fl!("rename-changed"));
    assert!(!target.exists());
    assert_eq!(
        (driver.pdf(id).unwrap().path(), inode_of(&old)),
        (old.as_path(), replacement_ino)
    );
    assert_eq!(std::fs::read(&old).unwrap(), replacement);
    verify_pdf_on_disk(&old, "Student B external replacement");
}

#[test]
fn case_only_rename_updates_spelling_keeps_inode_and_saves_cleanly() {
    let (dir, old) = pdf_in_folder("quiz.pdf", "Geography quiz one");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let new = root.join("Quiz.pdf");
    let ino_before = inode_of(&old);
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    let names = || -> Vec<String> {
        std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    };

    submit_rename(&mut driver, id, "Quiz.pdf");
    assert_renamed(&mut driver, id, &new);
    assert_eq!(names(), ["Quiz.pdf"]);
    assert_eq!(inode_of(&new), ino_before);
    verify_pdf_on_disk(&new, "Geography quiz one");
    assert_eq!(driver.prev.title(id), "Quiz.pdf");

    driver.edit(id, note("100 percent"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && notes_on_disk(&new) == ["100 percent"])
    }));
    assert_eq!(names(), ["Quiz.pdf"]);
    verify_pdf_on_disk(&new, "Geography quiz one");
}

#[test]
fn rename_then_close_and_share_target_new_path_and_preserve_stale_latch() {
    // Close after rename finishes + Close while rename is in flight.
    let (_dir, old) = pdf_in_folder("paper.pdf", "Midterm paper");
    let new = old.with_file_name("Midterm_Graded.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    driver.edit(id, note("88%"));
    submit_rename(&mut driver, id, "Midterm_Graded.pdf");
    assert_renamed(&mut driver, id, &new);
    driver.close_and_wait(id, AMPLE);
    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Midterm paper");
    assert_eq!(notes_on_disk(&new), ["88%"]);

    let (_dir2, old2) = pdf_in_folder("lab.pdf", "Lab report");
    let new2 = old2.with_file_name("Lab_Graded.pdf");
    let id2 = driver.open(&old2);
    submit_rename(&mut driver, id2, "Lab_Graded.pdf");
    assert!(driver.pdf(id2).unwrap().rename_in_progress());
    driver.close_and_wait(id2, AMPLE);
    assert!(!old2.exists());
    verify_pdf_on_disk(&new2, "Lab report");

    // Share after rename targets the new path and flushes the new grade.
    let (_dir, old) = pdf_in_folder("student.pdf", "Homework 4");
    let new = old.with_file_name("Blue_A_minus.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    driver.send(Message::WindowFocused(id));
    click_field(&mut driver, id, "name");
    driver.send_edit(driver.prev.doc(id), EditMessage::FieldInput("A- 92".into()));
    submit_rename(&mut driver, id, "Blue_A_minus");
    assert_renamed(&mut driver, id, &new);
    assert_eq!(
        driver.prev.windows[&id]
            .active_tab()
            .content
            .share_path(false),
        Some(new.as_path())
    );
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .share_status()
            .permits(new.is_file())
    );

    let _ = prev::share_macos::take_settled();
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(true));

    driver.edit(id, note("Checked"));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(true));
    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Homework 4");
    assert_eq!(field_on_disk(&new, "name").value, "A- 92");
    assert_eq!(notes_on_disk(&new), ["Checked"]);

    let (dir2, old2) = pdf_in_folder("exported.pdf", "Whole export doc");
    let copy = dir2.path().join("copy.pdf");
    let new2 = old2.with_file_name("Exported_Renamed.pdf");
    let id2 = driver.open(&old2);
    driver.export(id2, &[], &copy);
    assert!(driver.run_until(AMPLE, |d| copy.is_file()
        && d.pdf(id2).is_some_and(|p| p.is_settled())));
    submit_rename(&mut driver, id2, "Exported_Renamed.pdf");
    assert_renamed(&mut driver, id2, &new2);
    // Exporting a copy leaves the renamed original shareable.
    driver.send(Message::WindowFocused(id2));
    driver.edit(id2, note("After export"));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(true));
    assert_eq!(notes_on_disk(&new2), ["After export"]);
    assert!(notes_on_disk(&copy).is_empty() && !old2.exists());

    // A different file at that same path must still block Share.
    let replacement = text_form_pdf("Different student");
    replace_on_disk(&new2, &replacement);
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(false));
    assert_eq!(std::fs::read(&new2).unwrap(), replacement);
}

#[test]
fn escape_save_failed_and_settle_timeout_refuse_rename_cleanly() {
    // 1. Escape during Saving… cancels wait; grade lands in original and nothing moves.
    let (_dir, old) = pdf_in_folder("paper.pdf", "Draft grade paper");
    let target = old.with_file_name("ShouldNotMove.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    click_field(&mut driver, id, "name");
    driver.send_edit(
        driver.prev.doc(id),
        EditMessage::FieldInput("Grade 91".into()),
    );
    submit_rename(&mut driver, id, "ShouldNotMove.pdf");
    assert!(matches!(
        driver.pdf(id).unwrap().name_popover_phase(),
        Some(pdf_window::RenamePhase::WaitingToSettle { .. })
    ));
    let esc = driver.prev.shortcut(driver.prev.doc(id), Action::Escape);
    driver.add(esc);
    assert!(!driver.pdf(id).unwrap().name_popover_open());
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && field_on_disk(&old, "name").value == "Grade 91")
    }));
    driver.run_for(Duration::from_millis(250));
    assert!(old.is_file() && !target.exists() && driver.pdf(id).unwrap().path() == old);
    verify_pdf_on_disk(&old, "Draft grade paper");

    // 2. Prior save failure refuses rename cleanly.
    let (_dir, old) = pdf_in_folder("readonly.pdf", "Save failed doc");
    let target = old.with_file_name("ShouldNotRename.pdf");
    let (mut driver, id) = Driver::new().with_file(&old);
    let guard = ReadOnlyFolder::lock_parent(&old);
    driver.edit(id, note("Unsaved grade"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.save_failed())));
    drop(guard);
    submit_rename(&mut driver, id, "ShouldNotRename.pdf");
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-save-failed").as_str())
    );
    assert!(!target.exists() && old.is_file());
    verify_pdf_on_disk(&old, "Save failed doc");

    // 3. 10-second wait timeout returns to Editing and preserves typed name.
    let (_dir2, old2) = pdf_in_folder("slow.pdf", "Slow save doc");
    let target2 = old2.with_file_name("TypedName.pdf");
    let id2 = driver.open(&old2);
    click_field(&mut driver, id2, "name");
    driver.send_edit(driver.prev.doc(id2), EditMessage::FieldInput("90".into()));
    submit_rename(&mut driver, id2, "TypedName.pdf");
    let Some(pdf_window::RenamePhase::WaitingToSettle { wait_id, .. }) =
        driver.pdf(id2).unwrap().name_popover_phase()
    else {
        panic!("expected WaitingToSettle");
    };
    driver.send_pdf(
        driver.prev.doc(id2),
        pdf_window::Message::RenameWaitOver(*wait_id),
    );
    assert_eq!(
        driver.pdf(id2).unwrap().name_popover_phase(),
        Some(&pdf_window::RenamePhase::Editing)
    );
    assert_eq!(
        driver.pdf(id2).unwrap().name_popover_error(),
        Some(prev::fl!("rename-still-saving").as_str())
    );
    assert_eq!(
        driver.pdf(id2).unwrap().name_popover_text().as_deref(),
        Some("TypedName.pdf")
    );
    assert!(driver.run_until(AMPLE, |d| {
        !d.pdf(id2).unwrap().has_saves_running() && field_on_disk(&old2, "name").value == "90"
    }));
    assert_eq!(
        driver.pdf(id2).unwrap().name_popover_phase(),
        Some(&pdf_window::RenamePhase::Editing)
    );
    assert!(!target2.exists() && old2.is_file());
}

#[test]
fn external_replacement_with_live_grade_before_return_keeps_replacement_and_allows_export() {
    use iced::futures::executor::block_on;
    use prev_pdf::engine::ExportOptions;
    use prev_pdf::worker::flatten;

    for prior_save in [false, true] {
        let (_dir, old) = pdf_in_folder(
            if prior_save {
                "First.pdf"
            } else {
                "Original.pdf"
            },
            if prior_save {
                "ALPHA prior grade"
            } else {
                "ALPHA submission"
            },
        );
        let target = old.with_file_name(if prior_save {
            "Filed.pdf"
        } else {
            "Alpha-graded.pdf"
        });
        let (mut driver, id) = Driver::timed(15).with_file(&old);

        if prior_save {
            driver.edit(id, note("First grade, already written"));
            assert!(driver.run_until(AMPLE, |d| {
                d.pdf(id).is_some_and(|p| {
                    p.is_settled() && notes_on_disk(&old) == ["First grade, already written"]
                })
            }));
            assert_eq!(
                VersionStore::default_location().unwrap().list(&old).len(),
                1
            );
        }

        let grade = if prior_save {
            "Alpha second grade"
        } else {
            "Alpha 93"
        };
        click_field(&mut driver, id, "name");
        driver.send_edit(driver.prev.doc(id), EditMessage::FieldInput(grade.into()));
        let replacement = text_form_pdf("Beta external replacement");
        replace_on_disk(&old, &replacement);
        let beta_ino = inode_of(&old);

        let doc = driver.prev.doc(id);
        driver.send_pdf(doc, pdf_window::Message::ToggleNamePopover);
        assert!(driver.pdf(id).unwrap().is_typing());
        let typed = target.file_name().unwrap().to_string_lossy().into_owned();
        driver.send_pdf(doc, pdf_window::Message::NamePopoverInput(typed));
        driver.send_pdf(doc, pdf_window::Message::RenameSubmitted);
        driver.run_for(Duration::from_millis(350));

        assert_eq!(
            driver.pdf(id).unwrap().name_popover_phase(),
            Some(&pdf_window::RenamePhase::Editing)
        );
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_error(),
            Some(prev::fl!("rename-changed").as_str())
        );
        assert!(old.is_file() && !target.exists() && inode_of(&old) == beta_ino);
        assert_eq!(std::fs::read(&old).unwrap(), replacement);
        verify_pdf_on_disk(&old, "Beta external replacement");
        assert!(driver.pdf(id).unwrap().is_typing());

        let export_dir = crate::app::test_folder();
        let copy = export_dir.path().join("Alpha_recovery.pdf");
        let commit = driver
            .prev
            .with_pdf(doc, pdf_window::PdfWindow::commit_typing);
        driver.add(commit);
        let handle = driver.pdf(id).unwrap().document().unwrap().clone();
        let copy_out = copy.clone();
        flatten(block_on(handle.export(
            ExportOptions::default(),
            Box::new(move |bytes| {
                prev_store::atomic::ExportTarget::capture(copy_out.clone())
                    .write(bytes)
                    .map_err(|e| e.to_string())
            }),
        )))
        .unwrap();
        verify_pdf_on_disk(&copy, "ALPHA");
        assert_eq!(field_on_disk(&copy, "name").value, grade);
        assert_eq!(
            (inode_of(&old), std::fs::read(&old).unwrap()),
            (beta_ino, replacement)
        );
    }

    // Missing file and symlink replacement with a live field also refuse before settle-save.
    for make_symlink in [false, true] {
        let (dir, old) = pdf_in_folder("LiveEdit.pdf", "ALPHA live field");
        let target = old.with_file_name("ShouldNotCreate.pdf");
        let (mut driver, id) = Driver::timed(15).with_file(&old);
        click_field(&mut driver, id, "name");
        driver.send_edit(
            driver.prev.doc(id),
            EditMessage::FieldInput("Alpha 88".into()),
        );
        std::fs::remove_file(&old).unwrap();
        let decoy = dir.path().join("decoy.pdf");
        let decoy_bytes = text_form_pdf("Beta symlink target");
        if make_symlink {
            std::fs::write(&decoy, &decoy_bytes).unwrap();
            std::os::unix::fs::symlink(&decoy, &old).unwrap();
        }
        submit_rename(&mut driver, id, "ShouldNotCreate");
        driver.run_for(Duration::from_millis(250));
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_error(),
            Some(prev::fl!("rename-changed").as_str())
        );
        assert!(!target.exists() && driver.pdf(id).unwrap().is_typing());
        if make_symlink {
            assert!(
                std::fs::symlink_metadata(&old)
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
            assert_eq!(std::fs::read(&decoy).unwrap(), decoy_bytes);
        } else {
            assert!(!old.exists());
        }
    }
}

#[test]
fn inflight_paste_during_rename_waits_for_save_before_close_quit_and_share() {
    use iced::futures::StreamExt;
    use iced_runtime::Action as Run;

    for deliver_reply in [false, true] {
        for action in ["close", "quit", "share"] {
            let (_dir, old) = pdf_in_folder("Original.pdf", "Student paper pending clipboard");
            let target = old.with_file_name("Graded.pdf");
            let (mut driver, id) = Driver::timed(15).with_file(&old);
            driver.send(Message::WindowFocused(id));
            submit_rename(&mut driver, id, "Graded");
            assert!(driver.pdf(id).unwrap().rename_in_progress());

            let place = driver.pdf(id).unwrap().paste_place().unwrap();
            let task = driver.prev.update(Message::Pdf(
                driver.prev.doc(id),
                pdf_window::Message::Pasted(
                    place,
                    Ok(prev::paste::Clip::Text("Paste grade 86".into())),
                ),
            ));
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            let reply = iced::futures::executor::block_on(async {
                while let Some(a) = stream.next().await {
                    if let Run::Output(
                        m @ Message::Pdf(
                            _,
                            pdf_window::Message::Viewer(PdfMessage::Edited(_, Ok(_))),
                        ),
                    ) = a
                    {
                        return m;
                    }
                }
                panic!("worker did not accept paste");
            });
            assert!(driver.viewer(id).has_edits_in_flight());
            assert!(driver.pdf(id).unwrap().has_unsaved_in_flight_edits());

            let _ = prev::share_macos::take_settled();
            match action {
                "close" => driver.send(Message::CloseRequested(id)),
                "quit" => driver.quit(id),
                _ => driver.send(Message::External(External::SaveForShare)),
            }
            assert!(!driver.closed.contains(&id) && !driver.exited);
            if action == "share" {
                assert!(driver.prev.share_wait.is_some());
            }
            if deliver_reply {
                assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.path() == target)));
                driver.send(reply);
            } else {
                drop(reply);
            }
            assert!(driver.run_until(AMPLE, |d| match action {
                "close" => d.closed.contains(&id),
                "quit" => d.exited,
                _ => d.prev.share_wait.is_none(),
            }));
            if action == "share" {
                assert_eq!(prev::share_macos::take_settled(), Some(true));
            }
            assert!(!old.exists());
            verify_pdf_on_disk(&target, "Student paper pending clipboard");
            verify_pdf_on_disk(&target, "Paste grade 86");
            assert!(
                notes_on_disk(&target)
                    .iter()
                    .any(|n| n.contains("Paste grade 86"))
            );
        }
    }
}

#[test]
fn opening_target_during_inflight_rename_focuses_existing_window_without_duplicate() {
    use iced::futures::StreamExt;
    use iced_runtime::{Action as Run, window::Action as WindowAction};

    let (_dir, old) = pdf_in_folder("Before.pdf", "Opening from Finder");
    let (target, target_lower) = (
        old.with_file_name("After.pdf"),
        old.with_file_name("after.pdf"),
    );
    let (mut driver, id) = Driver::timed(15).with_file(&old);

    submit_rename(&mut driver, id, "After");
    assert_eq!(
        driver.pdf(id).unwrap().pending_rename_target(),
        Some(target.as_path())
    );
    let until = std::time::Instant::now() + AMPLE;
    while !target.is_file() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(target.is_file());
    assert_eq!(driver.prev.tab_showing(&target), Some(driver.prev.doc(id)));
    assert_eq!(
        driver.prev.tab_showing(&target_lower),
        Some(driver.prev.doc(id))
    );

    let open_doc = driver.prev.open_document(target.clone());
    let mut stream = iced_runtime::task::into_stream(open_doc).unwrap();
    let focused_doc = iced::futures::executor::block_on(async {
        let mut saw = false;
        while let Some(action) = stream.next().await {
            if matches!(action, Run::Window(WindowAction::GainFocus(win)) if win == id) {
                saw = true;
            }
        }
        saw
    });
    assert!(focused_doc && driver.prev.windows.len() == 1);

    let open_paths = driver.prev.open_paths(vec![target_lower]);
    let routed = super::tab_open::finish_probes(&mut driver.prev, open_paths);
    driver.add(routed);
    assert_eq!(
        (
            driver.prev.windows[&id].tabs.len(),
            driver.prev.windows.len()
        ),
        (1, 1)
    );

    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|p| p.path() == target && p.pending_rename_target().is_none())
    }));
    assert_eq!(driver.prev.tab_showing(&target), Some(driver.prev.doc(id)));
    assert_eq!(driver.prev.tab_showing(&old), None);

    driver.edit(id, note("GRADE FIRST WINDOW"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|p| p.is_settled() && notes_on_disk(&target) == ["GRADE FIRST WINDOW"])
    }));
    verify_pdf_on_disk(&target, "Opening from Finder");

    let sibling = target.with_file_name("Taken.pdf");
    std::fs::write(&sibling, text_form_pdf("Taken sibling")).unwrap();
    submit_rename(&mut driver, id, "Taken");
    wait_error(&mut driver, id, &prev::fl!("rename-taken"));
    assert_eq!(driver.pdf(id).unwrap().pending_rename_target(), None);
    assert_eq!(driver.prev.tab_showing(&sibling), None);
}

#[test]
fn page_move_drop_into_renaming_window_keeps_sheet_in_source_while_control_moves() {
    for (during_rename, toolbar_miss) in [(false, false), (true, false), (false, true)] {
        let (dir, source) = pdf_in_folder("Source.pdf", "PAGE THAT MUST SURVIVE");
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("Target.pdf");
        let remaining = target.with_file_name("remaining.pdf");
        std::fs::write(&remaining, text_form_pdf("Second source sheet")).unwrap();
        let page_bytes = std::fs::read(&source).unwrap();
        let two = source.with_file_name("two.pdf");
        assert!(
            Command::new("qpdf")
                .args(["--empty", "--pages"])
                .arg(&source)
                .arg(&remaining)
                .arg("--")
                .arg(&two)
                .status()
                .unwrap()
                .success()
        );
        std::fs::rename(&two, &source).unwrap();
        std::fs::write(&target, text_form_pdf("Target sheet")).unwrap();

        let (mut driver, a) = Driver::timed(15).with_file(&source);
        let b = driver.open(&target);
        driver.pdf(b).unwrap().lay_out_canvas(iced::Rectangle::new(
            iced::Point::new(0., 86.),
            Size::new(800., 520.),
        ));
        driver.send(Message::SurfaceKnown(a, Some(0xA001)));
        driver.send(Message::SurfaceKnown(b, Some(0xB002)));
        assert!(!prev::dnd::is_surface_blocked(0xB002));

        let arm_source = |d: &mut Driver| {
            d.prev
                .pdf_mut(d.prev.doc(a))
                .unwrap()
                .set_outgoing_pages(vec![0]);
            d.prev.drag_origin = Some(d.prev.doc(a));
        };
        if during_rename {
            submit_rename(&mut driver, b, "RenamedTarget");
            assert!(driver.pdf(b).unwrap().rename_in_progress());
            assert!(
                prev::dnd::is_surface_blocked(0xB002) && !prev::dnd::is_surface_blocked(0xA001)
            );
            arm_source(&mut driver);
            for ev in [
                DragEvent::Dropped {
                    surface: 0xB002,
                    x: 0.0,
                    y: 0.0,
                    mime: prev::paste::PAGES_TYPE.to_owned(),
                    data: page_bytes.clone(),
                    action: prev::drag::Action::Move,
                },
                DragEvent::SourceEnded {
                    action: Some(prev::drag::Action::Move),
                },
            ] {
                let t = driver.prev.handle_drag(ev);
                driver.add(t);
            }
        }

        arm_source(&mut driver);
        driver.send(Message::DropDecodedTargeted(
            driver.prev.doc(b),
            driver.prev.drop_place(
                driver.prev.doc(b),
                500.,
                if toolbar_miss { 22. } else { 320. },
            ),
            prev::drag::Action::Move,
            prev::drag::Dropped::Pages(std::sync::Arc::new(page_bytes)),
            true,
            prev::pdf::window::DropTarget::Default,
        ));
        let t = driver.prev.handle_drag(DragEvent::SourceEnded {
            action: Some(prev::drag::Action::Move),
        });
        driver.add(t);

        let end_target = if during_rename {
            target.with_file_name("RenamedTarget.pdf")
        } else {
            target.clone()
        };
        driver.send(Message::CloseRequested(a));
        driver.send(Message::CloseRequested(b));
        assert!(driver.run_until(AMPLE, |d| d.closed.contains(&a) && d.closed.contains(&b)));
        assert!(!prev::dnd::is_surface_blocked(0xB002));

        check_qpdf(&source);
        check_qpdf(&end_target);
        let (source_text, target_text) =
            (extract_pdftotext(&source), extract_pdftotext(&end_target));
        let refused = during_rename || toolbar_miss;
        assert_eq!(source_text.contains("PAGE THAT MUST SURVIVE"), refused);
        assert!(source_text.contains("Second source sheet"));
        assert!(target_text.contains("Target sheet"));
        assert_eq!(target_text.contains("PAGE THAT MUST SURVIVE"), !refused);
    }
}

fn version_folder_for(versions_root: &Path, doc_path: &Path) -> Option<PathBuf> {
    let candidates = [
        Some(doc_path.to_path_buf()),
        std::fs::canonicalize(doc_path).ok(),
    ];
    for candidate in candidates.into_iter().flatten() {
        use std::os::unix::ffi::OsStrExt;
        let hash = candidate
            .as_os_str()
            .as_bytes()
            .iter()
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
            });
        let folder = versions_root.join(format!("{hash:016x}"));
        let index = folder.join("index.toml");
        if std::fs::symlink_metadata(&index).is_ok_and(|m| m.file_type().is_file())
            && std::fs::read_to_string(&index)
                .is_ok_and(|t| t.contains(candidate.to_string_lossy().as_ref()))
        {
            return Some(folder);
        }
    }
    None
}

fn setup_failed_relocation(
    old_name: &str,
    new_stem: &str,
    body: &str,
) -> (
    tempfile::TempDir,
    Driver,
    window::Id,
    PathBuf,
    PathBuf,
    PathBuf,
    PathBuf,
) {
    let (dir, old) = pdf_in_folder(old_name, body);
    let target = old.with_file_name(format!("{new_stem}.pdf"));
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    driver.edit(id, note("Grading record"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|p| p.is_settled() && !notes_on_disk(&old).is_empty())
    }));
    let store = VersionStore::default_location().unwrap();
    let root = prev_store::paths::locations().unwrap().versions;
    let old_folder = version_folder_for(&root, &old).expect("old version folder");

    std::fs::write(&target, text_form_pdf("Stale target")).unwrap();
    store.keep(&target).unwrap();
    std::fs::remove_file(&target).unwrap();
    let new_folder = version_folder_for(&root, &target).expect("new version folder");

    let guard = ReadOnlyFolder::lock_dir(&new_folder);
    submit_rename(&mut driver, id, new_stem);
    let renamed = driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.path() == target));
    drop(guard);
    assert!(renamed);
    assert_eq!(
        driver.pdf(id).unwrap().unrelocated_version_paths(),
        std::slice::from_ref(&old)
    );
    (dir, driver, id, old, target, old_folder, new_folder)
}

/// Every kept file under `root` that still holds `words`. Other tests keep and
/// erase files of their own there meanwhile, so one that is gone holds nothing.
fn kept_with(root: &Path, words: &str) -> Vec<PathBuf> {
    fn there<T>(found: std::io::Result<T>) -> Option<T> {
        match found {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            found => Some(found.unwrap()),
        }
    }
    let list = |folder: &Path| -> Vec<PathBuf> {
        let entries = there(std::fs::read_dir(folder)).into_iter().flatten();
        entries.map(|entry| entry.unwrap().path()).collect()
    };
    let folders = list(root).into_iter().filter(|path| path.is_dir());
    let mut kept: Vec<_> = folders.flat_map(|folder| list(&folder)).collect();
    let scratch = tempfile::tempdir().unwrap();
    kept.retain(|path| {
        let Some(raw) = there(std::fs::read(path)) else {
            return false;
        };
        let copy = scratch.path().join("kept.pdf");
        std::fs::write(&copy, &raw).unwrap();
        raw.windows(words.len())
            .any(|part| part == words.as_bytes())
            || path.extension().is_some_and(|ext| ext == "pdf")
                && extract_pdftotext(&copy).contains(words)
    });
    kept
}

#[test]
fn relocation_failure_on_rename_still_erases_old_backups_on_redaction() {
    let store = VersionStore::default_location().unwrap();
    let root = prev_store::paths::locations().unwrap().versions;

    // Part A: reopen after failed relocate, apply redaction -> both version folders erased.
    let (_dir, mut driver, id, old, target, old_folder, new_folder) =
        setup_failed_relocation("Before.pdf", "After", "Private student work");
    assert_eq!(store.list(&old).len(), 1);
    driver.close_and_wait(id, AMPLE);
    let id = driver.open(&target);
    assert_eq!(
        driver.pdf(id).unwrap().unrelocated_version_paths(),
        std::slice::from_ref(&old)
    );
    assert!(!kept_with(&root, "Private student work").is_empty());
    add_redaction_and_settle(&mut driver, id, "redact-private-work");
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
    wait_settled(&mut driver, id);
    check_qpdf(&target);
    assert!(!extract_pdftotext(&target).contains("Private student work"));
    assert!(store.list(&old).is_empty() && store.list(&target).is_empty());
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .unrelocated_version_paths()
            .is_empty()
    );
    assert!(!old_folder.exists() && !new_folder.exists());
    assert!(kept_with(&root, "Private student work").is_empty());

    // Part B: failed forget retains path + warns, then later redaction erases once writable.
    let (_dir, mut driver, id, old, target, old_folder, _) =
        setup_failed_relocation("BeforeRetry.pdf", "AfterRetry", "Confidential retry text");
    add_redaction_and_settle(&mut driver, id, "redact-retry-1");
    let guard = ReadOnlyFolder::lock_dir(&old_folder);
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
    wait_settled(&mut driver, id);
    drop(guard);
    assert_eq!(
        driver.pdf(id).unwrap().unrelocated_version_paths(),
        std::slice::from_ref(&old)
    );
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .notice()
            .is_some_and(|n| n.starts_with("Could not delete earlier versions:"))
    );
    assert!(!store.list(&old).is_empty());
    add_redaction_and_settle(&mut driver, id, "redact-retry-2");
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
    wait_settled(&mut driver, id);
    assert!(
        driver
            .pdf(id)
            .unwrap()
            .unrelocated_version_paths()
            .is_empty()
    );
    assert!(store.list(&old).is_empty() && !old_folder.exists());
    check_qpdf(&target);
    assert!(!extract_pdftotext(&target).contains("Confidential retry text"));
}

#[path = "rename_closing.rs"]
mod rename_closing;

#[test]
fn renaming_markdown_or_photo_updates_recent_files_and_refuses_collisions() {
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;

    for markdown in [true, false] {
        let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
        let stem = if markdown { "Report.md" } else { "Figure.png" };
        let old = root.path().canonicalize().unwrap().join(stem);
        let new = old.with_file_name(format!("Reviewed {stem}"));
        if markdown {
            std::fs::write(&old, "# Report\n").unwrap();
        } else {
            ::image::RgbaImage::new(32, 24).save(&old).unwrap();
        }
        let original = std::fs::read(&old).unwrap();
        let mut d = Driver::timed(15);
        let request = d.prev.open_paths(vec![old.clone()]);
        d.add(request);
        assert!(d.run_until(AMPLE, |d| {
            let Some(doc) = d.prev.tab_showing(&old) else {
                return false;
            };
            let Some((window, _)) = d.prev.locate(doc) else {
                return false;
            };
            matches!(&d.prev.windows[&window].active_tab().content, Content::Document(r)
                if r.markdown.as_ref().is_some_and(|m| m.has_content())
                    || d.images(window).is_some_and(|i| i.shown_image().is_some()))
        }));
        let doc = d.prev.tab_showing(&old).unwrap();
        assert_eq!(
            d.prev.recent_menu_entries(),
            [(stem.to_owned(), old.clone())]
        );

        let submit = |d: &mut Driver, name: String| {
            if markdown {
                for a in [M::Name(true), M::RenameInput(name), M::Rename] {
                    d.send(Message::Markdown(doc, a));
                }
            } else {
                for a in [I::Named(true), I::ImageNamed(name), I::ImageRename] {
                    d.send(Message::Image(doc, a));
                }
            }
        };
        submit(&mut d, format!("Reviewed {stem}"));
        assert!(d.run_until(AMPLE, |d| d.prev.tab_showing(&new) == Some(doc)));
        assert!(!old.exists() && std::fs::read(&new).unwrap() == original && !d.prev.start_shown());
        assert_eq!(
            d.prev.recent_menu_entries(),
            [(format!("Reviewed {stem}"), new.clone())]
        );

        std::fs::write(&old, b"unrelated").unwrap();
        submit(&mut d, stem.to_owned());
        assert!(d.run_until(AMPLE, |d| d.prev.windows.values().any(|w| {
            matches!(&w.active_tab().content, Content::Document(r)
                if r.images.as_ref().is_some_and(|i| !i.notices().is_empty())
                    || r.markdown.as_ref().is_some_and(|m| m.notice().is_some()))
        })));
        assert_eq!(
            d.prev.recent_menu_entries(),
            [(format!("Reviewed {stem}"), new.clone())]
        );
        assert_eq!(std::fs::read(&old).unwrap(), b"unrelated");
        assert_eq!(std::fs::read(&new).unwrap(), original);
    }
}

/// Another app can put a different file under the open one's name. Renaming
/// must not move that one, and must still work after Cove's own saves.
#[test]
fn a_photo_or_markdown_file_replaced_by_another_app_is_never_renamed() {
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;
    for name in ["Figure.png", "Figure.svg", "Report.md"] {
        for (replaced, edited) in [(true, false), (false, true), (true, true)] {
            let case = format!("{name} replaced={replaced} edited={edited}");
            if edited && name.ends_with("svg") {
                continue;
            }
            let root = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
            let old = root.path().canonicalize().unwrap().join(name);
            let new = old.with_file_name(format!("Reviewed {name}"));
            match name {
                "Figure.png" => ::image::RgbaImage::new(32, 24).save(&old).unwrap(),
                "Figure.svg" => std::fs::write(
                    &old,
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#,
                )
                .unwrap(),
                _ => std::fs::write(&old, "# Report\n").unwrap(),
            }
            let markdown = name.ends_with("md");
            let mut d = Driver::timed(15);
            let (id, doc) = if markdown {
                d.open_markdown(&old, AMPLE)
            } else {
                let id = d.open(&old);
                (id, d.prev.doc(id))
            };
            let before = std::fs::read(&old).unwrap();
            if edited {
                if markdown {
                    use iced::widget::text_editor::{Action, Edit};
                    d.send_markdown(doc, M::ToggleEdit);
                    d.send_markdown(doc, M::EditAction(Action::Edit(Edit::Insert('!'))));
                    let save = d.prev.shortcut(doc, prev::shortcuts::Action::Save);
                    d.add(save);
                } else {
                    d.send_image(doc, I::Edit(prev::image::window::Edit::RotateRight));
                }
                assert!(
                    d.run_until(AMPLE, |d| d.prev.save_state(doc) == SaveState::Saved
                        && std::fs::read(&old).unwrap() != before),
                    "{case}"
                );
            }
            if replaced {
                let other = root.path().join("other");
                std::fs::write(&other, b"another student's work").unwrap();
                std::fs::rename(other, &old).unwrap();
            }
            let typed = format!("Reviewed {name}");
            if markdown {
                for message in [M::Name(true), M::RenameInput(typed), M::Rename] {
                    d.send_markdown(doc, message);
                }
            } else {
                for message in [I::Named(true), I::ImageNamed(typed), I::ImageRename] {
                    d.send_image(doc, message);
                }
            }
            if replaced {
                let told = |d: &Driver| {
                    d.images(id).is_some_and(|i| !i.notices().is_empty())
                        || matches!(&d.prev.windows[&id].active_tab().content,
                            Content::Document(r) if r.markdown.as_ref().is_some_and(|m| m.notice().is_some()))
                };
                assert!(d.run_until(AMPLE, told), "{case}");
                assert_eq!(
                    std::fs::read(&old).unwrap(),
                    b"another student's work",
                    "{case}"
                );
                assert!(!new.exists(), "{case}");
            } else {
                assert!(
                    d.run_until(AMPLE, |d| d.prev.tab_showing(&new) == Some(doc)),
                    "{case}"
                );
                assert!(!old.exists(), "{case}");
            }
        }
    }
}

/// Nothing from before a redaction is offered by Revert To, even when the
/// kept copies could not be deleted at the time.
#[test]
fn revert_to_never_offers_what_a_redaction_removed() {
    let store = VersionStore::default_location().unwrap();
    let root = prev_store::paths::locations().unwrap().versions;
    for stuck in [false, true] {
        let (_dir, path) = pdf_in_folder("Redacted.pdf", "Private diagnosis");
        let (mut driver, id) = Driver::timed(15).with_file(&path);
        driver.edit(id, note("Before"));
        wait_settled(&mut driver, id);
        assert!(driver.run_until(AMPLE, |_| store.offered(&path).len() == 1));
        add_redaction_and_settle(&mut driver, id, "redact-diagnosis");
        let folder = version_folder_for(&root, &path).unwrap();
        let guard = stuck.then(|| ReadOnlyFolder::lock_dir(&folder));
        driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
        wait_settled(&mut driver, id);
        drop(guard);
        check_qpdf(&path);
        assert!(!extract_pdftotext(&path).contains("Private diagnosis"));
        assert_eq!(!store.list(&path).is_empty(), stuck);

        // Now, and after another session has kept a version of its own.
        for later in [false, true] {
            let id = if later {
                driver.close_and_wait(id, AMPLE);
                let id = driver.open(&path);
                driver.edit(id, note("Later"));
                wait_settled(&mut driver, id);
                assert!(notes_on_disk(&path).iter().any(|n| n == "Later"));
                id
            } else {
                id
            };
            let task = driver.prev.shortcut(driver.prev.doc(id), Action::RevertTo);
            driver.add(task);
            assert!(driver.run_until(AMPLE, |d| { d.pdf(id).unwrap().versions_shown().is_some() }));
            let offered = driver.pdf(id).unwrap().versions_shown().unwrap().to_vec();
            assert_eq!(offered.len(), usize::from(later && !stuck));
            for version in offered {
                let copy = path.with_file_name("kept.pdf");
                let bytes = store.offered_contents(&path, &version).unwrap();
                std::fs::write(&copy, bytes).unwrap();
                check_qpdf(&copy);
                assert!(!extract_pdftotext(&copy).contains("Private diagnosis"));
            }
            driver.send_pdf(
                driver.prev.doc(id),
                pdf_window::Message::Revert(pdf_window::RevertMessage::Cancel),
            );
        }
    }
}

#[test]
fn missing_version_index_during_rename_does_not_leave_unredacted_backups() {
    const SECRET: &str = "Confidential unindexed grade";
    let (_dir, old) = pdf_in_folder("Unindexed.pdf", SECRET);
    assert!(extract_pdftotext(&old).contains(SECRET));
    let target = old.with_file_name("Renamed.pdf");
    let (mut driver, id) = Driver::new().with_file(&old);
    let store = VersionStore::default_location().unwrap();
    store.keep(&old).unwrap();
    let root = prev_store::paths::locations().unwrap().versions;
    let folder = version_folder_for(&root, &old).unwrap();
    std::fs::remove_file(folder.join("index.toml")).unwrap();
    submit_rename(&mut driver, id, "Renamed");
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.path() == target)));
    driver.close_and_wait(id, AMPLE);
    let id = driver.open(&target);
    add_redaction_and_settle(&mut driver, id, "redact-unindexed");
    driver.send_pdf(driver.prev.doc(id), pdf_window::Message::ApplyRedactions);
    wait_settled(&mut driver, id);
    assert!(!extract_pdftotext(&target).contains(SECRET));
    assert!(!folder.exists(), "unredacted backup survived");
}
