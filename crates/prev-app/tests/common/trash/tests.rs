//! Move to Recycle Bin from Cove, through the real app, headless.
//! Every test cleans up the temporary files it moved to the Recycle Bin on drop.

use super::*;
use crate::app::save_tests::{Driver, field_on_disk, fill, form_in_folder, note, notes_on_disk};
use keyboard::key::Named;
use prev::pdf::viewer::editing::EditMessage;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(30);

const BACK: [&str; 2] = [
    "You can restore it from the Recycle Bin.",
    "You can restore them from the Recycle Bin.",
];

struct Landed(Vec<PathBuf>);

impl Drop for Landed {
    fn drop(&mut self) {
        for path in self.0.iter().filter(|path| in_bin(path)) {
            let _ = std::fs::remove_file(path);
            // And the note beside it of where the file was.
            let name = path.file_name().unwrap().to_string_lossy();
            if let Some(rest) = name.strip_prefix("$R") {
                let _ = std::fs::remove_file(path.with_file_name(format!("$I{rest}")));
            }
        }
    }
}

fn in_bin(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
}

fn marker() -> String {
    format!("cove-trash-test-{}", std::process::id())
}

fn check_moved_photo(driver: &mut Driver, photo: &Path, original: &[u8]) {
    assert!(driver.run_until(LIMIT, |_| !photo.exists()));
    let path = prev_test_kit::recycled(photo).expect("test photo in the Recycle Bin");
    assert_eq!(std::fs::read(&path).unwrap(), original);
    drop(Landed(vec![path]));
}

fn recent_folder(prev: &mut Prev, names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
    let dir = crate::app::test_folder();
    let folder = prev_test_kit::real_path(dir.path());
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

fn ctrl_backspace() -> (Key, Modifiers) {
    (Key::Named(Named::Backspace), Modifiers::CTRL)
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
    Prev::with_settings(Settings::default(), None, None)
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
    let photo = prev_test_kit::real_path(dir.path()).join(format!("{}-{name}.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let original = std::fs::read(&photo).unwrap();
    (dir, photo, original)
}

#[test]
fn picking_several_files_moves_exactly_those_and_cancel_or_empty_moves_nothing() {
    // 1. Toggle 2 of 4 -> confirm moves only those 2, keeps others, and it can be put back.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png", "c.md", "d.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[2], start::Pick::Toggle);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    assert_eq!(picked(&prev, id), [files[0].clone(), files[2].clone()]);
    let (key, mods) = ctrl_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    let (title, detail) = prev.trash_asked.last().unwrap().clone();
    assert_eq!(title, "Move 2 files to the Recycle Bin?");
    assert!(detail.contains(&name_of(&files[0])) && detail.contains(&name_of(&files[2])));
    assert!(!detail.contains(&name_of(&files[1])));
    assert!(files.iter().all(|f| f.exists()));
    answer(&mut prev, true, false);
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(!files[0].exists() && !files[2].exists() && files[1].exists() && files[3].exists());
    assert_eq!(landed.0.len(), 2);
    for (moved, name) in landed.0.iter().zip(["a.pdf", "c.md"]) {
        assert!(in_bin(moved), "{}", moved.display());
        assert_eq!(std::fs::read_to_string(moved).unwrap(), name);
    }
    let recent: Vec<_> = prev.recent_files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(recent, [files[1].clone(), files[3].clone()]);
    assert!(picked(&prev, id).is_empty() && prev.trash_notes.is_empty());
    std::fs::rename(&landed.0[0], &files[0]).unwrap();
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
    let (key, mods) = ctrl_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    answer(&mut prev, false, true);
    assert!(files.iter().all(|f| f.exists()));
    assert!(prev.trash_landed.is_empty() && prev.trash_batches.is_empty());
    assert!(prev.settings.ask_before_trash && prev.recent_files.len() == 2);

    // 3. Nothing picked -> Ctrl+Backspace does nothing.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    let (key, mods) = ctrl_backspace();
    let _ = prev.update(Message::Key(id, key, mods));
    assert!(prev.trash_asked.is_empty() && prev.trash_questions.is_empty() && files[0].exists());
    assert!(!prev.can_trash_front(&prev.windows[&id]));
}

#[test]
fn start_filter_shift_click_ctrl_a_and_right_click_targeting() {
    // 1. Ctrl+Backspace inside non-empty filter edits filter and moves nothing; empty filter asks.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let (key, mods) = ctrl_backspace();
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
        Some(format!("Move “{}” to the Recycle Bin?", name_of(&files[1])))
    );
    assert!(files.iter().all(|f| f.exists()));

    // 2. Shift-click extends from anchor; Ctrl+A respects active kind filter.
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
        Modifiers::CTRL,
    ));
    assert_eq!(picked(&prev, id), files);
    let _ = prev.update(Message::StartKind(id, start::Kind::Pdf));
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::CTRL,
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
        format!("Move “{}” to the Recycle Bin?", name_of(&files[2]))
    );
    assert_eq!(picked(&prev, id), [files[2].clone()]);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    let _ = prev.trash_from_start(id, Some(files[0].clone()));
    assert_eq!(
        prev.trash_asked.last().unwrap().0,
        "Move 2 files to the Recycle Bin?"
    );
}

