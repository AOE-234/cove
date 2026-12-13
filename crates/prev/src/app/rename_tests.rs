//! Headless end-to-end tests for simple rename from the name popover (wish #38).
//! Every test checks the real files on disk with `qpdf --check`, `pdftotext`,
//! inode comparison, and a fresh `MupdfEngine::open`.

use super::*;
use crate::app::save_tests::{Driver, field_on_disk, note, notes_on_disk};
use prev::pdf::viewer::PdfMessage;
use prev::pdf::viewer::editing::EditMessage;
use prev_pdf::engine::Engine;
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_store::bookmarks::{self, BookmarkStore};
use prev_store::versions::VersionStore;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::process::Command;
use std::time::Duration;

const AMPLE: Duration = Duration::from_secs(30);

/// A single-page PDF with real searchable page text `body` and a text form
/// field named `name`, so `qpdf --check`, `pdftotext`, and MuPDF can all
/// independently verify it on disk.
fn text_form_pdf(body: &str) -> Vec<u8> {
    let stream = format!("BT /F1 16 Tf 72 640 Td ({body}) Tj ET\n");
    let content_obj = format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len());
    let objects: Vec<Vec<u8>> = vec![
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
    ];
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

fn pdf_in_folder(name: &str, body: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let path = root.join(name);
    std::fs::write(&path, text_form_pdf(body)).unwrap();
    (dir, path)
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
        "qpdf --check failed on {}:\nstdout: {}\nstderr: {}",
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
    assert!(
        out.status.success(),
        "pdftotext failed on {}:\nstderr: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn verify_pdf_on_disk(path: &Path, expected_text: &str) {
    check_qpdf(path);
    let text = extract_pdftotext(path);
    assert!(
        text.contains(expected_text),
        "pdftotext of {} did not contain {:?}; got {:?}",
        path.display(),
        expected_text,
        text
    );
    let doc = MupdfEngine.open(path).unwrap();
    assert!(!doc.was_repaired(), "{} opened repaired", path.display());
}

fn click_field(driver: &mut Driver, id: window::Id, name: &str) {
    assert!(driver.run_until(AMPLE, |driver| {
        driver
            .pdf(id)
            .and_then(|pdf| pdf.viewer())
            .and_then(|viewer| viewer.markup.get(&0))
            .is_some_and(|markup| markup.fields.iter().any(|field| field.name == name))
    }));
    let viewer = driver.pdf(id).unwrap().viewer().unwrap();
    let center = viewer.markup[&0]
        .fields
        .iter()
        .find(|field| field.name == name)
        .unwrap()
        .rect
        .center();
    let (x, y) = viewer.layout.to_document(0, center).unwrap();
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Press {
            x,
            y,
            clicks: 1,
            link: None,
        }),
    ));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::Release { x, y }),
    ));
}

/// Opens the name popover with `typed` and submits Return.
fn submit_rename(driver: &mut Driver, id: window::Id, typed: &str) {
    if let Some(pdf) = driver.prev.pdf_mut(driver.prev.doc(id)) {
        let _ = pdf.open_name_popover_with_text(typed);
    }
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::RenameSubmitted,
    ));
}

#[test]
fn rename_settled_file_preserves_contents_and_moves_versions_and_bookmarks() {
    let _file = super::place_tests::bookmark_file_lock();
    let (_dir, old) = pdf_in_folder("student.pdf", "Maya Chen original submission");
    let new = old.with_file_name("Maya Chen Graded.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);

    // Bookmark page 1 and save one edit so VersionStore holds the original.
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ToggleBookmark(0),
    ));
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

    // Move reading position and open inspector before renaming.
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Viewer(PdfMessage::GoTo {
            page: 0,
            point: Some(prev_pdf::geometry::Point::new(0.0, 120.0)),
        }),
    ));
    let view_before = driver.pdf(id).unwrap().viewer().unwrap().view;
    let page_before = driver.pdf(id).unwrap().viewer().unwrap().current;
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ToggleInspector,
    ));

    // Type without .pdf: auto-appends .pdf.
    submit_rename(&mut driver, id, "Maya Chen Graded");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == new && !pdf.name_popover_open())
    }));

    // On-disk checks: old gone, new has same inode, valid PDF, text & note intact.
    assert!(!old.exists(), "old file must be gone");
    assert!(new.is_file(), "new file must exist");
    assert_eq!(
        inode_of(&new),
        ino_before,
        "same-volume rename preserves inode"
    );
    verify_pdf_on_disk(&new, "Maya Chen original submission");
    assert_eq!(notes_on_disk(&new), ["Initial comment"]);

    // Every in-app path holder updated in one turn.
    assert_eq!(driver.prev.title(id), "Maya Chen Graded.pdf");
    assert_eq!(driver.prev.tab_showing(&new), Some(driver.prev.doc(id)));
    assert_eq!(driver.prev.tab_showing(&old), None);
    let viewer_after = driver.pdf(id).unwrap().viewer().unwrap();
    assert_eq!(viewer_after.current, page_before);
    assert_eq!(viewer_after.view, view_before);
    let facts = prev::info::file_facts(driver.pdf(id).unwrap().path());
    assert!(facts.iter().any(|(_, v)| v == "Maya Chen Graded.pdf"));

    // Print produces a valid copy after rename (job title reads pdf.path().file_name()).
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Print,
    ));
    assert!(driver.run_until(AMPLE, |d| !d.printed.is_empty()));
    let printed_path = old.with_file_name("printed-check.pdf");
    std::fs::write(&printed_path, driver.printed.last().unwrap()).unwrap();
    verify_pdf_on_disk(&printed_path, "Maya Chen original submission");
    let _ = std::fs::remove_file(&printed_path);

    // Versions and bookmarks relocated cleanly with nothing left under old path.
    assert!(versions.list(&old).is_empty());
    assert_eq!(versions.list(&new).len(), 1);
    let bm = BookmarkStore::load_from(&bookmarks_path);
    assert!(bm.get(&old).is_empty());
    assert_eq!(bm.get(&new).len(), 1);
    assert_eq!(bm.get(&new)[0].page, 0);

    // Apply redactions after rename: no backup may remain under either path.
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ApplyRedactions,
    ));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));
    assert!(versions.list(&new).is_empty());
    assert!(versions.list(&old).is_empty());
}

