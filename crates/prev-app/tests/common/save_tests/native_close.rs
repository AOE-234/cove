use super::*;

#[test]
fn a_refused_final_write_after_window_closed_keeps_the_grade_exportable() {
    let (_dir, path) = form_in_folder();
    let (_other, same_name) = form_in_folder();
    let before = std::fs::read(&path).unwrap();
    let (mut d, w) = Driver::new().with_file(&path);
    let other = d.open(&same_name);
    let guard = ReadOnlyFolder::lock_parent(&path);
    d.edit(w, fill(&path, "Grade A"));
    d.send(Message::WindowClosed(w));
    d.quit(other);
    assert!(d.run_until(LIMIT, |d| d.exited || d.prev.tab_showing(&path).is_some()));
    drop(guard);
    assert!(!d.exited && !d.prev.quit_in_progress());
    let doc = d.prev.tab_showing(&path).expect("the refused PDF is back");
    assert_eq!(d.prev.save_state(doc), SaveState::Failed);
    let (window, _) = d.prev.locate(doc).unwrap();
    assert!(d.pdf(window).unwrap().blocks_title_bar_drag());
    assert!(
        d.run_until(Duration::from_secs(2), |d| {
            d.viewer(window)
                .markup
                .get(&0)
                .is_some_and(|page| page.fields.iter().any(|field| field.value == "Grade A"))
        }),
        "the recovered window must show the queued field change"
    );
    let recovered = path.with_file_name("Recovered.pdf");
    d.unsaved_choice(doc, pdf_window::UnsavedChoice::Export);
    d.send_pdf(
        doc,
        pdf_window::Message::Export(pdf_window::ExportMessage::Target(Ok(Some(
            recovered.clone(),
        )))),
    );
    assert!(d.run_until(LIMIT, |_| recovered.is_file()));
    assert_eq!(field_on_disk(&recovered, "name").value, "Grade A");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(field_on_disk(&same_name, "name").value, "");
}

#[test]
fn a_window_gone_after_a_save_failure_still_offers_recovery() {
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    let guard = ReadOnlyFolder::lock_parent(&path);
    d.edit(w, note("Final"));
    d.save_now(w);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(d.prev.doc(w))
        == SaveState::Failed));
    drop(guard);
    d.send(Message::WindowClosed(w));
    let doc = d.prev.tab_showing(&path).expect("the refused PDF is back");
    let (reopened, _) = d.prev.locate(doc).unwrap();
    assert!(d.pdf(reopened).unwrap().blocks_title_bar_drag());
    d.unsaved_choice(doc, pdf_window::UnsavedChoice::Discard);
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert!(notes_on_disk(&path).is_empty());
}

#[test]
fn a_window_gone_during_typing_writes_the_live_field() {
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    click_field(&mut d, w, "name");
    d.send_edit(d.prev.doc(w), EditMessage::FieldInput("Grade B".into()));
    d.send(Message::WindowClosed(w));
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(field_on_disk(&path, "name").value, "Grade B");
}

/// A program that lets nobody else replace the file keeps the last write from
/// it. The window comes back, and writes as soon as the file is let go.
#[test]
fn a_last_write_another_program_holds_off_is_made_once_it_lets_go() {
    use std::os::windows::fs::OpenOptionsExt;
    const READ_AND_WRITE: u32 = 3;
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    let holder = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(READ_AND_WRITE)
        .open(&path)
        .unwrap();
    d.edit(w, fill(&path, "Grade A"));
    d.send(Message::WindowClosed(w));
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&path).is_some()));
    assert!(!d.exited);
    assert_eq!(field_on_disk(&path, "name").value, "");
    drop(holder);
    let doc = d.prev.tab_showing(&path).unwrap();
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
    assert_eq!(field_on_disk(&path, "name").value, "Grade A");
}

#[test]
fn a_closed_window_releases_its_idle_combine_drop_only() {
    use crate::app::combine_ui::CombineDialog;
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    let (_dir2, other) = form_in_folder();
    let other = d.open(&other);
    let temp = tempfile::NamedTempFile::new().unwrap().into_temp_path();
    let copy = temp.to_path_buf();
    d.prev.combine_dialog = Some(CombineDialog {
        window: Some(w),
        temp_files: vec![temp],
        ..Default::default()
    });
    d.send(Message::WindowClosed(other));
    assert!(copy.exists());
    d.send(Message::WindowClosed(w));
    assert!(!copy.exists());
}
