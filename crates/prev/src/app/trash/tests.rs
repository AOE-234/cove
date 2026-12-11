//! Move to Trash from Cove, through the real app, headless.
//!
//! The sheet cannot show in a test: the app records the words it would
//! ask with, and the test answers as the person would. Files moved are
//! copies the test made in a temporary folder; each test takes what it
//! put in the Trash out again, so the person's Trash is left as it was.

use super::*;
use crate::app::save_tests::{Driver, field_on_disk, fill, form_in_folder};
use keyboard::key::Named;
use prev::pdf::viewer::editing::EditMessage;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(30);

/// The files a test put in the Trash, removed at the end even when the
/// test fails.
struct Landed(Vec<PathBuf>);

impl Drop for Landed {
    fn drop(&mut self) {
        for path in self.0.drain(..) {
            // Only the test's own copies, which carry this process's number.
            if path.to_string_lossy().contains(&marker()) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

/// This test process's files in the Trash, found by name.
fn own_in_trash() -> Vec<PathBuf> {
    let trash = PathBuf::from(std::env::var_os("HOME").expect("a home folder")).join(".Trash");
    std::fs::read_dir(trash)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.to_string_lossy().contains(&marker()))
                .collect()
        })
        .unwrap_or_default()
}

/// Part of every file name a test makes, to know its own files in the
/// Trash.
fn marker() -> String {
    format!("cove-trash-test-{}", std::process::id())
}

/// A folder with files named `names`, each holding its own name, listed
/// as recent files of `prev`, newest first.
fn recent_folder(prev: &mut Prev, names: &[&str]) -> (tempfile::TempDir, Vec<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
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
        .map(|path| start::RecentFile {
            path: path.clone(),
            preview: None,
            modified: None,
        })
        .collect();
    (dir, paths)
}

/// A Start window in `prev`.
fn start_window(prev: &mut Prev) -> window::Id {
    let id = window::Id::unique();
    let start = start::Start {
        viewport: 704.0,
        ..Default::default()
    };
    let tab = prev.new_tab(Content::Start(start));
    prev.windows
        .insert(id, Window::new(tab, Size::new(1100.0, 760.0)));
    id
}

fn command_backspace() -> (Key, Modifiers) {
    (Key::Named(Named::Backspace), Modifiers::COMMAND)
}

fn picked(prev: &Prev, id: window::Id) -> Vec<PathBuf> {
    match &prev.windows[&id].active_tab().content {
        Content::Start(start) => start.picked.clone(),
        Content::Document(_) => panic!("not a Start window"),
    }
}

/// The number of the warning shown last.
fn last_question(prev: &Prev) -> u64 {
    *prev
        .trash_questions
        .keys()
        .last()
        .expect("a warning was shown")
}

fn bare() -> Prev {
    crate::app::save_tests::isolate_stores();
    Prev::with_settings(Settings::default(), None, None, None)
}

/// ⌘-click two of four files, ⌘⌫, Move to Trash: exactly those two go to
/// the Trash, whole, and can be put back; the others stay; the two leave
/// the recent files.
#[test]
fn picking_several_files_moves_exactly_those_to_the_trash() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png", "c.md", "d.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[2].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    assert_eq!(picked(&prev, id), [files[0].clone(), files[2].clone()]);
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    let (title, detail) = prev.trash_asked.last().expect("Cove asked first").clone();
    assert_eq!(title, "Move 2 files to the Trash?");
    assert!(detail.contains(&name_of(&files[0])) && detail.contains(&name_of(&files[2])));
    assert!(!detail.contains(&name_of(&files[1])), "{detail}");
    // Asking moved nothing yet.
    assert!(files.iter().all(|file| file.exists()));
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(
        !files[0].exists() && !files[2].exists(),
        "the two picked moved"
    );
    assert!(files[1].exists() && files[3].exists(), "the others stayed");
    assert_eq!(landed.0.len(), 2);
    for (moved, name) in landed.0.iter().zip(["a.pdf", "c.md"]) {
        assert!(
            moved.components().any(|part| part.as_os_str() == ".Trash"),
            "{} is in the Trash",
            moved.display()
        );
        assert_eq!(std::fs::read_to_string(moved).unwrap(), name);
    }
    let recent: Vec<_> = prev
        .recent_files
        .iter()
        .map(|file| file.path.clone())
        .collect();
    assert_eq!(recent, [files[1].clone(), files[3].clone()]);
    assert!(picked(&prev, id).is_empty());
    assert!(prev.trash_notes.is_empty(), "{:?}", prev.trash_notes);
    // Put Back is a move from the Trash to where it was: each comes back
    // whole.
    std::fs::rename(&landed.0[0], &files[0]).unwrap();
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), "a.pdf");
}

