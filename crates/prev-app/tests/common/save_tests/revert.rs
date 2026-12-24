//! File ▸ Revert To for PDFs and photos. What each revert leaves is read
//! back from the files by qpdf, not only through Cove.
use super::*;
use prev_store::versions::{Version, VersionStore};

fn shown(driver: &Driver, id: window::Id) -> Option<Vec<Version>> {
    let versions = match driver.pdf(id) {
        Some(pdf) => pdf.versions_shown(),
        None => driver.images(id)?.versions_shown(),
    };
    versions.map(<[Version]>::to_vec)
}

/// Chooses File ▸ Revert To and waits for its list, newest first.
#[track_caller]
fn versions(driver: &mut Driver, id: window::Id) -> Vec<Version> {
    let task = driver.prev.shortcut(driver.prev.doc(id), Action::RevertTo);
    driver.add(task);
    assert!(driver.run_until(LIMIT, |d| shown(d, id).is_some()));
    shown(driver, id).unwrap()
}

fn choose(driver: &mut Driver, id: window::Id, version: &Version) {
    use pdf_window::{Message::Revert, RevertMessage};
    let doc = driver.prev.doc(id);
    driver.send_pdf(doc, Revert(RevertMessage::Ask(version.clone())));
    driver.send_pdf(doc, Revert(RevertMessage::Confirm));
}

/// Waits for a revert and what it leaves. The file is not read before Cove is
/// done with it: a stick does not let a file be moved while it is read. Cove
/// says for ten seconds only why it refused, so that ends the wait at once.
#[track_caller]
fn assert_reverted(driver: &mut Driver, id: window::Id, holds: impl Fn() -> bool) {
    driver.run_until(LIMIT, |d| {
        let pdf = d.pdf(id).unwrap();
        pdf.notice().is_some() || pdf.can_revert() && holds()
    });
    let pdf = driver.pdf(id).unwrap();
    assert!(pdf.can_revert() && holds(), "{:?}", pdf.notice());
}

#[track_caller]
fn save_note(driver: &mut Driver, id: window::Id, path: &Path, text: &str) {
    driver.edit(id, note(text));
    assert!(driver.run_until(LIMIT, |d| {
        d.pdf(id).unwrap().is_settled() && notes_on_disk(path).iter().any(|n| n == text)
    }));
}

/// The notes qpdf finds in the file.
#[track_caller]
fn assert_notes(path: &Path, present: &[&str], absent: &[&str]) {
    qpdf_check(path);
    let file = qpdf_whole_file(path);
    for text in present {
        assert!(file.contains(text), "{text} is missing");
    }
    for text in absent {
        assert!(!file.contains(text), "{text} is still there");
    }
}

/// Typing not saved yet goes into the version kept first, the page stays,
/// and the revert can itself be reverted.
#[test]
fn a_pdf_goes_back_and_forward_again_and_stays_on_its_page() {
    let dir = crate::app::test_folder();
    let path = dir.path().join("packet.pdf");
    prev_test_kit::place::numbered_packet(&path, &[(612, 792); 5]);
    let original = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::timed(600_000).with_file(&path);
    driver.send_viewer(
        driver.prev.doc(id),
        prev::pdf::viewer::PdfMessage::GoTo {
            page: 3,
            point: None,
        },
    );
    let page = driver.viewer(id).current;
    assert_eq!(page, 3);
    // Autosave is minutes away: opening the list writes this.
    driver.edit(id, note("GradeBeforeRevert"));
    let list = versions(&mut driver, id);
    assert_eq!(list.len(), 1);
    assert_notes(&path, &["GradeBeforeRevert"], &[]);

    choose(&mut driver, id, &list[0]);
    assert_reverted(&mut driver, id, || {
        settled(|| std::fs::read(&path)) == original
    });
    assert_notes(&path, &[], &["GradeBeforeRevert"]);
    assert_eq!(driver.viewer(id).current, page);
    assert_eq!(driver.pdf(id).unwrap().notice(), None);

    // The file as it was, note and all, is now the newest version.
    let list = versions(&mut driver, id);
    assert_eq!(list.len(), 2);
    choose(&mut driver, id, &list[0]);
    assert_reverted(&mut driver, id, || {
        settled(|| std::fs::read(&path)) != original
    });
    assert_notes(&path, &["GradeBeforeRevert"], &[]);
    // The reopened document still saves.
    driver.edit(id, note("AfterRevert"));
    driver.close_and_wait(id, LIMIT);
    assert_notes(&path, &["GradeBeforeRevert", "AfterRevert"], &[]);
}