#[test]
fn start_trash_handles_replaced_missing_pending_save_and_dont_ask_again() {
    let (key, mods) = ctrl_backspace();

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
    let _landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert_eq!(
        std::fs::read_to_string(&files[0]).unwrap(),
        "a new version, longer"
    );
    let (title, detail) = prev.trash_notes.last().unwrap().clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Recycle Bin", name_of(&files[0]))
    );
    assert!(detail.contains("Another app changed it") && prev.recent_files.len() == 1);

    // 2. Missing file is reported while remaining picked files still move.
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::CTRL,
    ));
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    std::fs::remove_file(&files[0]).unwrap();
    answer(&mut prev, true, false);
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert_eq!(landed.0.len(), 1);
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
    let mut landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(!prev.settings.ask_before_trash && !files[0].exists());
    let asked = prev.trash_asked.len();
    pick(&mut prev, id, &files[1], start::Pick::Toggle);
    let _ = prev.update(Message::Key(id, key.clone(), mods));
    landed.0.append(&mut prev.trash_landed);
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
    let _landed = Landed(std::mem::take(&mut d.prev.trash_landed));
    assert!(!files[0].exists());
    assert_eq!(notes_on_disk(&path), ["Keep this grade"]);
}

#[test]
fn open_pdf_and_markdown_save_before_moving_and_quit_finishes_confirmed_trash() {
    // 1. Open PDF with form edit saves and closes before moving.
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
    assert_eq!(
        title,
        format!("Move “{}” to the Recycle Bin?", name_of(&path))
    );
    assert!(detail.contains("Cove will save and close it first.") && path.exists());
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |d| !d.prev.trash_landed.is_empty());
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(moved && driver.closed.contains(&id) && !path.exists());
    assert_eq!(field_on_disk(&landed.0[0], "name").value, "Ada Lovelace");

    // 2. Open PDF with immediate Ctrl+Q after confirming trash still saves and moves before exit.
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
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(!path.exists() && landed.0.len() == 1);
    assert_eq!(field_on_disk(&landed.0[0], "name").value, "Grace Hopper");

    // 3. Open Markdown with unsaved edit saves once and moves without a second question.
    use prev::markdown::Message as M;
    let dir = crate::app::test_folder();
    let path = prev_test_kit::real_path(dir.path()).join(format!("{}-notes.md", marker()));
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
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(moved && driver.prev.trash_asked.len() == 1 && !path.exists());
    let text = std::fs::read_to_string(&landed.0[0]).unwrap();
    assert!(text.contains('!') && text.contains("# Notes"));

    // 4. Clean open Markdown replaced while warning is up stays untouched.
    let dir = crate::app::test_folder();
    let folder = prev_test_kit::real_path(dir.path());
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
    let _landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# A new version from another app\n"
    );
    let (title, detail) = driver.prev.trash_notes.last().unwrap().clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Recycle Bin", name_of(&path))
    );
    assert!(detail.contains("Another app changed it"));
}