#[test]
fn type_grade_and_press_return_at_once_waits_then_renames_with_grade() {
    // Part A: live uncommitted form field + Return at once.
    let (_dir, old) = pdf_in_folder("paper.pdf", "Student form quiz");
    let new = old.with_file_name("Maya_Field.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);

    click_field(&mut driver, id, "name");
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Edit(EditMessage::FieldInput("Grade 95/100".into())),
    ));
    assert!(driver.pdf(id).unwrap().is_typing());

    submit_rename(&mut driver, id, "Maya_Field");
    assert!(
        matches!(
            driver.pdf(id).unwrap().name_popover_phase(),
            Some(pdf_window::RenamePhase::WaitingToSettle { .. })
        ),
        "popover must wait in Saving… while the typed grade saves"
    );
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == new && !pdf.name_popover_open())
    }));

    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Student form quiz");
    assert_eq!(field_on_disk(&new, "name").value, "Grade 95/100");
    let renamed_ino = inode_of(&new);
    assert!(renamed_ino > 0);

    // A later grade saves to the renamed file and never recreates the old path.
    driver.edit(id, note("Bonus +2"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && notes_on_disk(&new) == ["Bonus +2"])
    }));
    assert!(!old.exists(), "later save must never recreate old path");
    check_qpdf(&new);

    // Part B: FreeText grade pasted (visible to pdftotext) + Return at once.
    let (_dir2, old2) = pdf_in_folder("essay.pdf", "Essay body text");
    let new2 = old2.with_file_name("Graded_Essay.pdf");
    let id2 = driver.open(&old2);
    driver.send(Message::Pdf(
        driver.prev.doc(id2),
        pdf_window::Message::Edit(EditMessage::PasteText("Grade 98 A+".into(), None)),
    ));
    submit_rename(&mut driver, id2, "Graded_Essay.pdf");
    assert!(matches!(
        driver.pdf(id2).unwrap().name_popover_phase(),
        Some(pdf_window::RenamePhase::WaitingToSettle { .. })
    ));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id2)
            .is_some_and(|pdf| pdf.path() == new2 && !pdf.name_popover_open())
    }));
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
fn taken_name_is_refused_and_both_files_stay_unchanged() {
    let (dir, path_a) = pdf_in_folder("student_a.pdf", "Student A work");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let path_b = root.join("student_b.pdf");
    std::fs::write(&path_b, text_form_pdf("Student B work")).unwrap();
    let hardlink = root.join("link_a.pdf");
    std::fs::hard_link(&path_a, &hardlink).unwrap();

    let ino_a = inode_of(&path_a);
    let ino_b = inode_of(&path_b);
    let bytes_a = std::fs::read(&path_a).unwrap();
    let bytes_b = std::fs::read(&path_b).unwrap();

    let mut driver = Driver::new();
    let id = driver.open(&path_a);

    // Attempt rename onto existing sibling file.
    submit_rename(&mut driver, id, "student_b.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id).and_then(|pdf| pdf.name_popover_error()).is_some()
    }));
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-taken").as_str())
    );

    // Attempt rename onto a hard link pointing to the same inode.
    submit_rename(&mut driver, id, "link_a.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id).and_then(|pdf| pdf.name_popover_error()).is_some()
    }));
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-taken").as_str())
    );

    // Attempt rename onto a path held open by another prev window.
    let _id_b = driver.open(&path_b);
    submit_rename(&mut driver, id, "student_b.pdf");
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-taken").as_str())
    );

    assert_eq!(driver.pdf(id).unwrap().path(), path_a);
    assert_eq!(driver.prev.title(id), "student_a.pdf");
    assert_eq!(inode_of(&path_a), ino_a);
    assert_eq!(inode_of(&path_b), ino_b);
    assert_eq!(std::fs::read(&path_a).unwrap(), bytes_a);
    assert_eq!(std::fs::read(&path_b).unwrap(), bytes_b);
    verify_pdf_on_disk(&path_a, "Student A work");
    verify_pdf_on_disk(&path_b, "Student B work");
}

#[test]
fn external_replacement_before_return_is_refused_and_replacement_stays_untouched() {
    let (_dir, old) = pdf_in_folder("student.pdf", "Student A original");
    let target = old.with_file_name("Renamed_A.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);

    // Another program replaces the file wholesale at the same path.
    let incoming = old.with_file_name("incoming.pdf");
    let replacement_bytes = text_form_pdf("Student B external replacement");
    std::fs::write(&incoming, &replacement_bytes).unwrap();
    std::fs::rename(&incoming, &old).unwrap();
    let replacement_ino = inode_of(&old);

    submit_rename(&mut driver, id, "Renamed_A.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id).and_then(|pdf| pdf.name_popover_error()).is_some()
    }));
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-changed").as_str())
    );
    assert!(!target.exists(), "nothing may move to the new name");
    assert_eq!(driver.pdf(id).unwrap().path(), old);
    assert_eq!(inode_of(&old), replacement_ino);
    assert_eq!(std::fs::read(&old).unwrap(), replacement_bytes);
    verify_pdf_on_disk(&old, "Student B external replacement");
}

#[test]
fn case_only_rename_on_case_insensitive_volume_updates_spelling_and_keeps_inode() {
    let (dir, old) = pdf_in_folder("quiz.pdf", "Geography quiz one");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let new = root.join("Quiz.pdf");
    let ino_before = inode_of(&old);

    let mut driver = Driver::new();
    let id = driver.open(&old);

    submit_rename(&mut driver, id, "Quiz.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == new && !pdf.name_popover_open())
    }));

    let entries: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, ["Quiz.pdf"]);
    assert_eq!(inode_of(&new), ino_before);
    verify_pdf_on_disk(&new, "Geography quiz one");
    assert_eq!(driver.prev.title(id), "Quiz.pdf");

    // Editing and saving after a case-only rename writes cleanly to Quiz.pdf.
    driver.edit(id, note("100 percent"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && notes_on_disk(&new) == ["100 percent"])
    }));
    let entries_after: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries_after, ["Quiz.pdf"]);
    verify_pdf_on_disk(&new, "Geography quiz one");
}

#[test]
fn rename_then_close_closes_without_prompt_and_keeps_file_correct() {
    // Part A: Close right after rename finishes.
    let (_dir, old) = pdf_in_folder("paper.pdf", "Midterm paper");
    let new = old.with_file_name("Midterm_Graded.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);
    driver.edit(id, note("88%"));
    submit_rename(&mut driver, id, "Midterm_Graded.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == new && !pdf.name_popover_open())
    }));

    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id)));
    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Midterm paper");
    assert_eq!(notes_on_disk(&new), ["88%"]);

    // Part B: Close sent on the very next turn while rename is in flight.
    let (_dir2, old2) = pdf_in_folder("lab.pdf", "Lab report");
    let new2 = old2.with_file_name("Lab_Graded.pdf");
    let id2 = driver.open(&old2);
    submit_rename(&mut driver, id2, "Lab_Graded.pdf");
    assert!(driver.pdf(id2).unwrap().rename_in_progress());
    driver.send(Message::CloseRequested(id2));
    assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id2)));
    assert!(!old2.exists());
    verify_pdf_on_disk(&new2, "Lab report");
}

