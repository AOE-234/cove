use super::*;
use iced::widget::text_editor::{Action as Input, Edit};
use prev::markdown::{Message as M, RevertMessage, edit::SaveOutcome};

const WEEK_1: &str = "# Week 1\r\n\r\nGrade: 中文 🧪\r\n";

struct Notes {
    window: window::Id,
    doc: DocId,
    path: PathBuf,
}

fn open(d: &mut Driver, folder: &Path, text: &str) -> Notes {
    std::fs::create_dir_all(folder).unwrap();
    let path = folder.join("notes.md");
    std::fs::write(&path, text).unwrap();
    reopen(d, path)
}

fn reopen(d: &mut Driver, path: PathBuf) -> Notes {
    let (window, doc) = d.open_markdown(&path, LIMIT);
    Notes { window, doc, path }
}

impl Notes {
    fn md<'a>(&self, d: &'a Driver) -> &'a markdown::MarkdownWindow {
        match &d.prev.tab(self.doc).unwrap().content {
            Content::Document(document) => document.markdown.as_deref().unwrap(),
            Content::Start(_) => unreachable!(),
        }
    }

    fn write(&self, d: &mut Driver, text: &str) {
        if !self.md(d).is_editing() {
            d.send_markdown(self.doc, M::ToggleEdit);
        }
        for c in text.chars() {
            d.send_markdown(self.doc, M::EditAction(Input::Edit(Edit::Insert(c))));
        }
        assert!(self.md(d).has_unsaved_edits());
    }

    fn settle(&self, d: &mut Driver) {
        assert!(d.run_until(LIMIT, |d| {
            let md = self.md(d);
            !md.is_saving() && md.versions_shown().is_none()
        }));
    }

    fn save(&self, d: &mut Driver) {
        d.send_markdown(self.doc, M::SaveEdit);
        self.settle(d);
    }

    fn versions(&self, d: &mut Driver) -> Vec<Version> {
        let task = d.prev.shortcut(self.doc, Action::RevertTo);
        d.add(task);
        assert!(d.run_until(LIMIT, |d| self.md(d).versions_shown().is_some()));
        self.md(d).versions_shown().unwrap().to_vec()
    }

    fn choose(&self, d: &mut Driver, version: &Version) {
        d.send_markdown(self.doc, M::Revert(RevertMessage::Ask(version.clone())));
        d.send_markdown(self.doc, M::Revert(RevertMessage::Confirm));
    }

    fn cancel(&self, d: &mut Driver) {
        d.send_markdown(self.doc, M::Revert(RevertMessage::Cancel));
        assert!(self.md(d).versions_shown().is_none());
    }

    fn step(&self, d: &mut Driver, action: Action) {
        let task = d.prev.shortcut(self.doc, action);
        d.add(task);
    }

    fn on_disk(&self) -> String {
        String::from_utf8(std::fs::read(&self.path).unwrap()).unwrap()
    }
}

fn kept(path: &Path) -> Vec<String> {
    let store = VersionStore::default_location().unwrap();
    let text = |version: &Version| {
        String::from_utf8(store.offered_contents(path, version).unwrap()).unwrap()
    };
    store.offered(path).iter().map(text).collect()
}

#[test]
fn a_note_goes_back_and_forward_again_and_leaves_its_namesake_alone() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let ada = open(&mut d, &dir.path().join("Ada"), WEEK_1);
    let grace = open(&mut d, &dir.path().join("Grace"), "# Grace\n");
    assert!(ada.versions(&mut d).is_empty());
    ada.cancel(&mut d);

    ada.write(&mut d, "A ");
    ada.save(&mut d);
    ada.write(&mut d, "B ");
    ada.save(&mut d);
    let graded = format!("A B {WEEK_1}");
    assert_eq!(ada.on_disk(), graded);
    assert_eq!(
        kept(&ada.path),
        [WEEK_1],
        "one version for each time it is opened"
    );

    grace.write(&mut d, "Not saved ");
    let typed = "Late ";
    ada.write(&mut d, typed);
    let list = ada.versions(&mut d);
    assert_eq!(ada.on_disk(), graded, "opening the list saves nothing");
    ada.choose(&mut d, &list[0]);
    ada.settle(&mut d);
    assert_eq!(ada.on_disk(), WEEK_1);
    assert_eq!(ada.md(&d).notice(), None);
    assert!(!ada.md(&d).has_unsaved_edits());
    let late = format!("A B {typed}{WEEK_1}");
    assert_eq!(kept(&ada.path), [late.as_str(), WEEK_1]);
    assert_eq!(grace.on_disk(), "# Grace\n");
    assert!(kept(&grace.path).is_empty());
    assert!(grace.md(&d).has_unsaved_edits());

    ada.step(&mut d, Action::Undo);
    assert!(ada.md(&d).has_unsaved_edits());
    ada.save(&mut d);
    assert_eq!(ada.on_disk(), late);
    ada.step(&mut d, Action::Redo);
    ada.save(&mut d);
    assert_eq!(ada.on_disk(), WEEK_1);
    d.close_and_wait(ada.window, LIMIT);

    let ada = reopen(&mut Driver::new(), ada.path);
    assert_eq!(ada.on_disk(), WEEK_1);
    assert_eq!(kept(&ada.path), [late.as_str(), WEEK_1]);
    grace.save(&mut d);
    assert_eq!(grace.on_disk(), "Not saved # Grace\n");
}

