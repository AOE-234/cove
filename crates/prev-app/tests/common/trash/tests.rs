//! Move to Trash from Cove, through the real app, headless.

use super::*;
use crate::app::save_tests::{Driver, field_on_disk, fill, form_in_folder, note, notes_on_disk};
use keyboard::key::Named;
use prev::pdf::viewer::editing::EditMessage;
use prev::saving::pdf_file_identity;
use std::time::Duration;

mod late_arrival;

const LIMIT: Duration = Duration::from_secs(30);

fn marker() -> String {
    format!("cove-trash-test-{}", std::process::id())
}

fn check_moved_photo(driver: &mut Driver, photo: &Path, original: &[u8]) {
    assert!(driver.run_until(LIMIT, |_| !photo.exists()));
    let path = prev_store::trash::isolated_destination(photo);
    assert!(path.starts_with(std::env::temp_dir()));
    assert_eq!(std::fs::read(path).expect("test photo in Trash"), original);
}

fn recent_folder(prev: &mut Prev, names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let paths: Vec<PathBuf> = names
        .iter()
        .map(|name| {
            let path = folder.join(format!("{}-{name}", marker()));
            std::fs::write(&path, name.as_bytes()).unwrap();
            path
        })
        .collect();
    prev.recent_files = paths
        .iter()
        .map(|path| start::RecentFile::at(path.clone()))
        .collect();
    (dir, paths)
}

fn start_window(prev: &mut Prev) -> window::Id {
    let id = window::Id::unique();
    let tab = prev.new_tab(Content::Start(start::Start {
        viewport: 704.0,
        ..Default::default()
    }));
    prev.windows
        .insert(id, Window::new(tab, Size::new(1100.0, 760.0)));
    id
}

fn cmd_backspace() -> (Key, Modifiers) {
    (Key::Named(Named::Backspace), Modifiers::COMMAND)
}

fn picked(prev: &Prev, id: window::Id) -> Vec<PathBuf> {
    match &prev.windows[&id].active_tab().content {
        Content::Start(start) => start.picked.clone(),
        Content::Document(_) => panic!("not a Start window"),
    }
}

fn last_question(prev: &Prev) -> u64 {
    *prev.trash_questions.keys().last().expect("warning shown")
}

fn bare() -> Prev {
    crate::app::save_tests::isolate_stores();
    Prev::with_settings(prev_test_kit::settings(), None, None)
}

fn pick(prev: &mut Prev, id: window::Id, path: &Path, mode: start::Pick) {
    let _ = prev.update(Message::StartPick(id, path.to_path_buf(), mode));
}

fn answer(prev: &mut Prev, confirm: bool, dont_ask: bool) {
    let ticket = last_question(prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, confirm, dont_ask,
    )));
}

fn temp_photo(name: &str) -> (tempfile::TempDir, PathBuf, Vec<u8>) {
    let dir = crate::app::test_folder();
    let photo = std::fs::canonicalize(dir.path())
        .unwrap()
        .join(format!("{}-{name}.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let original = std::fs::read(&photo).unwrap();
    (dir, photo, original)
}

#[test]
fn picking_several_files_moves_exactly_those_and_cancel_or_empty_moves_nothing() {
    // 1. Toggle 2 of 4 -> confirm moves only those 2, keeps others, Put Back works.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png", "c.md", "d.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[2], start::Pick::Toggle);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    assert_eq!(picked(&prev, id), [files[0].clone(), files[2].clone()]);
    let (key, mods) = cmd_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    let (title, detail) = prev.trash_asked.last().unwrap().clone();
    assert_eq!(title, "Move 2 files to the Trash?");
    assert!(detail.contains(&name_of(&files[0])) && detail.contains(&name_of(&files[2])));
    assert!(!detail.contains(&name_of(&files[1])));
    assert!(files.iter().all(|f| f.exists()));
    answer(&mut prev, true, false);
    let landed = std::mem::take(&mut prev.trash_landed);
    assert!(!files[0].exists() && !files[2].exists() && files[1].exists() && files[3].exists());
    assert_eq!(landed.len(), 2);
    for (moved, name) in landed.iter().zip(["a.pdf", "c.md"]) {
        assert!(moved.components().any(|p| p.as_os_str() == ".Trash"));
        assert_eq!(std::fs::read_to_string(moved).unwrap(), name);
    }
    let recent: Vec<_> = prev.recent_files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(recent, [files[1].clone(), files[3].clone()]);
    assert!(picked(&prev, id).is_empty() && prev.trash_notes.is_empty());
    std::fs::rename(&landed[0], &files[0]).unwrap();
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "a.pdf");

    // 2. Cancel (even with "Don't ask again") moves nothing and leaves setting true.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    let _ = prev.update(Message::StartContext(
        id,
        start::Target {
            path: files[0].clone(),
            picture: None,
        },
        iced::Point::new(80., 120.),
    ));
    let (key, mods) = cmd_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    answer(&mut prev, false, true);
    assert!(files.iter().all(|f| f.exists()));
    assert!(prev.trash_landed.is_empty() && prev.trash_batches.is_empty());
    assert!(prev.settings.ask_before_trash && prev.recent_files.len() == 2);

    // 3. Nothing picked -> ⌘⌫ does nothing.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    let (key, mods) = cmd_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    assert!(prev.trash_asked.is_empty() && prev.trash_questions.is_empty() && files[0].exists());
    assert!(!prev.can_trash_front(&prev.windows[&id]));
}