#[test]
fn rename_then_share_targets_new_path_with_grade_and_preserves_stale_latch() {
    let (_dir, old) = pdf_in_folder("student.pdf", "Homework 4");
    let new = old.with_file_name("Maya_A_minus.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);
    driver.send(Message::WindowFocused(id));

    click_field(&mut driver, id, "name");
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Edit(EditMessage::FieldInput("A- 92".into())),
    ));
    submit_rename(&mut driver, id, "Maya_A_minus");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.path() == new && !pdf.name_popover_open())
    }));

    // Share target points to the renamed path, not the old one.
    let share_path = driver.prev.windows[&id]
        .active_tab()
        .content
        .share_path(false)
        .unwrap()
        .to_path_buf();
    assert_eq!(share_path, new);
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

    // Add a second grade after rename, immediately trigger Share before autosave.
    driver.edit(id, note("Checked"));
    driver.send(Message::External(External::SaveForShare));
    assert!(driver.run_until(AMPLE, |d| d.prev.share_wait.is_none()));
    assert_eq!(prev::share_macos::take_settled(), Some(true));
    assert!(!old.exists());
    verify_pdf_on_disk(&new, "Homework 4");
    assert_eq!(field_on_disk(&new, "name").value, "A- 92");
    assert_eq!(notes_on_disk(&new), ["Checked"]);

    // Control: whole-PDF export before rename keeps Share's stale latch true.
    let (dir2, old2) = pdf_in_folder("exported.pdf", "Whole export doc");
    let copy = dir2.path().join("copy.pdf");
    let new2 = old2.with_file_name("Exported_Renamed.pdf");
    let id2 = driver.open(&old2);
    driver.export(id2, &[], &copy);
    assert!(driver.run_until(AMPLE, |d| {
        copy.is_file() && d.pdf(id2).is_some_and(|p| p.is_settled())
    }));
    submit_rename(&mut driver, id2, "Exported_Renamed.pdf");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id2)
            .is_some_and(|pdf| pdf.path() == new2 && !pdf.name_popover_open())
    }));
    assert!(driver.pdf(id2).unwrap().share_status().stale);
    assert!(!driver.pdf(id2).unwrap().share_status().permits(true));
}

#[test]
fn escape_during_saving_cancels_wait_and_nothing_moves() {
    let (_dir, old) = pdf_in_folder("paper.pdf", "Draft grade paper");
    let target = old.with_file_name("ShouldNotMove.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);

    click_field(&mut driver, id, "name");
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::Edit(EditMessage::FieldInput("Grade 91".into())),
    ));
    submit_rename(&mut driver, id, "ShouldNotMove.pdf");
    assert!(matches!(
        driver.pdf(id).unwrap().name_popover_phase(),
        Some(pdf_window::RenamePhase::WaitingToSettle { .. })
    ));

    // Press Esc while line 2 shows "Saving…".
    let esc = driver.prev.shortcut(driver.prev.doc(id), Action::Escape);
    driver.add(esc);
    assert!(!driver.pdf(id).unwrap().name_popover_open());

    // Let the in-flight save finish: the grade lands in the original file and nothing moves.
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|pdf| pdf.is_settled() && field_on_disk(&old, "name").value == "Grade 91")
    }));
    driver.run_for(Duration::from_millis(300));
    assert!(old.is_file(), "original file must remain at old path");
    assert!(!target.exists(), "target file must never be created");
    assert_eq!(driver.pdf(id).unwrap().path(), old);
    verify_pdf_on_disk(&old, "Draft grade paper");
}