/// Cancel moves nothing and changes nothing, even with "Don't ask again"
/// ticked.
#[test]
fn cancel_moves_nothing() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::StartContext(
        id,
        start::Target {
            path: files[0].clone(),
            picture: None,
        },
    ));
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, false, true,
    )));
    assert!(files.iter().all(|file| file.exists()));
    assert!(prev.trash_landed.is_empty());
    assert!(prev.trash_batches.is_empty());
    assert!(
        prev.settings.ask_before_trash,
        "Cancel left the setting alone"
    );
    assert_eq!(prev.recent_files.len(), 2);
}

/// With nothing picked, ⌘⌫ does nothing: the file Start selects by itself
/// is never at risk.
#[test]
fn nothing_picked_means_nothing_to_move() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    assert!(prev.trash_asked.is_empty());
    assert!(prev.trash_questions.is_empty());
    assert!(files[0].exists());
    assert!(!prev.can_trash_front(&prev.windows[&id]));
}

/// ⌘⌫ typed while the filter field holds text edits the text: it never
/// moves files too. With the field empty, it moves the files picked.
#[test]
fn command_backspace_in_the_filter_edits_it_and_moves_nothing() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartQuery(id, "pdf".into()));
    let _ = prev.update(Message::StartPick(
        id,
        files[1].clone(),
        start::Pick::Toggle,
    ));
    let (key, modifiers) = command_backspace();
    // The field took the key, as it does while it has the focus.
    let _ = prev.update(Message::StartArrowCaptured(id, key.clone(), modifiers));
    assert!(prev.trash_asked.is_empty(), "a typed filter keeps ⌘⌫");
    // The field's edit comes too, and drops the picks with the filter.
    let _ = prev.update(Message::StartQuery(id, String::new()));
    let _ = prev.update(Message::StartArrowCaptured(id, key.clone(), modifiers));
    assert!(
        prev.trash_asked.is_empty(),
        "the filter's edit unpicked the files"
    );
    // An empty field: ⌘⌫ there sends an unchanged, empty filter, which
    // keeps the picks, and moves them after asking.
    let _ = prev.update(Message::StartPick(
        id,
        files[1].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::StartQuery(id, String::new()));
    let _ = prev.update(Message::StartArrowCaptured(id, key, modifiers));
    assert_eq!(
        prev.trash_asked.last().map(|(title, _)| title.clone()),
        Some(format!("Move “{}” to the Trash?", name_of(&files[1])))
    );
    assert!(files.iter().all(|file| file.exists()));
}

/// ⇧-click picks the run of files from the one selected; ⌘A picks every
/// file shown, and only those the filter shows.
#[test]
fn shift_click_and_command_a_pick_runs_of_files() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.png", "c.pdf", "d.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[1].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::StartPick(
        id,
        files[3].clone(),
        start::Pick::Extend,
    ));
    assert_eq!(picked(&prev, id), files[1..].to_vec());
    // ⇧-click back above the first: from the same anchor.
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Extend,
    ));
    assert_eq!(picked(&prev, id), files[..2].to_vec());
    // ⌘-click takes one out again.
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    assert_eq!(picked(&prev, id), [files[1].clone()]);
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    assert_eq!(picked(&prev, id), files);
    // A filter hides some: Move to Trash takes only those in view.
    let _ = prev.update(Message::StartKind(id, start::Kind::Pdf));
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    let start = match &prev.windows[&id].active_tab().content {
        Content::Start(start) => start,
        Content::Document(_) => unreachable!(),
    };
    assert_eq!(
        start.picked_shown(&prev.recent_files),
        [files[0].clone(), files[2].clone(), files[3].clone()]
    );
    assert!(prev.can_trash_front(&prev.windows[&id]));
}