fn picking(prev: &Prev, id: window::Id) -> bool {
    match &prev.windows[&id].active_tab().content {
        Content::Start(start) => start.picking(),
        Content::Document(_) => panic!("not a Start window"),
    }
}

#[test]
fn files_not_visibly_picked_never_leave_start_in_picking_mode() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf", "c.pdf"]);
    let id = start_window(&mut prev);
    for arrow_first in [false, true] {
        if arrow_first {
            let _ = prev.update(Message::StartMove(id, start::Move::Down));
        }
        let _ = prev.trash_from_start(id, Some(files[1].clone()));
        answer(&mut prev, false, false);
        assert!(files[1].exists() && !picking(&prev, id), "{arrow_first}");
    }

    for file in &files[..2] {
        pick(&mut prev, id, file, start::Pick::Toggle);
    }
    let both = picked(&prev, id);
    assert!(both.contains(&files[0]) && picking(&prev, id));
    for gone in [&files[0], &files[1]] {
        std::fs::remove_file(gone).unwrap();
        let left: Vec<_> = files.iter().filter(|file| file.exists()).collect();
        let listed = left.iter().map(|f| ((*f).clone(), f.metadata().unwrap()));
        let _ = prev.set_recent_files(listed.collect());
        assert!(!picked(&prev, id).contains(gone));
    }
    assert!(picked(&prev, id).is_empty() && !picking(&prev, id));
}

#[test]
fn start_filter_shift_click_cmd_a_and_right_click_targeting() {
    // 1. ⌘⌫ inside non-empty filter edits filter and moves nothing; empty filter asks.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let (key, mods) = cmd_backspace();
    let _ = prev.update(Message::StartQuery(id, "pdf".into()));
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    let _ = prev.update(Message::StartArrowCaptured(id, key.clone(), mods));
    assert!(prev.trash_asked.is_empty());
    let _ = prev.update(Message::StartQuery(id, String::new()));
    let _ = prev.update(Message::StartArrowCaptured(id, key.clone(), mods));
    assert!(prev.trash_asked.is_empty());
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    let _ = prev.update(Message::StartQuery(id, String::new()));
    let _ = prev.update(Message::StartArrowCaptured(id, key, mods));
    assert_eq!(
        prev.trash_asked.last().map(|(t, _)| t.clone()),
        Some(format!("Move “{}” to the Trash?", name_of(&files[1])))
    );
    assert!(files.iter().all(|f| f.exists()));

    // 2. Shift-click extends from anchor; ⌘A respects active kind filter.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png", "c.pdf", "d.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    pick(&mut prev, id, &files[3], start::Pick::Extend);
    assert_eq!(picked(&prev, id), files[1..].to_vec());
    pick(&mut prev, id, &files[0], start::Pick::Extend);
    assert_eq!(picked(&prev, id), files[..2].to_vec());
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    assert_eq!(picked(&prev, id), [files[1].clone()]);
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    assert_eq!(picked(&prev, id), files);
    let _ = prev.update(Message::StartKind(id, start::Kind::Pdf));
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    let Content::Start(start) = &prev.windows[&id].active_tab().content else {
        unreachable!()
    };
    assert_eq!(
        start.picked_shown(&prev.recent_files),
        [files[0].clone(), files[2].clone(), files[3].clone()]
    );
    assert!(prev.can_trash_front(&prev.windows[&id]));

    // 3. Right-click on unpicked targets only that file; on picked targets all picked.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf", "c.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    let _ = prev.trash_from_start(id, Some(files[2].clone()));
    assert_eq!(
        prev.trash_asked.last().unwrap().0,
        format!("Move “{}” to the Trash?", name_of(&files[2]))
    );
    assert_eq!(picked(&prev, id), [files[2].clone()]);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    let _ = prev.trash_from_start(id, Some(files[0].clone()));
    assert_eq!(
        prev.trash_asked.last().unwrap().0,
        "Move 2 files to the Trash?"
    );
}