#[test]
fn save_failed_and_settle_timeout_refuse_cleanly() {
    // Part A: earlier save failure refuses rename with the paper's message.
    let (_dir, old) = pdf_in_folder("readonly.pdf", "Save failed doc");
    let target = old.with_file_name("ShouldNotRename.pdf");
    let folder = old.parent().unwrap().to_path_buf();
    let mut driver = Driver::new();
    let id = driver.open(&old);

    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
    driver.edit(id, note("Unsaved grade"));
    driver.send(Message::CloseRequested(id));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.save_failed())));
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();

    submit_rename(&mut driver, id, "ShouldNotRename.pdf");
    assert_eq!(
        driver.pdf(id).unwrap().name_popover_error(),
        Some(prev::fl!("rename-save-failed").as_str())
    );
    assert!(!target.exists());
    assert!(old.is_file());
    verify_pdf_on_disk(&old, "Save failed doc");

    // Part B: 10-second wait timeout shows message and keeps typed name.
    let (_dir2, old2) = pdf_in_folder("slow.pdf", "Slow save doc");
    let target2 = old2.with_file_name("TypedName.pdf");
    let id2 = driver.open(&old2);
    click_field(&mut driver, id2, "name");
    driver.send(Message::Pdf(
        driver.prev.doc(id2),
        pdf_window::Message::Edit(EditMessage::FieldInput("90".into())),
    ));
    submit_rename(&mut driver, id2, "TypedName.pdf");
    let wait_id = match driver.pdf(id2).unwrap().name_popover_phase() {
        Some(pdf_window::RenamePhase::WaitingToSettle { wait_id, .. }) => *wait_id,
        other => panic!("expected WaitingToSettle, got {other:?}"),
    };
    driver.send(Message::Pdf(
        driver.prev.doc(id2),
        pdf_window::Message::RenameWaitOver(wait_id),
    ));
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
    driver.run_for(Duration::from_millis(500));
    assert!(!target2.exists());
    assert!(old2.is_file());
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
        let mut driver = Driver::new();
        let id = driver.open(&old);

        if prior_save {
            driver.edit(id, note("First grade, already written"));
            assert!(driver.run_until(AMPLE, |d| {
                d.pdf(id).is_some_and(|pdf| {
                    pdf.is_settled() && notes_on_disk(&old) == ["First grade, already written"]
                })
            }));
            let versions = VersionStore::default_location().unwrap();
            assert_eq!(versions.list(&old).len(), 1);
        }

        // Leave Alpha's grade live in the form field.
        let grade = if prior_save {
            "Alpha second grade"
        } else {
            "Alpha 93"
        };
        click_field(&mut driver, id, "name");
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::Edit(EditMessage::FieldInput(grade.into())),
        ));
        assert!(driver.pdf(id).unwrap().is_typing());

        // Another program replaces the open file wholesale with Beta.
        let replacement = text_form_pdf("Beta external replacement");
        let incoming = old.with_file_name("Incoming.pdf");
        std::fs::write(&incoming, &replacement).unwrap();
        std::fs::rename(&incoming, &old).unwrap();
        let beta_ino = inode_of(&old);

        // Open the name popover (without closing the live field) and submit Return.
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ToggleNamePopover,
        ));
        assert!(driver.pdf(id).unwrap().is_typing());
        let stem = target.file_stem().unwrap().to_string_lossy().into_owned();
        let paste = iced::widget::text_editor::Edit::Paste(std::sync::Arc::new(stem));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::NamePopoverAction(iced::widget::text_editor::Action::Edit(paste)),
        ));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::RenameSubmitted,
        ));

        // Let any accidental tasks run to prove nothing saves over Beta or moves it.
        driver.run_for(Duration::from_millis(400));

        assert_eq!(
            driver.pdf(id).unwrap().name_popover_phase(),
            Some(&pdf_window::RenamePhase::Editing),
            "prior_save={prior_save}: popover must return to Editing"
        );
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_error(),
            Some(prev::fl!("rename-changed").as_str()),
            "prior_save={prior_save}: popover must refuse with rename-changed"
        );
        assert!(
            old.is_file(),
            "prior_save={prior_save}: Beta must remain at old path"
        );
        assert!(
            !target.exists(),
            "prior_save={prior_save}: target must not exist"
        );
        assert_eq!(
            inode_of(&old),
            beta_ino,
            "prior_save={prior_save}: Beta inode changed"
        );
        assert_eq!(
            std::fs::read(&old).unwrap(),
            replacement,
            "prior_save={prior_save}: Beta bytes changed"
        );
        verify_pdf_on_disk(&old, "Beta external replacement");

        // Alpha's live grade stays in the window and remains exportable to a copy.
        assert!(
            driver.pdf(id).unwrap().is_typing(),
            "prior_save={prior_save}: live form edit must remain in editor"
        );
        let export_dir = tempfile::tempdir().unwrap();
        let copy = export_dir.path().join("Alpha_recovery.pdf");
        let commit = driver
            .prev
            .with_pdf(driver.prev.doc(id), pdf_window::PdfWindow::commit_typing);
        driver.add(commit);
        let handle = driver.pdf(id).unwrap().document().unwrap().clone();
        let copy_out = copy.clone();
        flatten(block_on(handle.export(
            ExportOptions::default(),
            Box::new(move |bytes| {
                prev_store::atomic::write_checked(&copy_out, bytes).map_err(|e| e.to_string())
            }),
        )))
        .unwrap();
        verify_pdf_on_disk(&copy, "ALPHA");
        assert_eq!(field_on_disk(&copy, "name").value, grade);
        assert_eq!(inode_of(&old), beta_ino);
        assert_eq!(std::fs::read(&old).unwrap(), replacement);
    }

    // Missing file and symlink replacement with a live field also refuse before settle-save.
    for make_symlink in [false, true] {
        let (dir, old) = pdf_in_folder("LiveEdit.pdf", "ALPHA live field");
        let target = old.with_file_name("ShouldNotCreate.pdf");
        let mut driver = Driver::new();
        let id = driver.open(&old);
        click_field(&mut driver, id, "name");
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::Edit(EditMessage::FieldInput("Alpha 88".into())),
        ));
        std::fs::remove_file(&old).unwrap();
        let decoy = dir.path().join("decoy.pdf");
        let decoy_bytes = text_form_pdf("Beta symlink target");
        if make_symlink {
            std::fs::write(&decoy, &decoy_bytes).unwrap();
            std::os::unix::fs::symlink(&decoy, &old).unwrap();
        }
        submit_rename(&mut driver, id, "ShouldNotCreate");
        driver.run_for(Duration::from_millis(300));
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_error(),
            Some(prev::fl!("rename-changed").as_str())
        );
        assert!(!target.exists());
        assert!(driver.pdf(id).unwrap().is_typing());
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
            let mut driver = Driver::new();
            let id = driver.open(&old);
            driver.send(Message::WindowFocused(id));

            submit_rename(&mut driver, id, "Graded");
            assert!(driver.pdf(id).unwrap().rename_in_progress());

            // Real async clipboard paste queued behind the in-flight rename, holding
            // delivery of its Edited acknowledgement.
            let task = driver.prev.update(Message::Pdf(
                driver.prev.doc(id),
                pdf_window::Message::Pasted(Ok(prev::paste::Clip::Text("Paste grade 86".into()))),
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
            assert!(
                driver
                    .pdf(id)
                    .unwrap()
                    .viewer()
                    .unwrap()
                    .has_edits_in_flight()
            );
            assert!(driver.pdf(id).unwrap().has_unsaved_in_flight_edits());

            let _ = prev::share_macos::take_settled();
            match action {
                "close" => driver.send(Message::CloseRequested(id)),
                "quit" => driver.quit(id),
                _ => driver.send(Message::External(External::SaveForShare)),
            }

            // Must not complete immediately while rename and in-flight paste are unsettled.
            assert!(!driver.closed.contains(&id), "{action} closed early");
            assert!(!driver.exited, "{action} quit early");
            if action == "share" {
                assert!(driver.prev.share_wait.is_some(), "share settled early");
            }

            if deliver_reply {
                // Wait until the rename itself finishes, then deliver the held edit reply.
                assert!(
                    driver.run_until(AMPLE, |d| { d.pdf(id).is_some_and(|p| p.path() == target) })
                );
                driver.send(reply);
            } else {
                drop(reply);
            }

            assert!(
                driver.run_until(AMPLE, |d| match action {
                    "close" => d.closed.contains(&id),
                    "quit" => d.exited,
                    _ => d.prev.share_wait.is_none(),
                }),
                "{action} (deliver_reply={deliver_reply}) did not complete"
            );
            if action == "share" {
                assert_eq!(prev::share_macos::take_settled(), Some(true));
            }
            assert!(!old.exists(), "{action}: old path must be gone");
            verify_pdf_on_disk(&target, "Student paper pending clipboard");
            verify_pdf_on_disk(&target, "Paste grade 86");
            let notes = notes_on_disk(&target);
            assert!(
                notes.iter().any(|n| n.contains("Paste grade 86")),
                "{action} (deliver_reply={deliver_reply}): pasted grade missing on disk: {notes:?}"
            );
        }
    }
}