/// A right-click on a file that is not picked acts on that file alone.
#[test]
fn right_click_on_an_unpicked_file_moves_only_that_file() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf", "c.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::StartPick(
        id,
        files[1].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.trash_from_start(id, Some(files[2].clone()));
    assert_eq!(
        prev.trash_asked.last().unwrap().0,
        format!("Move “{}” to the Trash?", name_of(&files[2]))
    );
    assert_eq!(picked(&prev, id), [files[2].clone()]);
    // On a picked file: all the files picked.
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.trash_from_start(id, Some(files[0].clone()));
    assert_eq!(
        prev.trash_asked.last().unwrap().0,
        "Move 2 files to the Trash?"
    );
}

/// A file another program replaced after Cove asked stays where it is,
/// and the note says why.
#[test]
fn a_file_replaced_after_asking_stays_where_it_is() {
    let mut prev = bare();
    let (dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    // Another program writes a new file in its place.
    let other = dir.path().join("other");
    std::fs::write(&other, "a new version, longer").unwrap();
    std::fs::rename(&other, &files[0]).unwrap();
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let _landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert_eq!(
        std::fs::read_to_string(&files[0]).unwrap(),
        "a new version, longer"
    );
    let (title, detail) = prev.trash_notes.last().expect("a note").clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Trash", name_of(&files[0]))
    );
    assert!(detail.contains("Another app changed it"), "{detail}");
    // It stays a recent file.
    assert_eq!(prev.recent_files.len(), 1);
}

/// A file already gone is named in the note; the others still move.
#[test]
fn a_missing_file_is_named_and_the_rest_still_move() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::Key(
        id,
        Key::Character("a".into()),
        Modifiers::COMMAND,
    ));
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    std::fs::remove_file(&files[0]).unwrap();
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert_eq!(landed.0.len(), 1);
    assert!(!files[1].exists());
    let (_, detail) = prev.trash_notes.last().expect("a note").clone();
    assert!(detail.contains(&name_of(&files[0])) && detail.contains("no longer there"));
}

/// "Don't ask again" turns the warning off; the next Move to Trash moves
/// at once; the setting turns it back on.
#[test]
fn dont_ask_again_turns_the_warning_off_and_the_setting_turns_it_on() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf", "b.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key.clone(), modifiers));
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, true, true,
    )));
    let mut landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(!prev.settings.ask_before_trash);
    assert!(!files[0].exists());
    let asked = prev.trash_asked.len();
    let _ = prev.update(Message::StartPick(
        id,
        files[1].clone(),
        start::Pick::Toggle,
    ));
    let _ = prev.update(Message::Key(id, key.clone(), modifiers));
    landed.0.append(&mut prev.trash_landed);
    assert_eq!(prev.trash_asked.len(), asked, "no warning while it is off");
    assert!(!files[1].exists());
    let _ = prev.update(Message::AskBeforeTrashToggled(true));
    assert!(prev.settings.ask_before_trash);
}

/// File > Move to Trash on an open PDF with a form field just filled in:
/// the tab writes the field, closes, and only then does the file go to
/// the Trash, with the field in it.
#[test]
fn an_open_pdf_is_saved_and_closed_before_it_moves() {
    let (_dir, original) = form_in_folder();
    let path = original.with_file_name(format!("{}-form.pdf", marker()));
    std::fs::rename(&original, &path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Ada Lovelace"));
    let doc = driver.prev.doc(id);
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let (title, detail) = driver.prev.trash_asked.last().expect("asked").clone();
    assert_eq!(title, format!("Move “{}” to the Trash?", name_of(&path)));
    assert!(
        detail.contains("Cove will save and close it first."),
        "{detail}"
    );
    assert!(path.exists(), "asking moved nothing");
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |driver| !driver.prev.trash_landed.is_empty());
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(moved, "the file never moved");
    assert!(driver.closed.contains(&id), "its window closed first");
    assert!(!path.exists());
    assert_eq!(field_on_disk(&landed.0[0], "name").value, "Ada Lovelace");
}