#[test]
fn start_trash_handles_replaced_missing_pending_save_and_dont_ask_again() {
    let (key, mods) = cmd_backspace();

    // 1. Replaced after asking stays untouched with note.
    let mut prev = bare();
    let (dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    let other = dir.path().join("other");
    std::fs::write(&other, "a new version, longer").unwrap();
    std::fs::rename(&other, &files[0]).unwrap();
    answer(&mut prev, true, false);
    assert_eq!(
        std::fs::read_to_string(&files[0]).unwrap(),
        "a new version, longer"
    );
    let (title, detail) = prev.trash_notes.last().unwrap().clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Trash", name_of(&files[0]))
    );
    assert!(detail.contains("Another app changed it") && prev.recent_files.len() == 1);

    // 2. Missing file is reported while remaining picked files still move.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    std::fs::remove_file(&files[0]).unwrap();
    answer(&mut prev, true, false);
    let landed = std::mem::take(&mut prev.trash_landed);
    assert_eq!(landed.len(), 1);
    assert!(!files[1].exists());
    let (_, detail) = prev.trash_notes.last().unwrap().clone();
    assert!(detail.contains(&name_of(&files[0])) && detail.contains("no longer there"));

    // 3. "Don't ask again" skips next prompt; setting restores it.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    answer(&mut prev, true, true);
    assert!(!prev.settings.ask_before_trash && !files[0].exists());
    let asked = prev.trash_asked.len();
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    assert_eq!(prev.trash_asked.len(), asked);
    assert!(!files[1].exists());
    let _ = prev.update(Message::AskBeforeTrashToggled(true));
    assert!(prev.settings.ask_before_trash);

    // 4. Files wait for an in-flight final save of a closed PDF before moving.
    let (_folder, path) = form_in_folder();
    let (mut d, pdf) = Driver::new().with_file(&path);
    let release = d.block_pdf_worker(pdf, LIMIT);
    d.edit(pdf, note("Keep this grade"));
    d.send(Message::WindowClosed(pdf));
    let (_dir, files) = recent_folder(&mut d.prev, &["a.pdf"]);
    let id = start_window(&mut d.prev);
    pick(&mut d.prev, id, &files[0], start::Pick::Toggle);
    d.send(Message::Key(id, key, mods));
    answer(&mut d.prev, true, false);
    assert!(files[0].exists() && d.prev.trash_batches.len() == 1);
    release();
    assert!(d.run_until(LIMIT, |d| d.prev.trash_batches.is_empty()));
    assert!(!files[0].exists());
    assert_eq!(notes_on_disk(&path), ["Keep this grade"]);
}