#[test]
fn opening_target_during_inflight_rename_focuses_existing_window_without_duplicate() {
    use iced::futures::StreamExt;
    use iced_runtime::Action as Run;
    use iced_runtime::window::Action as WindowAction;

    let (_dir, old) = pdf_in_folder("Before.pdf", "Opening from Finder");
    let target = old.with_file_name("After.pdf");
    let target_lower = old.with_file_name("after.pdf");
    let mut driver = Driver::new();
    let id = driver.open(&old);

    submit_rename(&mut driver, id, "After");
    assert_eq!(
        driver.pdf(id).unwrap().pending_rename_target(),
        Some(target.as_path())
    );

    // Let the filesystem move finish without dispatching the UI Renamed reply yet.
    let until = std::time::Instant::now() + AMPLE;
    while !target.is_file() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(target.is_file(), "move on disk did not complete");
    assert_eq!(driver.prev.tab_showing(&target), Some(driver.prev.doc(id)));
    assert_eq!(
        driver.prev.tab_showing(&target_lower),
        Some(driver.prev.doc(id))
    );

    // Open via both open_document and open_paths (exact and case-variant spelling).
    let open_doc = driver.prev.open_document(target.clone());
    let mut stream = iced_runtime::task::into_stream(open_doc).unwrap();
    let focused_doc = iced::futures::executor::block_on(async {
        let mut saw_focus = false;
        while let Some(action) = stream.next().await {
            if matches!(action, Run::Window(WindowAction::GainFocus(win)) if win == id) {
                saw_focus = true;
            }
        }
        saw_focus
    });
    assert!(focused_doc, "open_document must focus the existing window");
    assert_eq!(
        driver.prev.windows.len(),
        1,
        "must not open a second window"
    );

    let open_paths = driver.prev.open_paths(vec![target_lower.clone()]);
    let routed = super::tab_open::finish_probes(&mut driver.prev, open_paths);
    driver.add(routed);
    assert_eq!(
        driver.prev.windows[&id].tabs.len(),
        1,
        "the completed probe must reuse the tab before Renamed is delivered"
    );
    assert_eq!(driver.prev.windows.len(), 1);

    // Once the Renamed reply lands, reservation clears and the single writer keeps grades.
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|p| p.path() == target && p.pending_rename_target().is_none())
    }));
    assert_eq!(driver.prev.windows.len(), 1);
    assert_eq!(driver.prev.tab_showing(&target), Some(driver.prev.doc(id)));
    assert_eq!(driver.prev.tab_showing(&old), None);

    driver.edit(id, note("GRADE FIRST WINDOW"));
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id)
            .is_some_and(|p| p.is_settled() && notes_on_disk(&target) == ["GRADE FIRST WINDOW"])
    }));
    verify_pdf_on_disk(&target, "Opening from Finder");
    assert_eq!(notes_on_disk(&target), ["GRADE FIRST WINDOW"]);

    // A refused rename also clears the reserved target path.
    let sibling = target.with_file_name("Taken.pdf");
    std::fs::write(&sibling, text_form_pdf("Taken sibling")).unwrap();
    submit_rename(&mut driver, id, "Taken");
    assert!(driver.run_until(AMPLE, |d| {
        d.pdf(id).and_then(|p| p.name_popover_error()).is_some()
    }));
    assert_eq!(driver.pdf(id).unwrap().pending_rename_target(), None);
    assert_eq!(driver.prev.tab_showing(&sibling), None);
}