/// File > Move to Trash on a Markdown file with typing not yet saved:
/// the typing is saved into the file, with no second question, and then
/// the file moves.
#[test]
fn typing_in_an_open_markdown_file_is_saved_before_it_moves() {
    use prev::markdown::Message as M;
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let path = folder.join(format!("{}-notes.md", marker()));
    std::fs::write(&path, "# Notes\n").unwrap();
    let mut driver = Driver::new();
    let task = driver.prev.open_document(path.clone());
    driver.add(task);
    let loaded = driver.run_until(LIMIT, |driver| {
        driver
            .prev
            .tab_showing(&path)
            .and_then(|doc| match &driver.prev.tab(doc)?.content {
                Content::Document(document) => document.markdown.as_deref(),
                Content::Start(_) => None,
            })
            .is_some_and(|markdown| markdown.has_content())
    });
    assert!(loaded, "the Markdown file opened");
    let doc = driver.prev.tab_showing(&path).unwrap();
    driver.send(Message::Markdown(doc, M::ToggleEdit));
    driver.send(Message::Markdown(
        doc,
        M::EditAction(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('!'),
        )),
    ));
    assert!(driver.prev.markdown_mut(doc).unwrap().has_unsaved_edits());
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |driver| !driver.prev.trash_landed.is_empty());
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(moved, "the file never moved");
    assert_eq!(
        driver.prev.trash_asked.len(),
        1,
        "asked once, by the warning"
    );
    assert!(!path.exists());
    let text = std::fs::read_to_string(&landed.0[0]).unwrap();
    assert!(text.contains('!') && text.contains("# Notes"), "{text:?}");
}

/// ⌘⌫ on a photo asks first now; Move to Trash then moves it, and Cancel
/// leaves it.
#[test]
fn command_backspace_on_a_photo_asks_first() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let photo = folder.join(format!("{}-photo.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&photo);
    let (key, modifiers) = command_backspace();
    driver.send(Message::Key(id, key.clone(), modifiers));
    let asked = driver.run_until(LIMIT, |driver| !driver.prev.trash_asked.is_empty());
    assert!(asked, "Cove asked before moving the photo");
    assert!(photo.exists());
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, false, false,
    )));
    assert!(photo.exists(), "Cancel left it");
    driver.send(Message::Key(id, key, modifiers));
    assert!(driver.run_until(LIMIT, |driver| driver.prev.trash_questions.len() == 1));
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    // Only this test's photo: other tests running at the same time keep
    // their own files in the Trash until they have read them.
    let _landed = Landed(
        own_in_trash()
            .into_iter()
            .filter(|path| path.to_string_lossy().contains("-photo"))
            .collect(),
    );
    assert!(!photo.exists(), "moved after the answer");
    assert!(!_landed.0.is_empty(), "it is in the Trash");
}

#[test]
fn the_warning_names_few_files_and_counts_the_rest() {
    let paths: Vec<PathBuf> = (1..=7)
        .map(|n| PathBuf::from(format!("/x/Essay {n}.pdf")))
        .collect();
    let (title, detail) = warning(&paths[..1], false);
    assert_eq!(title, "Move “Essay 1.pdf” to the Trash?");
    assert_eq!(detail, "You can put it back from the Trash in Finder.");
    let (title, detail) = warning(&paths[..3], true);
    assert_eq!(title, "Move 3 files to the Trash?");
    assert_eq!(
        detail,
        "Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\n\nCove will save and close any open files first. \
         You can put them back from the Trash in Finder."
    );
    let (_, detail) = warning(&paths[..1], true);
    assert_eq!(
        detail,
        "Cove will save and close it first. You can put it back from the Trash in Finder."
    );
    let (title, detail) = warning(&paths, false);
    assert_eq!(title, "Move 7 files to the Trash?");
    assert!(detail.starts_with("Essay 1.pdf\nEssay 2.pdf\nEssay 3.pdf\nEssay 4.pdf\nand 3 more\n"));
    assert!(!detail.contains("Essay 5.pdf"));
}