#[test]
fn open_pdf_and_markdown_save_before_moving_and_quit_finishes_confirmed_trash() {
    // 1. Open PDF with form edit saves and closes before moving to Trash.
    let (_dir, original) = form_in_folder();
    let path = original.with_file_name(format!("{}-form.pdf", marker()));
    std::fs::rename(&original, &path).unwrap();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Ada Lovelace"));
    let task = driver
        .prev
        .shortcut(driver.prev.doc(id), Action::MoveToTrash);
    driver.add(task);
    let (title, detail) = driver.prev.trash_asked.last().unwrap().clone();
    assert_eq!(title, format!("Move “{}” to the Trash?", name_of(&path)));
    assert!(detail.contains("Cove will save and close it first.") && path.exists());
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |d| !d.prev.trash_landed.is_empty());
    let landed = std::mem::take(&mut driver.prev.trash_landed);
    assert!(moved && driver.closed.contains(&id) && !path.exists());
    assert_eq!(field_on_disk(&landed[0], "name").value, "Ada Lovelace");

    // 2. Open PDF with immediate ⌘Q after confirming trash still saves and moves before exit.
    let (_dir, original) = form_in_folder();
    let path = original.with_file_name(format!("{}-quit.pdf", marker()));
    std::fs::rename(&original, &path).unwrap();
    let (mut driver, id) = Driver::new().with_file(&path);
    driver.edit(id, fill(&path, "Grace Hopper"));
    let task = driver
        .prev
        .shortcut(driver.prev.doc(id), Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    driver.quit_and_wait(id, LIMIT);
    let landed = std::mem::take(&mut driver.prev.trash_landed);
    assert!(!path.exists() && landed.len() == 1);
    assert_eq!(field_on_disk(&landed[0], "name").value, "Grace Hopper");

    // 3. Open Markdown with unsaved edit saves once and moves without a second question.
    use prev::markdown::Message as M;
    let dir = crate::app::test_folder();
    let path = std::fs::canonicalize(dir.path())
        .unwrap()
        .join(format!("{}-notes.md", marker()));
    std::fs::write(&path, "# Notes\n").unwrap();
    let mut driver = Driver::new();
    let (_, doc) = driver.open_markdown(&path, LIMIT);
    driver.send(Message::Markdown(doc, M::ToggleEdit));
    driver.send_markdown(
        doc,
        M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    );
    assert!(driver.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |d| !d.prev.trash_landed.is_empty());
    let landed = std::mem::take(&mut driver.prev.trash_landed);
    assert!(moved && driver.prev.trash_asked.len() == 1 && !path.exists());
    let text = std::fs::read_to_string(&landed[0]).unwrap();
    assert!(text.contains('!') && text.contains("# Notes"));

    // 4. Clean open Markdown replaced while warning is up stays untouched.
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let path = folder.join(format!("{}-open.md", marker()));
    std::fs::write(&path, "# Open\n").unwrap();
    let mut driver = Driver::new();
    let (_, doc) = driver.open_markdown(&path, LIMIT);
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    let other = folder.join("other");
    std::fs::write(&other, "# A new version from another app\n").unwrap();
    std::fs::rename(&other, &path).unwrap();
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    assert!(driver.run_until(LIMIT, |d| {
        d.prev.trash_batches.is_empty() && d.prev.tab_showing(&path).is_none()
    }));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# A new version from another app\n"
    );
    let (title, detail) = driver.prev.trash_notes.last().unwrap().clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Trash", name_of(&path))
    );
    assert!(detail.contains("Another app changed it"));
}

#[test]
fn cove_autosave_while_asking_still_moves_while_external_replacement_stays() {
    for replaced in [false, true] {
        let (_dir, original) = form_in_folder();
        let path = original.with_file_name(format!(
            "{}-{}.pdf",
            marker(),
            if replaced { "replaced" } else { "autosaved" }
        ));
        std::fs::rename(&original, &path).unwrap();
        let (mut driver, id) = Driver::new().with_file(&path);
        driver.edit(id, note("B+"));
        let doc = driver.prev.doc(id);
        assert_ne!(driver.prev.save_state(doc), SaveState::Saved);
        let task = driver.prev.shortcut(doc, Action::MoveToTrash);
        driver.add(task);
        let ticket = last_question(&driver.prev);
        assert!(driver.run_until_saved(LIMIT, |d| {
            notes_on_disk(&path) == ["B+"] && d.prev.save_state(doc) == SaveState::Saved
        }));
        if replaced {
            let other = path.with_file_name("other.pdf");
            std::fs::copy(&path, &other).unwrap();
            std::fs::rename(&other, &path).unwrap();
        }
        driver.send(Message::External(External::TrashAnswered(
            ticket, true, false,
        )));
        assert!(driver.run_until(LIMIT, |d| {
            d.prev.trash_batches.is_empty() && d.prev.tab_showing(&path).is_none()
        }));
        let landed = std::mem::take(&mut driver.prev.trash_landed);
        if replaced {
            assert!(path.exists());
            let (_, detail) = driver.prev.trash_notes.last().unwrap().clone();
            assert!(detail.contains("Another app changed it"));
        } else {
            assert!(!path.exists() && driver.prev.trash_notes.is_empty());
            assert_eq!(notes_on_disk(&landed[0]), ["B+"]);
        }
    }
}

