use super::*;

#[test]
fn a_file_that_arrived_after_the_question_is_not_trashed() {
    let mut prev = bare();
    let id = start_window(&mut prev);
    let dir = crate::app::test_folder();
    let path = dir.path().join(format!("{}-late.md", marker()));
    let _ = prev.ask_to_trash(id, vec![path.clone()], None);
    std::fs::write(&path, "new arrival").unwrap();
    answer(&mut prev, true, false);
    assert!(prev.trash_landed.is_empty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new arrival");
}

#[test]
fn markdown_replaced_before_trash_prompt_stays_open_and_untouched() {
    for svg in [true, false] {
        let dir = crate::app::test_folder();
        let mut d = Driver::new();
        let path = dir
            .path()
            .join(if svg { "drawing.svg" } else { "notes.md" });
        std::fs::write(
            &path,
            if svg {
                prev_test_kit::save::DRAWING
            } else {
                "Original"
            },
        )
        .unwrap();
        let doc = if svg {
            let w = d.open(&path);
            d.prev.doc(w)
        } else {
            d.open_markdown(&path, LIMIT).1
        };
        let other = dir.path().join("replacement");
        std::fs::write(&other, "Replacement").unwrap();
        std::fs::rename(other, &path).unwrap();
        let task = d.prev.shortcut(doc, Action::MoveToTrash);
        d.add(task);
        assert!(d.prev.trash_asked.is_empty());
        assert!(d.run_until(LIMIT, |d| !d.prev.trash_notes.is_empty()));
        assert!(d.prev.trash_notes[0].1.contains("Another app changed it"));
        assert_eq!(d.prev.tab_showing(&path), Some(doc));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "Replacement");
    }
}

#[test]
fn a_note_that_could_not_be_read_can_still_be_moved() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let path = folder.join(format!("{}-unreadable.md", marker()));
    std::fs::write(&path, "Private").unwrap();
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&path, mode(0)).unwrap();
    let mut d = Driver::new();
    let open = d.prev.open_paths(vec![path.clone()]);
    d.add(open);
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&path).is_some()));
    // waits: until the failed reading of the note has been answered.
    d.run_for(Duration::from_millis(100));
    let doc = d.prev.tab_showing(&path).unwrap();
    let ask = d.prev.shortcut(doc, Action::MoveToTrash);
    d.add(ask);
    assert_eq!((d.prev.trash_asked.len(), d.prev.trash_notes.len()), (1, 0));
    let ticket = last_question(&d.prev);
    d.send(Message::External(External::TrashAnswered(
        ticket, true, false,
    )));
    assert!(d.run_until(LIMIT, |d| !path.exists() && d.prev.tab(doc).is_none()));
    assert!(d.prev.trash_notes.is_empty());
}

#[test]
fn files_changed_before_the_question_are_named_in_one_note() {
    let dir = crate::app::test_folder();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let mut d = Driver::new();
    let mut paths = Vec::new();
    for name in ["one", "two", "three"] {
        let path = folder.join(format!("{}-{name}.md", marker()));
        std::fs::write(&path, "Original").unwrap();
        d.open_markdown(&path, LIMIT);
        paths.push(path);
    }
    for path in &paths {
        let other = folder.join("replacement");
        std::fs::write(&other, "Replacement").unwrap();
        std::fs::rename(other, path).unwrap();
    }
    let window = *d.prev.windows.keys().next().unwrap();
    let ask = d.prev.ask_to_trash(window, paths.clone(), None);
    d.add(ask);
    d.send(Message::Nothing);
    assert!(d.run_until(LIMIT, |d| !d.prev.trash_notes.is_empty()));
    assert!(d.prev.trash_asked.is_empty());
    let [(title, detail)] = &d.prev.trash_notes[..] else {
        panic!("{:?}", d.prev.trash_notes)
    };
    assert!(title.starts_with("3 files"), "{title}");
    for path in &paths {
        assert!(detail.contains(&name_of(path)), "{detail}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "Replacement");
    }
}