#[test]
fn a_note_is_put_back_while_reading_without_opening_edit() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let note = open(&mut d, dir.path(), WEEK_1);
    note.write(&mut d, "A ");
    note.save(&mut d);
    d.send_markdown(note.doc, M::ToggleEdit);
    d.close_and_wait(note.window, LIMIT);
    let note = reopen(&mut d, note.path);
    let list = note.versions(&mut d);
    note.choose(&mut d, &list[0]);
    note.settle(&mut d);
    assert_eq!(note.on_disk(), WEEK_1);
    assert_eq!(note.md(&d).counts().1, WEEK_1.lines().count());
    assert!(!note.md(&d).is_editing() && !note.md(&d).has_unsaved_edits());
    assert_eq!(kept(&note.path)[0], format!("A {WEEK_1}"));
}

#[test]
fn a_version_of_a_namesake_is_refused() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let ada = open(&mut d, &dir.path().join("Ada"), WEEK_1);
    let grace = open(&mut d, &dir.path().join("Grace"), "# Grace\n");
    ada.write(&mut d, "A ");
    ada.save(&mut d);
    let adas = ada.versions(&mut d);
    ada.cancel(&mut d);
    assert!(grace.versions(&mut d).is_empty());
    grace.choose(&mut d, &adas[0]);
    grace.settle(&mut d);
    assert_eq!(grace.on_disk(), "# Grace\n");
    let notice = grace.md(&d).notice();
    assert!(notice.is_some_and(|notice| notice.starts_with("Could not revert")));
}

#[test]
fn a_file_another_app_replaced_is_never_put_back_over() {
    for typing in [false, true] {
        let dir = crate::app::test_folder();
        let mut d = Driver::new();
        let note = open(&mut d, dir.path(), WEEK_1);
        note.write(&mut d, "A ");
        note.save(&mut d);
        if typing {
            note.write(&mut d, "Late ");
        }
        let list = note.versions(&mut d);
        replace_on_disk(&note.path, b"# Theirs\n");
        note.choose(&mut d, &list[0]);
        note.settle(&mut d);
        assert!(d.run_until(LIMIT, |d| {
            let md = note.md(d);
            md.edit_sheet_id().is_some() || md.counts().1 == 1
        }));
        assert_eq!(note.on_disk(), "# Theirs\n", "typing: {typing}");
        assert!(
            kept(&note.path).is_empty(),
            "their file has no versions here"
        );
        if typing {
            assert!(note.md(&d).edit_sheet_id().is_some(), "asks what to do");
            assert!(note.md(&d).has_unsaved_edits());
        } else {
            assert_eq!(note.md(&d).notice(), Some("Another app changed this file."));
            assert_eq!(note.md(&d).counts().1, 1, "shows their words");
        }
    }
}

#[test]
fn a_note_that_cannot_be_written_or_kept_stays_as_it_is() {
    // It locks the folder every test's versions are kept in.
    if !prev_test_kit::reading::in_own_process(
        module_path!(),
        "a_note_that_cannot_be_written_or_kept_stays_as_it_is",
    ) {
        return;
    }
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let note = open(&mut d, &dir.path().join("Ada"), WEEK_1);
    note.write(&mut d, "A ");
    note.save(&mut d);
    let graded = note.on_disk();
    note.write(&mut d, "Late ");
    let list = note.versions(&mut d);
    let guard = ReadOnlyFolder::lock_parent(&note.path);
    note.choose(&mut d, &list[0]);
    note.settle(&mut d);
    drop(guard);
    assert_eq!(note.on_disk(), graded);
    assert!(note.md(&d).save_failed() && note.md(&d).has_unsaved_edits());
    assert!(!note.md(&d).can_revert());
    note.save(&mut d);
    assert_eq!(note.on_disk(), format!("A Late {WEEK_1}"));

    let other = open(&mut d, &dir.path().join("Grace"), "# Grace\n");
    other.write(&mut d, "A ");
    let versions = prev_store::paths::locations().unwrap().versions;
    std::fs::create_dir_all(&versions).unwrap();
    let guard = ReadOnlyFolder::lock_dir(&versions);
    other.save(&mut d);
    drop(guard);
    assert_eq!(
        other.on_disk(),
        "# Grace\n",
        "never saved over an original it could not keep"
    );
    assert!(other.md(&d).has_unsaved_edits());
    other.save(&mut d);
    assert_eq!(kept(&other.path), ["# Grace\n"]);
}