#[test]
fn photo_trash_asks_first_blocks_unexported_markup_and_allows_blank_markup() {
    // 1. ⌘⌫ on a clean photo asks; Cancel keeps; Confirm moves to Trash.
    let (_dir, photo, original) = temp_photo("photo");
    let (mut driver, id) = Driver::new().with_file(&photo);
    let (key, mods) = cmd_backspace();
    driver.send(Message::Key(id, key.clone(), mods));
    assert!(driver.run_until(LIMIT, |d| !d.prev.trash_asked.is_empty()));
    assert!(photo.exists());
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, false, false,
    )));
    assert!(photo.exists());
    driver.send(Message::Key(id, key, mods));
    assert!(driver.run_until(LIMIT, |d| d.prev.trash_questions.len() == 1));
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    check_moved_photo(&mut driver, &photo, &original);

    // 2. Drawn unexported markup refuses both Menu Move to Trash and ⌘⌫ with a notice.
    for via_key in [false, true] {
        let (_dir, photo, _) = temp_photo(if via_key { "drawn-key" } else { "drawn-menu" });
        let (mut driver, id) = Driver::new().with_file(&photo);
        let doc = driver.prev.doc(id);
        driver.open_photo_markup(id, Some("Drawn"), LIMIT);
        driver.send_image(
            doc,
            image_window::Message::Markup(0, pdf_window::Message::Edit(EditMessage::Deselect)),
        );
        if via_key {
            let (key, mods) = cmd_backspace();
            driver.send(Message::Key(id, key, mods));
        } else {
            let task = driver.prev.shortcut(doc, Action::MoveToTrash);
            driver.add(task);
        }
        driver.run_for(Duration::from_millis(250));
        assert!(driver.prev.trash_asked.is_empty() && photo.exists());
        assert!(
            driver
                .prev
                .images_mut(doc)
                .unwrap()
                .notices()
                .iter()
                .any(|n| n.contains("markup"))
        );
    }

    // 3. In blank Markup only the explicit File menu can request a move.
    let (_dir, photo, original) = temp_photo("blankmarkup");
    let (mut driver, id) = Driver::new().with_file(&photo);
    let doc = driver.prev.doc(id);
    driver.open_photo_markup(id, None, LIMIT);
    let (key, mods) = cmd_backspace();
    driver.send(Message::Key(id, key, mods));
    driver.run_for(Duration::from_millis(100));
    assert!(driver.prev.trash_asked.is_empty() && photo.exists());
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    driver.run_for(Duration::from_millis(250));
    assert!(
        !driver
            .prev
            .images_mut(doc)
            .unwrap()
            .notices()
            .iter()
            .any(|n| n.contains("markup"))
    );
    assert!(driver.run_until(LIMIT, |d| !d.prev.trash_asked.is_empty()));
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    check_moved_photo(&mut driver, &photo, &original);
}

#[test]
fn the_warning_names_few_files() {
    let paths: Vec<PathBuf> = (1..=7)
        .map(|n| PathBuf::from(format!("/x/Essay {n}.pdf")))
        .collect();
    assert_eq!(
        warning(&paths[..1], false),
        (
            "Move “Essay 1.pdf” to the Trash?".into(),
            "You can put it back from the Trash in Finder.".into(),
        )
    );
    assert_eq!(
        warning(&paths[..3], true),
        (
            "Move 3 files to the Trash?".into(),
            "Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\n\nCove will save and close any open files first. \
             You can put them back from the Trash in Finder."
                .into(),
        )
    );
    assert_eq!(
        warning(&paths[..1], true).1,
        "Cove will save and close it first. You can put it back from the Trash in Finder."
    );
    let (title, detail) = warning(&paths, false);
    assert_eq!(title, "Move 7 files to the Trash?");
    assert!(detail.starts_with("Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\nEssay 4.pdf\nand 3 more\n"));
    assert!(!detail.contains("Essay 5.pdf"));
}