#[test]
fn page_move_drop_into_renaming_window_keeps_sheet_in_source_while_control_moves() {
    for during_rename in [false, true] {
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

        let mut driver = Driver::new();
        let a = driver.open(&source);
        let b = driver.open(&target);
        driver.send(Message::SurfaceKnown(a, Some(0xA001)));
        driver.send(Message::SurfaceKnown(b, Some(0xB002)));
        assert!(!prev::dnd::is_surface_blocked(0xB002));

        if during_rename {
            submit_rename(&mut driver, b, "RenamedTarget");
            assert!(driver.pdf(b).unwrap().rename_in_progress());
            assert!(
                prev::dnd::is_surface_blocked(0xB002),
                "AppKit drop delegate must refuse drops on a renaming surface"
            );
            assert!(!prev::dnd::is_surface_blocked(0xA001));

            // Also verify DragEvent::Dropped directly on a renaming surface refuses
            // and cancels the source move synchronously.
            driver
                .prev
                .pdf_mut(driver.prev.doc(a))
                .unwrap()
                .set_outgoing_pages(vec![0]);
            driver.prev.drag_origin = Some(driver.prev.doc(a));
            let t = driver.prev.handle_drag(DragEvent::Dropped {
                surface: 0xB002,
                x: 0.0,
                y: 0.0,
                mime: prev::paste::PAGES_TYPE.to_owned(),
                data: page_bytes.clone(),
                action: prev::drag::Action::Move,
            });
            driver.add(t);
            let t = driver.prev.handle_drag(DragEvent::SourceEnded {
                action: Some(prev::drag::Action::Move),
            });
            driver.add(t);
        }

        // Exact headless DropDecoded + SourceEnded sequence.
        driver
            .prev
            .pdf_mut(driver.prev.doc(a))
            .unwrap()
            .set_outgoing_pages(vec![0]);
        driver.prev.drag_origin = Some(driver.prev.doc(a));
        driver.send(Message::DropDecoded(
            driver.prev.doc(b),
            0.0,
            0.0,
            prev::drag::Action::Move,
            prev::drag::Dropped::Pages(std::sync::Arc::new(page_bytes)),
            true,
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
        let source_text = extract_pdftotext(&source);
        let target_text = extract_pdftotext(&end_target);
        if during_rename {
            assert!(
                source_text.contains("PAGE THAT MUST SURVIVE")
                    && source_text.contains("Second source sheet"),
                "source lost page during rename refusal: {source_text:?}"
            );
            assert!(
                target_text.contains("Target sheet")
                    && !target_text.contains("PAGE THAT MUST SURVIVE"),
                "renaming destination should stay intact: {target_text:?}"
            );
        } else {
            assert!(
                !source_text.contains("PAGE THAT MUST SURVIVE")
                    && source_text.contains("Second source sheet"),
                "settled move should remove page from source: {source_text:?}"
            );
            assert!(
                target_text.contains("Target sheet")
                    && target_text.contains("PAGE THAT MUST SURVIVE"),
                "settled move should insert page into destination: {target_text:?}"
            );
        }
    }
}

/// Finds the exact version-store subdirectory for `doc_path` without scanning
/// sibling folders (which may belong to parallel tests using blocking pipes).
fn version_folder_for(versions_root: &Path, doc_path: &Path) -> Option<PathBuf> {
    let candidates = [
        Some(doc_path.to_path_buf()),
        std::fs::canonicalize(doc_path).ok(),
    ];
    for candidate in candidates.into_iter().flatten() {
        #[cfg(unix)]
        let bytes = {
            use std::os::unix::ffi::OsStrExt;
            candidate.as_os_str().as_bytes().to_vec()
        };
        #[cfg(windows)]
        let bytes = {
            use std::os::windows::ffi::OsStrExt;
            candidate
                .as_os_str()
                .encode_wide()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<u8>>()
        };
        let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
        let folder = versions_root.join(format!("{hash:016x}"));
        let index = folder.join("index.toml");
        if std::fs::symlink_metadata(&index).is_ok_and(|meta| meta.file_type().is_file())
            && let Ok(text) = std::fs::read_to_string(&index)
            && text.contains(candidate.to_string_lossy().as_ref())
        {
            return Some(folder);
        }
    }
    None
}

#[test]
fn relocation_failure_on_rename_still_erases_old_backups_on_redaction() {
    let store_locations = || prev_store::paths::locations().unwrap().versions;

    // Part A: VersionStore::relocate fails during rename, permissions recover,
    // and ApplyRedactions after reopening erases both version folders.
    {
        let (_dir, old) = pdf_in_folder("Before.pdf", "Private student work");
        let target = old.with_file_name("After.pdf");
        let mut driver = Driver::new();
        let mut id = driver.open(&old);

        driver.edit(id, note("Grading record"));
        assert!(driver.run_until(AMPLE, |d| {
            d.pdf(id)
                .is_some_and(|p| p.is_settled() && !notes_on_disk(&old).is_empty())
        }));

        let store = VersionStore::default_location().unwrap();
        let root = store_locations();
        assert_eq!(store.list(&old).len(), 1);
        let old_folder = version_folder_for(&root, &old).expect("old version folder");

        // Block relocation for this target path only (safe alongside parallel tests)
        // by making the destination version folder read-only during rename.
        std::fs::write(&target, text_form_pdf("Stale target")).unwrap();
        store.keep(&target).unwrap();
        std::fs::remove_file(&target).unwrap();
        let new_folder = version_folder_for(&root, &target).expect("new version folder");
        std::fs::set_permissions(&new_folder, std::fs::Permissions::from_mode(0o555)).unwrap();

        submit_rename(&mut driver, id, "After");
        let renamed = driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.path() == target));
        std::fs::set_permissions(&new_folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(
            renamed,
            "rename should still succeed when version relocate fails"
        );
        assert_eq!(
            driver.pdf(id).unwrap().unrelocated_version_paths(),
            std::slice::from_ref(&old)
        );
        assert_eq!(
            store.list(&old).len(),
            1,
            "old backup remained after failed relocate"
        );

        driver.send(Message::CloseRequested(id));
        assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id)));
        id = driver.open(&target);
        assert_eq!(
            driver.pdf(id).unwrap().unrelocated_version_paths(),
            std::slice::from_ref(&old)
        );

        // Add redaction covering "Private student work" and apply it.
        let redaction = prev_pdf::annotation::Annotation::new(
            "redact-private-work",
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
        assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));

        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ApplyRedactions,
        ));
        assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));

        check_qpdf(&target);
        assert!(
            !extract_pdftotext(&target).contains("Private student work"),
            "redacted PDF still exposes redacted text"
        );
        assert!(
            store.list(&old).is_empty(),
            "old-path backup survived redaction"
        );
        assert!(
            store.list(&target).is_empty(),
            "new-path backup survived redaction"
        );
        assert!(
            driver
                .pdf(id)
                .unwrap()
                .unrelocated_version_paths()
                .is_empty()
        );
        assert!(
            !old_folder.exists(),
            "old version folder still exists on disk"
        );
        assert!(
            !new_folder.exists(),
            "new version folder still exists on disk"
        );

        // Scan every file anywhere under the version store root to confirm
        // no unredacted copy of "Private student work" survives on disk.
        for folder in std::fs::read_dir(&root).unwrap().flatten() {
            if let Ok(entries) = std::fs::read_dir(folder.path()) {
                for file in entries.flatten() {
                    let path = file.path();
                    if let Ok(raw) = std::fs::read(&path) {
                        assert!(
                            !raw.windows(b"Private student work".len())
                                .any(|w| w == b"Private student work"),
                            "unredacted raw backup survived at {}",
                            path.display()
                        );
                    }
                    if path.extension().and_then(|e| e.to_str()) == Some("pdf")
                        && let Ok(out) = Command::new("pdftotext")
                            .args([path.to_str().unwrap(), "-"])
                            .output()
                        && out.status.success()
                    {
                        let text = String::from_utf8_lossy(&out.stdout);
                        assert!(
                            !text.contains("Private student work"),
                            "unredacted backup survived at {}",
                            path.display()
                        );
                    }
                }
            }
        }
    }

    // Part B: If old-path cleanup still fails during redaction, the path is
    // retained, an honest warning is surfaced, and a later cleanup erases it
    // once permissions recover.
    {
        let (_dir, old) = pdf_in_folder("BeforeRetry.pdf", "Confidential retry text");
        let target = old.with_file_name("AfterRetry.pdf");
        let mut driver = Driver::new();
        let id = driver.open(&old);

        driver.edit(id, note("Prior note"));
        assert!(driver.run_until(AMPLE, |d| {
            d.pdf(id)
                .is_some_and(|p| p.is_settled() && !notes_on_disk(&old).is_empty())
        }));

        let store = VersionStore::default_location().unwrap();
        let root = store_locations();
        let old_folder = version_folder_for(&root, &old).expect("old retry folder");

        std::fs::write(&target, text_form_pdf("Stale retry target")).unwrap();
        store.keep(&target).unwrap();
        std::fs::remove_file(&target).unwrap();
        let new_folder = version_folder_for(&root, &target).expect("new retry folder");
        std::fs::set_permissions(&new_folder, std::fs::Permissions::from_mode(0o555)).unwrap();

        submit_rename(&mut driver, id, "AfterRetry");
        let renamed = driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.path() == target));
        std::fs::set_permissions(&new_folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(renamed);

        // Keep old_folder read-only during first redaction so forget(&old) fails.
        let redaction = prev_pdf::annotation::Annotation::new(
            "redact-retry-1",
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
        assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));

        std::fs::set_permissions(&old_folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ApplyRedactions,
        ));
        let settled = driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled()));
        std::fs::set_permissions(&old_folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(settled);

        assert_eq!(
            driver.pdf(id).unwrap().unrelocated_version_paths(),
            std::slice::from_ref(&old),
            "failed forget must retain unrelocated path"
        );
        assert!(
            driver
                .pdf(id)
                .unwrap()
                .notice()
                .is_some_and(|n| n.starts_with("Could not delete earlier versions:")),
            "expected honest warning, got {:?}",
            driver.pdf(id).unwrap().notice()
        );

        // Once permissions recover, a subsequent ApplyRedactions erases the retained backup.
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ApplyRedactions,
        ));
        assert!(driver.run_until(AMPLE, |d| d.pdf(id).is_some_and(|p| p.is_settled())));
        assert!(
            driver
                .pdf(id)
                .unwrap()
                .unrelocated_version_paths()
                .is_empty()
        );
        assert!(store.list(&old).is_empty());
        assert!(!old_folder.exists());
        check_qpdf(&target);
        assert!(!extract_pdftotext(&target).contains("Confidential retry text"));
    }
}

