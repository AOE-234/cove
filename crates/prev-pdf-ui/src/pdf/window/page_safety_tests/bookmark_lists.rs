//! Bookmarks changed while the file they stand in is another one, or was
//! changed by someone else. Every check reads the files again.
use super::chosen::replaced;
use super::*;

fn reload(window: &mut PdfWindow) {
    let task = window.update(Message::FileChangedOnDisk);
    assert!(window.live_reload_pending.is_some());
    deliver_until(window, task, |window| window.live_reload_pending.is_none());
}

fn rows(list: &Path, document: &Path) -> Vec<(usize, String)> {
    let store = BookmarkStore::read_for_update(list).unwrap();
    let rows = store.get(document).iter();
    rows.map(|b| (b.page, b.title.clone())).collect()
}

/// As another Cove writes them.
fn elsewhere(list: &Path, document: &Path, bookmarks: &[(usize, &str)]) {
    let mut store = BookmarkStore::read_for_update(list).unwrap();
    let title = |title: &str| title.to_owned();
    let bookmarks: Vec<_> = bookmarks
        .iter()
        .map(|&(page, t)| Bookmark {
            page,
            title: title(t),
        })
        .collect();
    store.replace(document, &bookmarks);
    store.save_to(list).unwrap();
}

fn named(pages: &[(usize, &str)]) -> Vec<(usize, String)> {
    pages.iter().map(|&(p, t)| (p, t.to_owned())).collect()
}

fn listed(window: &PdfWindow) -> Vec<(usize, String)> {
    let rows = window.bookmarks();
    rows.iter().map(|b| (b.page, b.title.clone())).collect()
}

#[test]
fn a_change_goes_into_the_file_as_it_stands_not_over_it() {
    if !super::super::save_tests::alone() {
        return;
    }
    let (_dir, path, mut a) = open(&WIDTHS);
    let list = bookmarks::default_path().unwrap();
    let _ = a.toggle_bookmark(1);
    a.rename_bookmark(1, "Mine", false);
    // Added, renamed and taken away by another Cove since.
    elsewhere(&list, &path, &[(1, "Theirs"), (2, "Two"), (3, "Three")]);
    let _ = a.toggle_bookmark(4);
    a.rename_bookmark(4, "New", false);
    let expected = [(1, "Theirs"), (2, "Two"), (3, "Three"), (4, "New")];
    assert_eq!(rows(&list, &path), named(&expected));
    assert_eq!(listed(&a), named(&expected));

    // Asked for here, there already with a name of its own.
    elsewhere(&list, &path, &[(0, "Start"), (2, "Two")]);
    let _ = a.toggle_bookmark(0);
    a.rename_bookmark(3, "Gone", false);
    assert_eq!(rows(&list, &path), named(&[(0, "Start"), (2, "Two")]));

    // Agreed to delete those on screen, not one added while it asked.
    let _ = a.clear_bookmarks_if(|_, _, _| {
        elsewhere(&list, &path, &[(0, "Start"), (2, "Two"), (3, "Late")]);
        true
    });
    assert_eq!(rows(&list, &path), named(&[(3, "Late")]));
}

/// Pages moved, deleted and brought back before the PDF is written, while the
/// list becomes another one with bookmarks of its own.
#[test]
fn a_page_change_waiting_for_its_save_renumbers_the_list_in_use_then() {
    if !super::super::save_tests::alone() {
        return;
    }
    let (dir, path, mut a) = open(&WIDTHS);
    let first = prev_store::paths::Locations::defaults().unwrap();
    let mut second = first.clone();
    second.bookmarks = dir.path().join("other.toml");
    elsewhere(&first.bookmarks, &path, &[(0, "A")]);
    elsewhere(&second.bookmarks, &path, &[(3, "Three"), (4, "Four")]);
    a.reload_lists();
    assert_eq!(listed(&a), named(&[(0, "A")]));

    let step = |a: &mut PdfWindow, task: Task<PdfMessage>| {
        let task = a.viewer_task(task);
        let idle = |a: &PdfWindow| !a.viewer().unwrap().page_change_pending();
        deliver_until(a, task, idle);
    };
    let moving = a.viewer_mut().unwrap().move_pages(&[4], 0);
    step(&mut a, moving);
    let _ = a.toggle_bookmark(2);
    a.rename_bookmark(2, "While waiting", false);
    assert_eq!(rows(&first.bookmarks, &path), named(&[(0, "A")]));

    prev_store::paths::set_locations(second.clone());
    a.reload_lists();
    let moved = [(0, "Four"), (2, "While waiting"), (4, "Three")];
    assert_eq!(listed(&a), named(&moved));
    save(&mut a);
    assert_eq!(rows(&second.bookmarks, &path), named(&moved));
    assert_eq!(rows(&first.bookmarks, &path), named(&[(0, "A")]));

    // Taken out with its page and written; undone, it has its name again.
    a.viewer_mut().unwrap().selected_pages = [0].into();
    let removing = a.viewer_mut().unwrap().remove_pages();
    step(&mut a, removing);
    save(&mut a);
    let without = [(1, "While waiting"), (3, "Three")];
    assert_eq!(rows(&second.bookmarks, &path), named(&without));
    let undoing = a.shortcut(Action::Undo).unwrap();
    deliver_until(&mut a, undoing, |a| {
        !a.viewer().unwrap().page_change_pending()
    });
    save(&mut a);
    assert_eq!(rows(&second.bookmarks, &path), named(&moved));
    prev_store::paths::set_locations(first);
}