/// Two students' PDFs with one name in two folders keep their own lists.
#[test]
fn pdfs_of_the_same_name_are_never_offered_each_others_versions() {
    let dir = crate::app::test_folder();
    let mut files = Vec::new();
    let mut driver = Driver::timed(15);
    for student in ["Ada", "Grace"] {
        let folder = dir.path().join(student);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("essay.pdf");
        std::fs::write(&path, form_pdf()).unwrap();
        let id = driver.open(&path);
        save_note(&mut driver, id, &path, &format!("{student}First"));
        files.push((id, path));
    }
    let (ada, ada_path) = files[0].clone();
    let (grace, grace_path) = files[1].clone();
    // A second session of Ada's file keeps a version holding her note.
    driver.close_and_wait(ada, LIMIT);
    let ada = driver.open(&ada_path);
    save_note(&mut driver, ada, &ada_path, "AdaSecond");
    let list = versions(&mut driver, ada);
    assert_eq!(list.len(), 2);
    assert_eq!(versions(&mut driver, grace).len(), 1);
    let grace_before = std::fs::read(&grace_path).unwrap();
    // Ada's version means nothing to Grace's file.
    choose(&mut driver, grace, &list[0]);
    driver.run_for(Duration::from_millis(300));
    assert_eq!(std::fs::read(&grace_path).unwrap(), grace_before);

    choose(&mut driver, ada, &list[0]);
    assert_reverted(&mut driver, ada, || {
        notes_on_disk(&ada_path) == ["AdaFirst"]
    });
    assert_notes(&ada_path, &["AdaFirst"], &["AdaSecond", "Grace"]);
    assert_eq!(std::fs::read(&grace_path).unwrap(), grace_before);
}

/// A renamed PDF keeps its list. A file another program puts at the path
/// has none, and one put there while the list is open is left alone.
#[test]
fn a_renamed_pdf_keeps_its_versions_and_a_replaced_one_does_not() {
    let (_dir, old) = form_in_folder();
    let path = old.with_file_name("graded.pdf");
    let (mut driver, id) = Driver::timed(15).with_file(&old);
    save_note(&mut driver, id, &old, "Mine");
    submit_rename(&mut driver, id, "graded");
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().path() == path));
    let list = versions(&mut driver, id);
    assert_eq!(list.len(), 1);

    let theirs = another_programs_file();
    replace_on_disk(&path, &theirs);
    choose(&mut driver, id, &list[0]);
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().notice().is_some()));
    assert_eq!(std::fs::read(&path).unwrap(), theirs);

    driver.close_and_wait(id, LIMIT);
    let id = driver.open(&path);
    assert!(versions(&mut driver, id).is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
}

fn another_programs_file() -> Vec<u8> {
    let mut theirs = form_pdf();
    theirs.extend_from_slice(b"\n% another program\n");
    theirs
}

/// The list waits for a save that fails, and then does not open.
#[test]
fn nothing_is_reverted_while_the_file_cannot_be_written() {
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::timed(600_000).with_file(&path);
    let before = std::fs::read(&path).unwrap();
    let guard = ReadOnlyFolder::lock_parent(&path);
    driver.edit(id, note("Unsaved"));
    let task = driver.prev.shortcut(driver.prev.doc(id), Action::RevertTo);
    driver.add(task);
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().save_failed()));
    driver.run_for(Duration::from_millis(100));
    drop(guard);
    assert_eq!(shown(&driver, id), None);
    assert!(!driver.pdf(id).unwrap().can_revert());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// A locked PDF asks for its password again after a revert.
#[test]
fn a_password_protected_pdf_reverts_and_stays_locked() {
    let (_dir, path) = form_in_folder();
    std::fs::write(&path, protect_pdf(&form_pdf(), "key")).unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut driver = Driver::timed(15);
    let id = driver.open_locked(&path, "key");
    driver.edit(id, note("Locked grade"));
    assert!(driver.run_until(LIMIT, |d| {
        d.pdf(id).unwrap().is_settled() && settled(|| std::fs::read(&path)) != original
    }));
    let list = versions(&mut driver, id);
    choose(&mut driver, id, &list[0]);
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().is_locked()));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let doc = driver.prev.doc(id);
    driver.send_pdf(doc, pdf_window::Message::PasswordChanged("key".into()));
    driver.send_pdf(doc, pdf_window::Message::SubmitPassword);
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().viewer().is_some()));
}

/// A photo: a turn not saved yet is written, then undone by the revert.
/// Marks are never thrown away for it.
#[test]
fn a_photo_reverts_from_the_same_list_and_keeps_its_marks() {
    let (_dir, path) = png_in_folder(60, 40);
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    driver.edit_image(doc, image_window::Edit::RotateRight);
    let list = versions(&mut driver, id);
    assert_eq!((list.len(), image_size(&path)), (1, (40, 60)));
    driver.send_image(doc, image_window::Message::AskRevert(list[0].clone()));
    driver.send_image(doc, image_window::Message::Revert(list[0].clone()));
    assert!(driver.run_until(LIMIT, |d| {
        image_size(&path) == (60, 40) && d.images(id).unwrap().can_mark_up()
    }));
    let store = VersionStore::default_location().unwrap();
    assert_eq!(store.offered(&path).len(), 2);

    let before = std::fs::read(&path).unwrap();
    driver.open_photo_markup(id, Some("Mark"), LIMIT);
    let task = driver.prev.shortcut(doc, Action::RevertTo);
    driver.add(task);
    driver.run_for(Duration::from_millis(200));
    assert_eq!(shown(&driver, id), None);
    let images = driver.images(id).unwrap();
    assert!(images.notices().iter().any(|n| n.contains("markup")));
    assert!(images.agent_markup().is_some());
    assert_eq!(std::fs::read(&path).unwrap(), before);
}