/// Saves synthetic PDFs for independent readback when requested.
fn record_file(path: &Path, label: &str) {
    check_qpdf(path);
    if let Some(dir) = std::env::var_os("PREV_RENAME_REVIEW_PDFS") {
        let target = PathBuf::from(dir).join(format!(
            "{label}--{}",
            path.file_name().unwrap().to_string_lossy()
        ));
        std::fs::copy(path, target).unwrap();
    }
}

#[test]
fn reviewer_actual_export_after_rename_refusal() {
    let mut problems = Vec::new();
    for mode in ["fresh", "previously-saved", "overwrite-in-place", "symlink"] {
        let (_dir, old) = pdf_in_folder("Student.pdf", "Alpha biology assessment");
        let target = old.with_file_name("Graded.pdf");
        let copy = old.with_file_name("Recovered.pdf");
        let mut driver = Driver::new();
        let id = driver.open(&old);
        if mode == "previously-saved" {
            driver.edit(id, note("First grade was saved"));
            assert!(driver.run_until(AMPLE, |d| {
                d.pdf(id).unwrap().is_settled() && notes_on_disk(&old) == ["First grade was saved"]
            }));
            assert_eq!(
                VersionStore::default_location().unwrap().list(&old).len(),
                1
            );
        }
        click_field(&mut driver, id, "name");
        let grade = "Rubric grade 91";
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::Edit(EditMessage::FieldInput(grade.into())),
        ));
        assert!(driver.pdf(id).unwrap().is_typing());

        let beta = text_form_pdf("Beta external assessment for another student");
        let beta_path = old.with_file_name("Incoming.pdf");
        std::fs::write(&beta_path, &beta).unwrap();
        let alpha_inode = inode_of(&old);
        match mode {
            "overwrite-in-place" => std::fs::write(&old, &beta).unwrap(),
            "symlink" => {
                std::fs::remove_file(&old).unwrap();
                std::os::unix::fs::symlink(&beta_path, &old).unwrap();
            }
            _ => std::fs::rename(&beta_path, &old).unwrap(),
        }
        let replacement_inode = inode_of(&old);
        assert_eq!(
            alpha_inode == replacement_inode,
            mode == "overwrite-in-place"
        );
        record_file(&old, &format!("{mode}-before"));

        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::ToggleNamePopover,
        ));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::NamePopoverAction(iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Paste(std::sync::Arc::new("Graded".into())),
            )),
        ));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::RenameSubmitted,
        ));
        driver.run_for(Duration::from_millis(200));
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_phase(),
            Some(&pdf_window::RenamePhase::Editing)
        );
        assert_eq!(
            driver.pdf(id).unwrap().name_popover_error(),
            Some(prev::fl!("rename-changed").as_str())
        );
        assert!(driver.pdf(id).unwrap().is_typing());
        assert!(driver.pdf(id).unwrap().save_failed());
        assert!(!target.exists());
        assert_eq!(inode_of(&old), replacement_inode);
        assert_eq!(std::fs::read(&old).unwrap(), beta);
        record_file(&old, &format!("{mode}-after-refusal"));

        // Real toolbar action and file-chooser reply. All subsequent messages and writes
        // are dispatched normally. Do not call the worker's export or commit method.
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::CloseNamePopover,
        ));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::PageAction(pdf_window::PageAction::Export),
        ));
        driver.send(Message::Pdf(
            driver.prev.doc(id),
            pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(copy.clone())))),
        ));
        let exported = driver.run_until(AMPLE, |_| copy.is_file());
        driver.run_for(Duration::from_millis(1700));
        let source_ok = std::fs::read(&old).is_ok_and(|bytes| bytes == beta)
            && inode_of(&old) == replacement_inode;
        let recovered_grade = exported.then(|| field_on_disk(&copy, "name").value);
        let alpha_ok = exported
            && extract_pdftotext(&copy).contains("Alpha biology assessment")
            && !extract_pdftotext(&copy).contains("Beta external assessment")
            && recovered_grade.as_deref() == Some(grade)
            && (mode != "previously-saved" || notes_on_disk(&copy) == ["First grade was saved"]);
        if exported {
            record_file(&copy, &format!("{mode}-export"));
        }
        if old.exists() {
            record_file(&old, &format!("{mode}-after-export"));
        }
        if mode == "symlink" {
            record_file(&beta_path, "symlink-referent-after-export");
        }
        eprintln!(
            "{mode}: original inode {alpha_inode}, replacement inode {replacement_inode}, final entry inode {}, symlink {}, Beta exact at original path {source_ok}, recovery contains Alpha and grade {alpha_ok}, renamed target exists {}",
            inode_of(&old),
            old.is_symlink(),
            target.exists()
        );
        if !source_ok || !alpha_ok || target.exists() {
            problems.push(mode);
        }
    }
    assert!(
        problems.is_empty(),
        "Export recovery failed for {problems:?}"
    );
}

fn walk_version_pdfs(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk_version_pdfs(&path, files);
        } else if std::fs::read(&path).unwrap().starts_with(b"%PDF") {
            files.push(path);
        }
    }
}