#[test]
fn a_name_being_typed_at_the_switch_does_not_go_into_the_other_list() {
    if !super::super::save_tests::alone() {
        return;
    }
    use prev_store::note_folders::{NoteFolder, NoteFolderStore};
    let (dir, path, mut a) = open(&WIDTHS);
    let first = prev_store::paths::Locations::defaults().unwrap();
    let mut second = first.clone();
    second.bookmarks = dir.path().join("other.toml");
    second.note_folders = dir.path().join("other folders.toml");
    let folders = |list: &Path| {
        let store = NoteFolderStore::load_from(list).unwrap();
        store.get(&path).to_vec()
    };
    for (places, name) in [(&first, "First"), (&second, "Second")] {
        elsewhere(&places.bookmarks, &path, &[(1, name)]);
        let mut store = NoteFolderStore::default();
        let folder = NoteFolder {
            id: 7,
            name: name.into(),
            collapsed: false,
            notes: Vec::new(),
        };
        store.replace(&path, vec![folder]);
        store.save_to(&places.note_folders).unwrap();
    }
    a.reload_lists();
    let _ = a.update(Message::RenameBookmark(1));
    let _ = a.update(Message::BookmarkTitleChanged("Typed".into()));
    let _ = a.update(Message::RenameNoteFolder(7));
    let _ = a.update(Message::NoteFolderName("Typed".into()));
    prev_store::paths::set_locations(second.clone());
    a.reload_lists();
    let _ = a.update(Message::SaveBookmarkTitle);
    let _ = a.update(Message::SaveNoteFolderName);
    prev_store::paths::set_locations(first.clone());
    for (places, name) in [(&first, "First"), (&second, "Second")] {
        assert_eq!(rows(&places.bookmarks, &path), named(&[(1, name)]));
        assert_eq!(folders(&places.note_folders)[0].name, name);
    }
}

#[test]
fn a_bookmark_name_being_typed_outlives_a_new_version_of_the_file() {
    let list = bookmarks::default_path();
    for pages in [5, 1] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let _ = a.toggle_bookmark(1);
        let _ = a.update(Message::RenameBookmark(1));
        let _ = a.update(Message::BookmarkTitleChanged("Typed".into()));
        replaced(&path, &[300; 5][..pages]);
        reload(&mut a);
        assert_eq!(shown(&a), vec![300; pages]);
        let _ = a.update(Message::SaveBookmarkTitle);
        let kept = rows(list.as_ref().unwrap(), &path);
        assert_eq!(kept[0].1 == "Typed", pages > 1, "{kept:?}");
    }
}

#[test]
fn bookmarks_stay_listed_when_their_file_cannot_be_read_again() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let list = bookmarks::default_path().unwrap();
    elsewhere(&list, &path, &[(1, "One")]);
    a.reload_lists();
    let whole = std::fs::read(&list).unwrap();
    std::fs::write(&list, "[[[").unwrap();
    replaced(&path, &[300; 5]);
    reload(&mut a);
    assert!(a.notice().is_some());
    assert_eq!(listed(&a), named(&[(1, "One")]));
    // Those of another list are not these.
    a.reload_lists();
    assert!(listed(&a).is_empty());
    std::fs::write(&list, whole).unwrap();
    a.reload_lists();
    assert_eq!(listed(&a), named(&[(1, "One")]));
}

#[test]
fn a_bookmark_leaves_other_warnings_and_ends_its_own() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    let list = bookmarks::default_path().unwrap();
    a.notice = Some("An older version is still there.".into());
    let _ = a.toggle_bookmark(1);
    assert_eq!(a.notice(), Some("An older version is still there."));
    let whole = std::fs::read(&list).unwrap();
    std::fs::write(&list, "[[[").unwrap();
    let _ = a.toggle_bookmark(2);
    assert_ne!(a.notice(), Some("An older version is still there."));
    assert!(a.notice().is_some());
    std::fs::write(&list, whole).unwrap();
    let _ = a.toggle_bookmark(2);
    assert_eq!(a.notice(), None);
}
