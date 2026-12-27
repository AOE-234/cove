use super::*;
use crate::saving::SaveState;

#[test]
fn an_edit_queued_for_a_photo_that_cannot_open_is_a_failed_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "photo.png", 8, 5, [9, 9, 9, 255]);
    let (mut win, _) = ImageWindow::open(vec![(path, PNG)]);
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert_eq!(win.save_state(), SaveState::Saving);
    let load = win.items[0].load;
    let _ = win.update(Message::Loaded(0, load, Err("damaged".into())));
    assert!(win.pending_edits.is_empty());
    assert_eq!(win.save_state(), SaveState::Failed);
    win.discarded = true;
    assert_eq!(win.save_state(), SaveState::Saved);
}

#[test]
fn one_photo_still_drawing_never_hides_another_that_waits_to_be_saved() {
    let dir = tempfile::tempdir().unwrap();
    let entries = ["1.png", "2.png"].map(|name| (write_png(&dir, name, 8, 5, [9; 4]), PNG));
    for drawing in [0, 1] {
        let mut win = open_loaded(entries.to_vec());
        for index in [0, 1] {
            let _ = win.update(Message::Select(index));
            let _ = win.update(Message::Edit(Edit::RotateRight));
            let shown = win.shown_mut(index).unwrap();
            let edits = shown.editor.as_ref().unwrap().generation;
            shown.full_wanted = false;
            shown.kept_generation = 0;
            shown.full_rendering = (index == drawing).then_some(edits);
        }
        let states: Vec<_> = win.unsaved_rendering().map(|(.., busy)| busy).collect();
        assert_eq!(states, [drawing == 0, drawing == 1]);
        assert_eq!(win.save_state(), SaveState::Owed);
        win.items[1].save_failed = true;
        assert_eq!(win.save_state(), SaveState::Failed);
    }
}

#[test]
fn external_replacement_keeps_an_unsaved_svg_turn() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diagram.svg");
    let write = |file: &Path, width| {
        std::fs::write(file, format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="80"><rect width="90" height="60"/></svg>"#)).unwrap();
    };
    write(&path, 120);
    let mut win = open_loaded(vec![(path.clone(), Source::Svg)]);
    let replacement = dir.path().join("replacement.svg");
    write(&replacement, 240);
    std::fs::rename(replacement, &path).unwrap();
    let _ = win.update(Message::FileChangedOnDisk);
    assert!(win.live_reload_in_flight);
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert!(win.edited_picture_paths().any(|p| p == path));
    let _ = win.update(Message::LiveReloaded(
        0,
        win.live_reload_generation,
        load(&path, Source::Svg),
    ));
    assert!(win.edited_picture_paths().any(|p| p == path));
    let _ = win.update(Message::FileChangedOnDisk);
    assert!(!win.live_reload_in_flight);
}