fn check_later_redaction(reopen: bool) {
    let case = if reopen { "reopened" } else { "same-window" };
    let secret = format!("Private student work {case}");
    let (_dir, old) = pdf_in_folder("Original.pdf", &secret);
    let target = old.with_file_name("Renamed.pdf");
    let mut driver = Driver::new();
    let mut id = driver.open(&old);
    driver.edit(id, note("Rubric marker"));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).unwrap().is_settled()
        && !notes_on_disk(&old).is_empty()));
    let store = VersionStore::default_location().unwrap();
    let root = prev_store::paths::locations().unwrap().versions;
    assert_eq!(store.list(&old).len(), 1);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();
    submit_rename(&mut driver, id, "Renamed");
    let done = driver.run_until(AMPLE, |d| d.pdf(id).unwrap().path() == target);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(done);
    assert_eq!(store.list(&old).len(), 1);
    assert!(driver.pdf(id).unwrap().notice().is_some());
    let old_backup = old.with_file_name("Backup-before.pdf");
    std::fs::write(
        &old_backup,
        store.contents(&old, &store.list(&old)[0]).unwrap(),
    )
    .unwrap();
    record_file(&old_backup, case);
    if reopen {
        driver.send(Message::CloseRequested(id));
        assert!(driver.run_until(AMPLE, |d| d.closed.contains(&id)));
        id = driver.open(&target);
    }
    let redaction = prev_pdf::annotation::Annotation::new(
        "review-redaction",
        prev_pdf::annotation::Kind::Redact,
        prev_pdf::geometry::Rect::new(0., 110., 611., 200.),
    );
    driver.edit(
        id,
        prev::pdf::viewer::editing::AgentEdit::Add {
            page: 0,
            annotation: redaction,
        },
    );
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).unwrap().is_settled()));
    driver.send(Message::Pdf(
        driver.prev.doc(id),
        pdf_window::Message::ApplyRedactions,
    ));
    assert!(driver.run_until(AMPLE, |d| d.pdf(id).unwrap().is_settled()));
    assert!(!extract_pdftotext(&target).contains(&secret));
    record_file(&target, case);
    let mut all = vec![];
    walk_version_pdfs(&root, &mut all);
    let mut surviving = 0;
    for path in &all {
        // Other legacy probes in this test process may have independent fixture histories.
        let out = Command::new("qpdf")
            .arg("--check")
            .arg(path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", path);
        if extract_pdftotext(path).contains(&secret) {
            record_file(path, &format!("{case}-surviving"));
            surviving += 1;
        }
    }
    eprintln!(
        "{case}: scanned {} PDFs, old versions {}, new versions {}, readable prior backups {surviving}, notice {:?}",
        all.len(),
        store.list(&old).len(),
        store.list(&target).len(),
        driver.pdf(id).unwrap().notice()
    );
    assert_eq!(surviving, 0);
}

#[test]
#[ignore = "changes shared version-store permissions; run each probe in its own test process"]
fn reviewer_redaction_same_window() {
    check_later_redaction(false);
}

#[test]
#[ignore = "changes shared version-store permissions; run each probe in its own test process"]
fn reviewer_redaction_after_reopen() {
    check_later_redaction(true);
}

// A default SVG
// export must keep a see-through shape visible (JPEG) and see-through (PNG).
#[test]
fn astra_panel_svg_cutout_survives_jpeg_and_switching_back_to_png() {
    use image_window::Message as Image;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("minus-sign.svg");
    // A white square with a transparent minus sign cut out of its center.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100"><path fill="white" fill-rule="evenodd" d="M0 0h100v100H0z M26 46h48v8H26z"/></svg>"#;
    std::fs::write(&path, svg).unwrap();
    let mut d = Driver::new();
    let opening = d.prev.open_images(vec![(path.clone(), Source::Svg)]);
    d.add(opening);
    let id = *d.prev.windows.keys().next().unwrap();
    assert!(d.run_until(AMPLE, |d| d.images(id).is_some_and(|i| i.shown_image().is_some())));
    let doc = d.prev.doc(id);
    let mut center = Vec::new();
    for format in ["jpeg", "png"] {
        let copy = dir.path().join(format!("export.{format}"));
        d.send(Message::Image(doc, Image::Export));
        d.send(Message::Image(doc, Image::ExportFormat(format)));
        d.send(Message::Image(doc, Image::ExportTarget(Ok(Some((copy.clone(), Vec::new()))))));
        assert!(d.run_until(AMPLE, |_| copy.is_file()));
        let image = ::image::open(&copy).unwrap().to_rgba8();
        let pixel = image.get_pixel(image.width() / 2, image.height() / 2).0;
        println!("{} center {:?}, body {:?}", format, pixel, image.get_pixel(10, 10).0);
        if let Ok(dir) = std::env::var("ASTRA_EXPORT_EVIDENCE") {
            std::fs::copy(copy, std::path::Path::new(&dir).join(format!("cutout.{format}"))).unwrap();
        }
        center.push(pixel);
    }
    assert_eq!(std::fs::read(path).unwrap(), svg);
    assert!(center[0][0] < 40 && center[1][3] == 0, "minus sign must remain visible in JPEG and transparent in PNG");
}

fn rename_from_reader(markdown: bool) {
    use prev::image::window::Message as I;
    use prev::markdown::Message as M;
    // Ordinary recent files must be outside the disposable drag folder.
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
    let mut d = Driver::new();
    let request = d.prev.open_paths(vec![old.clone()]);
    d.add(request);
    assert!(d.run_until(AMPLE, |d| {
        let Some(doc) = d.prev.tab_showing(&old) else {
            return false;
        };
        let Some((window, _)) = d.prev.locate(doc) else {
            return false;
        };
        match &d.prev.windows[&window].active_tab().content {
            Content::Document(reader) => {
                reader.markdown.as_ref().is_some_and(|m| m.has_content())
                    || d.images(window).is_some_and(|i| i.shown_image().is_some())
            }
            _ => false,
        }
    }));
    let doc = d.prev.tab_showing(&old).unwrap();
    assert_eq!(
        d.prev.recent_menu_entries(),
        [(stem.to_owned(), old.clone())]
    );
    let submit = |d: &mut Driver, name: String| {
        if markdown {
            for action in [M::Name(true), M::RenameInput(name), M::Rename] {
                d.send(Message::Markdown(doc, action));
            }
        } else {
            for action in [I::Named(true), I::ImageNamed(name), I::ImageRename] {
                d.send(Message::Image(doc, action));
            }
        }
    };
    submit(&mut d, format!("Reviewed {stem}"));
    assert!(d.run_until(AMPLE, |d| d.prev.tab_showing(&new) == Some(doc)));
    assert!(!old.exists());
    assert_eq!(std::fs::read(&new).unwrap(), original);
    assert!(!d.prev.start_shown());
    assert_eq!(
        d.prev.recent_menu_entries(),
        [(format!("Reviewed {stem}"), new.clone())]
    );
    // A collision cannot rewrite the menu or either file. A
    // notice confirms the refusal has finished.
    std::fs::write(&old, b"unrelated").unwrap();
    submit(&mut d, stem.to_owned());
    assert!(d.run_until(AMPLE, |d| d.prev.windows.values().any(|w| {
        let Content::Document(reader) = &w.active_tab().content else {
            return false;
        };
        reader
            .images
            .as_ref()
            .is_some_and(|i| !i.notices().is_empty())
            || reader
                .markdown
                .as_ref()
                .is_some_and(|m| m.notice().is_some())
    })));
    assert_eq!(
        d.prev.recent_menu_entries(),
        [(format!("Reviewed {stem}"), new.clone())]
    );
    assert_eq!(std::fs::read(&old).unwrap(), b"unrelated");
    assert_eq!(std::fs::read(&new).unwrap(), original);
}

#[test]
fn renaming_a_markdown_file_updates_the_other_readers_recent_files() {
    rename_from_reader(true);
}

#[test]
fn renaming_a_photo_updates_the_other_readers_recent_files() {
    rename_from_reader(false);
}