/// Another program puts a file in place of the open one, and Move to Recycle Bin
/// comes before Cove has noticed: what is shown is not what would go.
#[test]
fn a_file_put_in_place_of_the_open_one_is_not_asked_about() {
    for kind in ["pdf", "md", "svg"] {
        let (_dir, original) = form_in_folder();
        let path = original.with_file_name(format!("{}-open.{kind}", marker()));
        let mut driver = Driver::new();
        let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'/>";
        match kind {
            "pdf" => drop(std::fs::rename(&original, &path)),
            "md" => std::fs::write(&path, "# Grades\n").unwrap(),
            _ => std::fs::write(&path, svg).unwrap(),
        }
        let doc = if kind == "md" {
            driver.open_markdown(&path, LIMIT).1
        } else {
            let id = driver.open(&path);
            driver.prev.doc(id)
        };
        let other = path.with_file_name("other");
        std::fs::write(&other, "Another student's work").unwrap();
        std::fs::rename(&other, &path).unwrap();
        for ask in [true, false] {
            driver.prev.settings.ask_before_trash = ask;
            let task = driver.prev.shortcut(doc, Action::MoveToTrash);
            driver.add(task);
            assert!(driver.prev.trash_questions.is_empty(), "{kind}");
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "Another student's work"
            );
        }
    }
}

/// The same for a photo looked at earlier in a window that shows another now,
/// when Start is asked to move it.
#[test]
fn a_file_put_in_place_of_a_photo_seen_earlier_is_not_asked_about() {
    let (_dir, first, _) = temp_photo("first");
    let second = first.with_file_name(format!("{}-second.png", marker()));
    std::fs::copy(&first, &second).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&first);
    let doc = driver.prev.doc(id);
    let look = image_window::ImageWindow::discover_folder;
    let task = driver.prev.with_images(doc, look);
    driver.add(task);
    assert!(driver.run_until(LIMIT, |d| {
        let Content::Document(shown) = &d.prev.tab(doc).unwrap().content else {
            return false;
        };
        shown.images.as_ref().unwrap().paths().count() == 2
    }));
    driver.send_image(doc, image_window::Message::Select(1));
    let images = driver.prev.images_mut(doc).unwrap();
    assert_eq!(images.current_path(), second);
    let other = first.with_file_name("other");
    std::fs::write(&other, "Another student's work").unwrap();
    std::fs::rename(&other, &first).unwrap();
    let task = driver.prev.ask_to_trash(id, vec![first.clone()], None);
    driver.add(task);
    assert!(driver.prev.trash_questions.is_empty());
    assert!(first.exists());
}

/// A folder has since taken the name of a file listed on Start.
#[test]
fn a_folder_never_goes_in_place_of_a_file() {
    let (key, mods) = ctrl_backspace();
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    pick(&mut prev, id, &files[0], start::Pick::Toggle);
    std::fs::remove_file(&files[0]).unwrap();
    std::fs::create_dir(&files[0]).unwrap();
    std::fs::write(files[0].join("Grades.pdf"), "all of them").unwrap();
    let _ = prev.update(Message::Key(id, key, mods));
    answer(&mut prev, true, false);
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(landed.0.is_empty() && files[0].join("Grades.pdf").exists());
}