#[test]
fn a_photo_replaced_by_another_app_is_never_trashed_and_one_cove_saved_still_is() {
    use prev::image::window::Message as I;
    for replaced in [true, false] {
        let (_dir, path) = crate::app::save_tests::png_in_folder(30, 20);
        let (mut d, id) = Driver::new().with_file(&path);
        let doc = d.prev.doc(id);
        let before = std::fs::read(&path).unwrap();
        d.send_image(doc, I::Edit(prev::image::window::Edit::RotateRight));
        assert!(d.run_until(LIMIT, |d| {
            d.prev.save_state(doc) == SaveState::Saved && std::fs::read(&path).unwrap() != before
        }));
        if replaced {
            let other = path.with_file_name("replacement");
            std::fs::write(&other, b"Replacement").unwrap();
            std::fs::rename(other, &path).unwrap();
        }
        let (key, mods) = cmd_backspace();
        d.send(Message::Key(id, key, mods));
        if replaced {
            assert!(d.run_until(LIMIT, |d| !d.prev.trash_notes.is_empty()));
            assert!(d.prev.trash_asked.is_empty());
            assert!(d.prev.trash_notes[0].1.contains("Another app changed it"));
            assert_eq!(d.prev.tab_showing(&path), Some(doc));
            assert_eq!(std::fs::read(&path).unwrap(), b"Replacement");
        } else {
            assert!(d.run_until(LIMIT, |d| !d.prev.trash_asked.is_empty()));
            assert!(d.prev.trash_notes.is_empty());
            answer(&mut d.prev, false, false);
        }
    }
}

/// The watch leaves a replacement it could not open alone; the Trash still has
/// to know that this is not the file shown.
#[test]
fn a_pdf_replaced_by_a_damaged_one_is_not_watched_for_again_and_never_trashed() {
    use prev_store::atomic::FileIdentity;
    let (_dir, path) = form_in_folder();
    let (mut d, id) = Driver::new().with_file(&path);
    let doc = d.prev.doc(id);
    std::fs::write(&path, b"%PDF-1.7 half a file").unwrap();
    let there = FileIdentity::of_path(&path).ok();
    d.send(Message::PdfWatchTick);
    assert!(d.run_until(LIMIT, |d| {
        let watched = d.pdf(id).and_then(|pdf| pdf.watched_stamp());
        watched.map(pdf_file_identity) == there
    }));
    let shown = d.pdf(id).unwrap().file_stamp();
    assert_ne!(shown.map(pdf_file_identity), there);
    let task = d.prev.shortcut(doc, Action::MoveToTrash);
    d.add(task);
    assert!(d.run_until(LIMIT, |d| !d.prev.trash_notes.is_empty()));
    assert!(d.prev.trash_asked.is_empty() && path.exists());
    assert!(d.prev.trash_notes[0].1.contains("Another app changed it"));
}

#[test]
fn a_replaced_file_does_not_hide_its_sibling_from_confirmation() {
    let dir = crate::app::test_folder();
    let old = dir.path().join("old.md");
    let sibling = dir.path().join("sibling.md");
    let replacement = dir.path().join("replacement");
    for path in [&old, &sibling, &replacement] {
        std::fs::write(path, "Notes").unwrap();
    }
    let mut d = Driver::new();
    let (id, _) = d.open_markdown(&old, LIMIT);
    std::fs::rename(replacement, &old).unwrap();
    let _ = d
        .prev
        .ask_to_trash(id, vec![old.clone(), sibling.clone()], None);
    let (title, detail) = d.prev.trash_asked.last().expect("ask about sibling");
    assert!(format!("{title} {detail}").contains("sibling.md"));
    answer(&mut d.prev, false, false);
    assert!(old.exists() && sibling.exists());
}