/// A photo with markup that isn't exported can't go to the Trash
/// as it is: File > Move to Trash says why, before asking, instead of
/// asking and then doing nothing (⌘⌫: the next test).
#[test]
fn a_photo_with_markup_says_why_it_stays() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let photo = folder.join(format!("{}-marked.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&photo);
    let doc = driver.prev.active(id).expect("the photo's tab");
    open_markup(&mut driver, id, doc, true);
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let _ = driver.run_until(Duration::from_millis(300), |_| false);
    assert!(
        driver.prev.trash_asked.is_empty(),
        "asked about a move that can't happen"
    );
    assert!(photo.exists());
    let notices: Vec<String> = driver
        .prev
        .images_mut(doc)
        .unwrap()
        .notices()
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert!(
        notices.iter().any(|notice| notice.contains("markup")),
        "nothing said why: {notices:?}"
    );
}

/// N1: a file open in Cove with nothing to save, replaced by
/// another app while the warning is up, stays where it is, with a note;
/// the check is made when the file would move, not only when Cove asked.
#[test]
fn an_open_file_replaced_while_asking_stays_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let path = folder.join(format!("{}-open.md", marker()));
    std::fs::write(&path, "# Open\n").unwrap();
    let mut driver = Driver::new();
    let task = driver.prev.open_document(path.clone());
    driver.add(task);
    let loaded = driver.run_until(LIMIT, |driver| {
        driver
            .prev
            .tab_showing(&path)
            .and_then(|doc| match &driver.prev.tab(doc)?.content {
                Content::Document(document) => document.markdown.as_deref(),
                Content::Start(_) => None,
            })
            .is_some_and(|markdown| markdown.has_content())
    });
    assert!(loaded, "the Markdown file opened");
    let doc = driver.prev.tab_showing(&path).unwrap();
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    // Another program writes a new file in its place while Cove asks.
    let other = folder.join("other");
    std::fs::write(&other, "# A new version from another app\n").unwrap();
    std::fs::rename(&other, &path).unwrap();
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let settled = driver.run_until(LIMIT, |driver| {
        driver.prev.trash_batches.is_empty() && driver.prev.tab_showing(&path).is_none()
    });
    let _landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(settled, "the move never finished");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "# A new version from another app\n",
        "the new version went to the Trash"
    );
    let (title, detail) = driver.prev.trash_notes.last().expect("a note").clone();
    assert_eq!(
        title,
        format!("“{}” wasn’t moved to the Trash", name_of(&path))
    );
    assert!(detail.contains("Another app changed it"), "{detail}");
}

/// N2: quitting at the moment Move to Trash is confirmed still
/// finishes the move once the edits are written, before Cove quits.
#[test]
fn quitting_as_the_move_is_confirmed_still_moves_the_file() {
    let (_dir, original) = form_in_folder();
    let path = original.with_file_name(format!("{}-quit.pdf", marker()));
    std::fs::rename(&original, &path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, fill(&path, "Grace Hopper"));
    let doc = driver.prev.doc(id);
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    // ⌘Q at once, while the edit is still being written.
    driver.quit(id);
    let ended = driver.run_until(LIMIT, |driver| driver.exited);
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(ended, "Cove never quit");
    assert!(
        !path.exists() && landed.0.len() == 1,
        "Cove quit without moving the file, and said nothing: notes {:?}",
        driver.prev.trash_notes
    );
    assert_eq!(field_on_disk(&landed.0[0], "name").value, "Grace Hopper");
}