/// The move can wait on another document's slow save. What comes to the
/// file's name in that time was never asked about.
#[test]
fn a_file_put_in_place_after_coves_last_save_stays_where_it_is() {
    use prev::markdown::Message as M;
    for kind in ["pdf", "md"] {
        let (_dir, original) = form_in_folder();
        let path = original.with_file_name(format!("{}-late.{kind}", marker()));
        let mut driver = if kind == "pdf" {
            std::fs::rename(&original, &path).unwrap();
            let (mut driver, id) = Driver::new().with_file(&path);
            driver.edit(id, fill(&path, "Ada Lovelace"));
            driver
        } else {
            std::fs::write(&path, "# Grades\n").unwrap();
            let mut driver = Driver::new();
            let (_, doc) = driver.open_markdown(&path, LIMIT);
            driver.send(Message::Markdown(doc, M::ToggleEdit));
            let typed = iced::widget::text_editor::Edit::Insert('!');
            let typed = iced::widget::text_editor::Action::Edit(typed);
            driver.send_markdown(doc, M::EditAction(typed));
            driver
        };
        let before = std::fs::read(&path).unwrap();
        let doc = driver.prev.tab_showing(&path).unwrap();
        assert_ne!(driver.prev.save_state(doc), SaveState::Saved);
        let task = driver.prev.shortcut(doc, Action::MoveToTrash);
        driver.add(task);
        let other_window = driver.prev.new_tab(Content::Start(Default::default()));
        let writing = other_window.id;
        driver.prev.pending_saves.insert(writing, other_window);
        let ticket = last_question(&driver.prev);
        driver.send(Message::External(External::TrashAnswered(
            ticket, true, false,
        )));
        assert!(driver.run_until(LIMIT, |d| d.prev.tab_showing(&path).is_none()));
        assert_ne!(std::fs::read(&path).unwrap(), before, "saved first");
        assert_eq!(driver.prev.trash_batches.len(), 1);
        let other = path.with_file_name("other");
        std::fs::write(&other, "Another student's work").unwrap();
        std::fs::rename(&other, &path).unwrap();
        driver.send(Message::FinalSaveDone(
            writing,
            pdf_window::Message::SavedNothing(0, 0),
        ));
        let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
        assert!(landed.0.is_empty() && driver.prev.trash_batches.is_empty());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "Another student's work"
        );
        let (_, detail) = driver.prev.trash_notes.last().unwrap().clone();
        assert!(detail.contains("Another app changed it"), "{detail}");
    }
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
        assert!(driver.run_until(LIMIT, |d| {
            notes_on_disk(&path) == ["B+"] && d.prev.save_state(doc) == SaveState::Saved
        }));
        if replaced {
            let other = path.with_file_name("other.pdf");
            let theirs = [std::fs::read(&path).unwrap(), b"\n% theirs".to_vec()].concat();
            std::fs::write(&other, theirs).unwrap();
            std::fs::rename(&other, &path).unwrap();
        }
        driver.send(Message::External(External::TrashAnswered(
            ticket, true, false,
        )));
        assert!(driver.run_until(LIMIT, |d| {
            d.prev.trash_batches.is_empty() && d.prev.tab_showing(&path).is_none()
        }));
        let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
        if replaced {
            assert!(path.exists());
            let (_, detail) = driver.prev.trash_notes.last().unwrap().clone();
            assert!(detail.contains("Another app changed it"));
        } else {
            assert!(!path.exists() && driver.prev.trash_notes.is_empty());
            assert_eq!(notes_on_disk(&landed.0[0]), ["B+"]);
        }
    }
}

#[test]
fn photo_trash_asks_first_blocks_unexported_markup_and_allows_blank_markup() {
    // 1. Ctrl+Backspace on a clean photo asks; Cancel keeps; Confirm moves to the Recycle Bin.
    let (_dir, photo, original) = temp_photo("photo");
    let (mut driver, id) = Driver::new().with_file(&photo);
    let (key, mods) = ctrl_backspace();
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

    // 2. Drawn unexported markup refuses both Menu Move to Recycle Bin and Ctrl+Backspace with a notice.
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
            let (key, mods) = ctrl_backspace();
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
    let (key, mods) = ctrl_backspace();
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
fn the_warning_names_few_files_and_apply_redactions_closes_more_menu() {
    let paths: Vec<PathBuf> = (1..=7)
        .map(|n| PathBuf::from(format!("Essay {n}.pdf")))
        .collect();
    assert_eq!(
        warning(&paths[..1], false),
        (
            "Move “Essay 1.pdf” to the Recycle Bin?".into(),
            BACK[0].into(),
        )
    );
    assert_eq!(
        warning(&paths[..3], true),
        (
            "Move 3 files to the Recycle Bin?".into(),
            format!(
                "Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\n\n\
                 Cove will save and close any open files first. {}",
                BACK[1]
            ),
        )
    );
    assert_eq!(
        warning(&paths[..1], true).1,
        format!("Cove will save and close it first. {}", BACK[0])
    );
    let (title, detail) = warning(&paths, false);
    assert_eq!(title, "Move 7 files to the Recycle Bin?");
    assert!(detail.starts_with("Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\nEssay 4.pdf\nand 3 more\n"));
    assert!(!detail.contains("Essay 5.pdf"));

    // Apply Redactions closes the markup ⋯ overflow menu.
    let (_dir, path) = form_in_folder();
    let (mut driver, id) = Driver::new().with_file(&path);
    let doc = driver.prev.doc(id);
    driver.send_pdf(
        doc,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Markup)),
    );
    assert!(driver.pdf(id).unwrap().overflow_shown());
    driver.send_pdf(doc, pdf_window::Message::ConfirmRedactions(true));
    assert!(!driver.pdf(id).unwrap().overflow_shown());
}