#[test]
fn closing_and_quitting_wait_for_the_revert() {
    for quit in [false, true] {
        let dir = crate::app::test_folder();
        let mut d = Driver::new();
        let note = open(&mut d, dir.path(), WEEK_1);
        note.write(&mut d, "A ");
        note.save(&mut d);
        note.write(&mut d, "Late ");
        let list = note.versions(&mut d);
        note.choose(&mut d, &list[0]);
        if quit {
            d.quit_and_wait(note.window, LIMIT);
        } else {
            d.close_and_wait(note.window, LIMIT);
        }
        assert_eq!(note.on_disk(), WEEK_1, "quit: {quit}");
        assert_eq!(kept(&note.path)[0], format!("A Late {WEEK_1}"));
    }
}

#[test]
fn a_note_goes_back_to_the_exact_bytes_with_or_without_its_mark() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let with_mark = format!("\u{feff}{WEEK_1}");
    let note = open(&mut d, dir.path(), &with_mark);
    note.write(&mut d, "A ");
    note.save(&mut d);
    assert_eq!(note.on_disk(), format!("\u{feff}A {WEEK_1}"));
    let list = note.versions(&mut d);
    note.choose(&mut d, &list[0]);
    note.settle(&mut d);
    assert_eq!(note.on_disk(), with_mark);
    assert_eq!(kept(&note.path).len(), 2);

    let moved_mark = format!("A \u{feff}{WEEK_1}");
    let before = prev_store::atomic::FileIdentity::of_path(&note.path).unwrap();
    let after =
        prev_store::atomic::write_if_unchanged(&note.path, moved_mark.as_bytes(), Some(&before))
            .unwrap();
    let store = VersionStore::default_location().unwrap();
    store.wrote(&note.path, &before, &after).unwrap();
    d.send_markdown(note.doc, M::FileChanged);
    assert!(d.run_until(LIMIT, |d| note.md(d).file_gap().is_none()));
    for wanted in [&with_mark, &moved_mark] {
        let list = note.versions(&mut d);
        let at = kept(&note.path).iter().position(|text| text == wanted);
        note.choose(&mut d, &list[at.unwrap()]);
        note.settle(&mut d);
        assert_eq!(note.on_disk(), *wanted);
    }
}

#[test]
fn a_renamed_note_keeps_its_versions() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let mut note = open(&mut d, dir.path(), WEEK_1);
    note.write(&mut d, "A ");
    note.save(&mut d);
    let to = note.path.with_file_name("week 1.md");
    d.send_markdown(note.doc, M::Name(true));
    d.send_markdown(note.doc, M::RenameInput("week 1.md".into()));
    d.send_markdown(note.doc, M::Rename);
    assert!(d.run_until(LIMIT, |d| note.md(d).path() == to));
    note.path = to;
    assert_eq!(note.md(&d).notice(), None);
    let list = note.versions(&mut d);
    note.choose(&mut d, &list[0]);
    note.settle(&mut d);
    assert_eq!(note.on_disk(), WEEK_1);
}

#[test]
fn a_revert_that_fails_after_the_file_was_read_again_names_its_file() {
    let dir = crate::app::test_folder();
    let mut d = Driver::new();
    let note = open(&mut d, dir.path(), WEEK_1);
    let late = SaveOutcome::NotSaved {
        path: dir.path().join("earlier.md"),
        load: u64::MAX,
        why: Box::new(SaveOutcome::Failed("The disk is full.".into())),
    };
    d.send_markdown(note.doc, M::Revert(RevertMessage::Done(late)));
    let notice = note.md(&d).notice().expect("the failure is shown");
    assert!(notice.contains("earlier.md") && notice.contains("The disk is full."));
    assert_eq!(note.on_disk(), WEEK_1);
}