/// N3: while a closed PDF is still writing its last edits (a
/// final save Cove is waiting on), nothing moves; the files move once
/// that write is done.
#[test]
fn files_wait_for_a_closed_pdf_still_writing() {
    let mut prev = bare();
    let (_dir, files) = recent_folder(&mut prev, &["a.pdf"]);
    let id = start_window(&mut prev);
    let _ = prev.update(Message::StartPick(
        id,
        files[0].clone(),
        start::Pick::Toggle,
    ));
    let (key, modifiers) = command_backspace();
    let _ = prev.update(Message::Key(id, key, modifiers));
    // A window just closed, and its PDF is still writing.
    prev.pending_saves += 1;
    let ticket = last_question(&prev);
    let _ = prev.update(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let _ = prev.update(Message::Nothing);
    assert!(files[0].exists(), "moved while a write was still going");
    assert_eq!(prev.trash_batches.len(), 1, "waiting");
    // The write is done.
    let _ = prev.update(Message::FinalSaveDone);
    let _landed = Landed(std::mem::take(&mut prev.trash_landed));
    assert!(!files[0].exists(), "moved once the write was done");
    assert!(prev.trash_batches.is_empty());
}

/// Opens a PDF in its folder, adds a note and chooses File > Move to Trash
/// at once, then waits while the warning is up until Cove's autosave
/// (1.5 s) has written the note, as when the user reads the warning.
fn pdf_autosaved_while_asking(name: &str) -> (Driver, PathBuf, u64, tempfile::TempDir) {
    let (dir, original) = form_in_folder();
    let path = original.with_file_name(format!("{}-{name}.pdf", marker()));
    std::fs::rename(&original, &path).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    driver.edit(id, crate::app::save_tests::note("B+"));
    let doc = driver.prev.doc(id);
    assert_ne!(
        driver.prev.save_state(doc),
        SaveState::Saved,
        "the note was still owed when Cove asked"
    );
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    let ticket = last_question(&driver.prev);
    let saved = driver.run_until(LIMIT, |driver| {
        crate::app::save_tests::notes_on_disk(&path) == ["B+"]
            && driver.prev.save_state(doc) == SaveState::Saved
    });
    assert!(
        saved,
        "the autosave wrote the note while the warning was up"
    );
    (driver, path, ticket, dir)
}

/// Cove's own autosave while the
/// warning is up is not another app's change. The file moves, with its
/// note, and no "Another app changed it" note.
#[test]
fn cove_s_own_autosave_while_asking_still_moves_the_file() {
    let (mut driver, path, ticket, _dir) = pdf_autosaved_while_asking("autosaved");
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let settled = driver.run_until(LIMIT, |driver| {
        driver.prev.trash_batches.is_empty() && driver.prev.tab_showing(&path).is_none()
    });
    let landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(settled, "the move never finished");
    assert!(
        !path.exists(),
        "Cove's own autosave was taken for another app: {:?}",
        driver.prev.trash_notes
    );
    assert!(
        driver.prev.trash_notes.is_empty(),
        "{:?}",
        driver.prev.trash_notes
    );
    let moved = landed.0.first().expect("the file is in the Trash");
    assert_eq!(crate::app::save_tests::notes_on_disk(moved), ["B+"]);
}

/// F1's other side: after Cove's autosave, another app replacing the file
/// while the warning is still up keeps it where it is, with the note.
#[test]
fn a_file_replaced_after_cove_s_autosave_while_asking_stays() {
    let (mut driver, path, ticket, _dir) = pdf_autosaved_while_asking("replaced");
    let other = path.with_file_name("other.pdf");
    std::fs::copy(&path, &other).unwrap();
    std::fs::rename(&other, &path).unwrap();
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let settled = driver.run_until(LIMIT, |driver| {
        driver.prev.trash_batches.is_empty() && driver.prev.tab_showing(&path).is_none()
    });
    let _landed = Landed(std::mem::take(&mut driver.prev.trash_landed));
    assert!(settled, "the move never finished");
    assert!(path.exists(), "the replaced file went to the Trash");
    let (_, detail) = driver.prev.trash_notes.last().expect("a note").clone();
    assert!(detail.contains("Another app changed it"), "{detail}");
}

/// Opens Mark up on photo tab `doc` in window `id`, and draws a note on it
/// when `draw`.
fn open_markup(driver: &mut Driver, id: window::Id, doc: DocId, draw: bool) {
    driver.send(Message::Image(doc, image_window::Message::ToggleMarkup));
    let ready = driver.run_until(LIMIT, |driver| {
        driver
            .images(id)
            .and_then(|images| images.agent_markup())
            .is_some_and(|(_, viewer, _)| viewer.is_some())
    });
    assert!(ready, "markup started");
    if !draw {
        return;
    }
    driver.send(Message::Image(
        doc,
        image_window::Message::Markup(
            0,
            pdf_window::Message::Edit(EditMessage::Agent(Box::new(crate::app::save_tests::note(
                "Drawn",
            )))),
        ),
    ));
    // Drawn and then let go, as after a stroke: nothing is picked, so ⌘⌫
    // is not the markup's own Delete.
    let drawn = driver.run_until(LIMIT, |driver| {
        driver
            .images(id)
            .and_then(|images| images.agent_markup())
            .is_some_and(|(_, viewer, _)| {
                viewer.is_some_and(|viewer| viewer.selected_annotation().is_some())
            })
    });
    assert!(drawn, "the note was drawn");
    driver.send(Message::Image(
        doc,
        image_window::Message::Markup(0, pdf_window::Message::Edit(EditMessage::Deselect)),
    ));
}

/// The notes the photo tab `doc` shows.
fn photo_notices(driver: &mut Driver, doc: DocId) -> Vec<String> {
    driver
        .prev
        .images_mut(doc)
        .unwrap()
        .notices()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// ⌘⌫ on a photo with markup drawn and not exported says
/// why it stays, as File > Move to Trash does, instead of doing nothing.
#[test]
fn command_backspace_on_a_photo_with_drawn_markup_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let photo = folder.join(format!("{}-drawnmarkup.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&photo);
    let doc = driver.prev.active(id).expect("the photo's tab");
    open_markup(&mut driver, id, doc, true);
    let (key, modifiers) = command_backspace();
    driver.send(Message::Key(id, key, modifiers));
    let _ = driver.run_until(Duration::from_millis(300), |_| false);
    assert!(
        driver.prev.trash_asked.is_empty(),
        "asked about a move that can't happen"
    );
    assert!(photo.exists());
    let notices = photo_notices(&mut driver, doc);
    assert!(
        notices.iter().any(|notice| notice.contains("markup")),
        "⌘⌫ said nothing: {notices:?}"
    );
}

/// Mark up open with nothing drawn loses nothing, so File >
/// Move to Trash does not show the markup note: Cove asks as usual and the
/// photo moves.
#[test]
fn a_photo_with_mark_up_open_and_nothing_drawn_moves() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let photo = folder.join(format!("{}-blankmarkup.png", marker()));
    image::RgbaImage::new(3, 2).save(&photo).unwrap();
    let mut driver = Driver::new();
    let id = driver.open(&photo);
    let doc = driver.prev.active(id).expect("the photo's tab");
    open_markup(&mut driver, id, doc, false);
    let task = driver.prev.shortcut(doc, Action::MoveToTrash);
    driver.add(task);
    // Notes fade after a while: read them before waiting on anything.
    let _ = driver.run_until(Duration::from_millis(300), |_| false);
    let notices = photo_notices(&mut driver, doc);
    let asked = driver.run_until(LIMIT, |driver| !driver.prev.trash_asked.is_empty());
    assert!(
        !notices.iter().any(|notice| notice.contains("markup")),
        "the markup note showed with nothing drawn: {notices:?}"
    );
    assert!(asked, "Cove asked before moving the photo");
    let ticket = last_question(&driver.prev);
    driver.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    let moved = driver.run_until(LIMIT, |_| !photo.exists());
    let _landed = Landed(
        own_in_trash()
            .into_iter()
            .filter(|path| path.to_string_lossy().contains("-blankmarkup"))
            .collect(),
    );
    assert!(
        moved,
        "the photo stayed: {:?}",
        photo_notices(&mut driver, doc)
    );
}

/// choosing Apply Redactions in the markup bar's ⋯ menu
/// closes the menu, so it does not stay open behind the question.
#[test]
fn the_more_menu_closes_when_apply_redactions_asks() {
    let (_dir, path) = crate::app::save_tests::form_in_folder();
    let mut driver = Driver::new();
    let id = driver.open(&path);
    let doc = driver.prev.doc(id);
    driver.send(Message::Pdf(
        doc,
        pdf_window::Message::Overflow(Some(pdf_window::Bar::Markup)),
    ));
    assert!(
        driver.pdf(id).unwrap().overflow_shown(),
        "the ⋯ menu opened"
    );
    driver.send(Message::Pdf(
        doc,
        pdf_window::Message::ConfirmRedactions(true),
    ));
    assert!(
        !driver.pdf(id).unwrap().overflow_shown(),
        "the ⋯ menu stayed open behind Apply redactions?"
    );
}
