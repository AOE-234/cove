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
fn a_native_close_after_a_save_failure_still_offers_recovery() {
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
fn a_native_close_during_typing_writes_the_live_field() {
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    click_field(&mut d, w, "name");
    d.send_edit(d.prev.doc(w), EditMessage::FieldInput("Grade B".into()));
    d.send(Message::WindowClosed(w));
    assert!(d.run_until(LIMIT, |d| d.exited));
    assert_eq!(field_on_disk(&path, "name").value, "Grade B");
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

#[test]
fn unexpected_close_preserves_markdown_draft_for_saving() {
    use iced::widget::text_editor;
    use markdown::Message as M;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "exam").unwrap();
    let mut d = Driver::new();
    let (window, doc) = d.open_markdown(&path, LIMIT);
    d.send_markdown(doc, M::ToggleEdit);
    d.send_markdown(
        doc,
        M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
    );
    d.send(Message::WindowClosed(window));
    assert!(d.prev.locate(doc).is_some());
    d.send_markdown(doc, M::SaveEdit);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Saved));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "!exam");
}

#[test]
fn unexpected_close_preserves_photo_markup_for_export() {
    let (dir, path) = png_in_folder(500, 400);
    let original = ::image::open(&path).unwrap().to_rgba8();
    let (mut d, window) = Driver::new().with_file(&path);
    let doc = d.prev.doc(window);
    d.open_photo_markup(window, Some("Grade A"), LIMIT);
    d.send(Message::WindowClosed(window));
    let (recovered, _) = d.prev.locate(doc).expect("photo draft still open");
    assert!(d.images(recovered).unwrap().has_unexported_markup());
    let export = dir.path().join("marked.png");
    d.export_photo_png(recovered, &export);
    assert!(d.run_until(LIMIT, |_| export.exists()));
    assert!(::image::open(export).unwrap().to_rgba8() != original);
    assert!(::image::open(path).unwrap().to_rgba8() == original);
}
