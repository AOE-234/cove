use super::*;

#[test]
fn one_write_per_close_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    crate::count_writes(&path);
    let mut store = Places::new(Some(path.clone()));
    store
        .queue(vec![
            ("a".into(), place(1)),
            ("b".into(), place(2)),
            ("a".into(), place(3)),
        ])
        .unwrap();
    assert_eq!(store.get(Path::new("a")), Some(place(3)));
    store.drain().unwrap();
    assert_eq!(crate::writes(&path), 1);
    let mut reopened = Places::new(Some(path));
    assert_eq!(reopened.get(Path::new("b")), Some(place(2)));
    assert_eq!(reopened.get(Path::new("a")), Some(place(3)));
}
#[test]
fn busy_places_stay_current_until_the_other_writer_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let lock = std::fs::File::create(path.with_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    let mut store = Places::new(Some(path.clone()));
    let a = Path::new("a");
    store.queue(vec![(a.into(), place(1))]).unwrap();
    assert_eq!(store.get(a), Some(place(1)));
    assert!(!path.exists());
    lock.unlock().unwrap();
    store.clear().unwrap();
    store.queue(vec![("b".into(), place(2))]).unwrap();
    store.drain().unwrap();
    let mut reopened = Places::new(Some(path));
    assert_eq!(reopened.get(a), None);
    assert_eq!(reopened.get(Path::new("b")), Some(place(2)));
}
#[test]
fn a_place_a_busy_moment_kept_off_the_disk_is_saved_with_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let [a, b] = ["a", "b"].map(Path::new);
    let mut store = Places::new(Some(path.clone()));
    store.remember(Path::new("c"), place(9)).unwrap();
    let lock = std::fs::File::create(path.with_extension("lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(store.remember(a, place(1)).is_err());
    assert!(store.clear().is_err());
    assert_eq!(store.get(a), Some(place(1)));
    lock.unlock().unwrap();
    store.remember(b, place(2)).unwrap();
    let mut reopened = Places::new(Some(path.clone()));
    assert_eq!(reopened.get(a), Some(place(1)));
    assert_eq!(reopened.get(b), Some(place(2)));
    store.clear().unwrap();
    store.remember(b, place(3)).unwrap();
    let mut reopened = Places::new(Some(path));
    assert_eq!([reopened.get(a), store.get(a)], [None, None]);
}

fn place(page: usize) -> Place {
    Place {
        page,
        x: -1.25,
        y: 123.5,
        zoom: 1.25,
        fit: None,
        layout: Layout::TwoPages,
        sidebar: None,
        filmstrip: false,
        sidebar_only: false,
    }
}

#[test]
fn filmstrip_keeps_the_catalog_readable_by_cove_0_14_26() {
    #[derive(Deserialize, Debug, PartialEq)]
    #[serde(rename_all = "kebab-case")]
    enum OldSidebar {
        Thumbnails,
        Contents,
        Bookmarks,
        Notes,
        Outline,
    }
    #[derive(Deserialize)]
    struct OldPlace {
        page: usize,
        sidebar: Option<OldSidebar>,
    }
    #[derive(Deserialize)]
    struct OldEntry {
        path: PathBuf,
        place: OldPlace,
    }
    #[derive(Deserialize)]
    struct OldCatalog {
        document: Vec<OldEntry>,
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mut places = Places::new(Some(path.clone()));
    let pdf = Path::new("grade.pdf");
    let picture = Path::new("diagram.svg");
    let mut grade = place(9);
    grade.sidebar = Some(SavedSidebar::Notes);
    let mut photo = place(0);
    photo.sidebar_only = true;
    photo.filmstrip = true;
    places.remember(pdf, grade).unwrap();
    places.remember(picture, photo).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    let old: OldCatalog = toml::from_str(&text).unwrap();
    let [first, second] = &old.document[..] else {
        panic!("lost a place")
    };
    assert_eq!(first.path, picture);
    assert_eq!(first.place.sidebar, None);
    assert_eq!(second.path, pdf);
    assert_eq!(second.place.page, 9);
    assert_eq!(second.place.sidebar, Some(OldSidebar::Notes));
    assert!(text.contains("filmstrip = true"));
    assert!(!text.contains("filmstrip = false"));
    assert_eq!(Places::new(Some(path.clone())).get(picture), Some(photo));

    let preview = text.replace("filmstrip = true", r#"sidebar = "filmstrip""#);
    std::fs::write(&path, preview).unwrap();
    assert_eq!(Places::new(Some(path)).get(picture), Some(photo));
}

#[test]
fn a_future_sidebar_does_not_erase_neighboring_places() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mut places = Places::new(Some(path.clone()));
    let mut middle = place(2);
    middle.sidebar = Some(SavedSidebar::Bookmarks);
    places.remember(Path::new("a.pdf"), place(1)).unwrap();
    places.remember(Path::new("b.pdf"), middle).unwrap();
    places.remember(Path::new("c.pdf"), place(3)).unwrap();
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("bookmarks", "future_panel");
    let text = format!("future = \"kept\"\n{text}");
    std::fs::write(&path, text).unwrap();

    let mut reopened = Places::new(Some(path.clone()));
    assert_eq!(reopened.get(Path::new("a.pdf")), Some(place(1)));
    assert_eq!(reopened.get(Path::new("c.pdf")), Some(place(3)));
    reopened.remember(Path::new("d.pdf"), place(4)).unwrap();
    let mut saved = Places::new(Some(path.clone()));
    assert_eq!(saved.get(Path::new("a.pdf")), Some(place(1)));
    assert_eq!(saved.get(Path::new("c.pdf")), Some(place(3)));

    // What only a later Cove understands is still there for it.
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("future = \"kept\"") && text.contains("future_panel"));
    std::fs::write(&path, text.replace("future_panel", "bookmarks")).unwrap();
    let mut later = Places::new(Some(path.clone()));
    assert_eq!(later.get(Path::new("b.pdf")), Some(middle));

    // A new place for the same file takes its row, and Clear takes all.
    std::fs::write(&path, &text).unwrap();
    let mut here = Places::new(Some(path.clone()));
    here.remember(Path::new("b.pdf"), place(5)).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches("b.pdf").count(), 1);
    std::fs::write(&path, text.replace("zoom", "future_zoom")).unwrap();
    let mut here = Places::new(Some(path.clone()));
    here.clear().unwrap();
    assert!(!std::fs::read_to_string(&path).unwrap().contains(".pdf"));
}

#[test]
fn only_the_500_most_recent_places_survive_and_updates_refresh_recency() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mut places = Places::new(Some(path.clone()));
    for page in 0..501 {
        let name = PathBuf::from(format!("{page}.pdf"));
        let entries = &mut places.entries().documents;
        if page < 499 {
            entries.push(Entry {
                path: name,
                place: place(page),
            });
        } else {
            places.remember(&name, place(page)).unwrap();
        }
    }
    let mut reopened = Places::new(Some(path));
    assert_eq!(reopened.entries().documents.len(), 500);
    assert_eq!(reopened.get(Path::new("499.pdf")), Some(place(499)));
    assert_eq!(reopened.get(Path::new("500.pdf")), Some(place(500)));
    assert_eq!(reopened.get(Path::new("498.pdf")), None);
    reopened.remember(Path::new("0.pdf"), place(10)).unwrap();
    assert_eq!(reopened.entries().documents[0].path, Path::new("0.pdf"));
    assert_eq!(reopened.get(Path::new("0.pdf")), Some(place(10)));
    assert_eq!(reopened.entries().documents.len(), 500);
}

#[test]
fn malformed_storage_is_cached_as_empty_until_a_valid_write_or_clear() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let pdf = Path::new("reading.pdf");
    let malformed = "[[document]\nthis is not TOML";
    std::fs::write(&path, malformed).unwrap();
    let mut places = Places::new(Some(path.clone()));
    assert_eq!(places.get(pdf), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), malformed);

    let mut other = Places::new(Some(path.clone()));
    other.remember(pdf, place(2)).unwrap();
    assert_eq!(places.get(pdf), None, "a subsequent open re-read the store");
    places.remember(pdf, place(3)).unwrap();
    assert_eq!(Places::new(Some(path.clone())).get(pdf), Some(place(3)));

    std::fs::write(&path, malformed).unwrap();
    let mut places = Places::new(Some(path.clone()));
    places.clear().unwrap();
    assert!(
        toml::from_str::<Entries>(&std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .documents
            .is_empty()
    );
}

#[test]
fn separate_stores_preserve_each_others_unrelated_documents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mut seed = Places::new(Some(path.clone()));
    seed.remember(Path::new("seed.pdf"), place(1)).unwrap();

    let mut first = Places::new(Some(path.clone()));
    let mut second = Places::new(Some(path.clone()));
    assert_eq!(first.get(Path::new("seed.pdf")), Some(place(1)));
    assert_eq!(second.get(Path::new("seed.pdf")), Some(place(1)));

    first.remember(Path::new("first.pdf"), place(4)).unwrap();
    second.remember(Path::new("second.pdf"), place(7)).unwrap();

    let mut reopened = Places::new(Some(path));
    assert_eq!(reopened.get(Path::new("first.pdf")), Some(place(4)));
    assert_eq!(reopened.get(Path::new("second.pdf")), Some(place(7)));
    assert_eq!(reopened.get(Path::new("seed.pdf")), Some(place(1)));
}

#[test]
fn stale_writer_does_not_restore_cleared_history() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mut first = Places::new(Some(path.clone()));
    let mut second = Places::new(Some(path.clone()));

    first.remember(Path::new("old.pdf"), place(3)).unwrap();
    second.clear().unwrap();
    assert_eq!(
        Places::new(Some(path.clone())).get(Path::new("old.pdf")),
        None
    );

    first.remember(Path::new("new.pdf"), place(6)).unwrap();
    let mut reopened = Places::new(Some(path));
    assert_eq!(reopened.get(Path::new("old.pdf")), None);
    assert_eq!(reopened.get(Path::new("new.pdf")), Some(place(6)));
}

#[test]
fn unread_sibling_in_same_folder_inherits_latest_folder_zoom_and_layout() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("places.toml");
    let mut places = Places::new(Some(store.clone()));

    let reading_a = PathBuf::from("/course/week3/student-a.pdf");
    let reading_b = PathBuf::from("/course/week3/student-b.pdf");
    let other_folder = PathBuf::from("/course/week4/student-c.pdf");

    let saved_a = Place {
        page: 4,
        x: 18.0,
        y: 220.0,
        zoom: 1.45,
        fit: None,
        layout: Layout::Continuous,
        sidebar: Some(SavedSidebar::Contents),
        filmstrip: false,
        sidebar_only: false,
    };
    places.remember(&reading_a, saved_a).unwrap();

    assert_eq!(places.get_or_folder_zoom(&reading_a), Some(saved_a));
    assert_eq!(
        places.get_or_folder_zoom(&reading_b),
        Some(Place {
            page: 0,
            x: 0.0,
            y: 0.0,
            zoom: 1.45,
            fit: None,
            layout: Layout::Continuous,
            sidebar: None,
            filmstrip: false,
            sidebar_only: false,
        })
    );
    assert_eq!(places.get_or_folder_zoom(&other_folder), None);
    assert_eq!(places.get(&reading_b), None);
}

#[test]
fn markdown_outline_in_same_folder_never_overwrites_pdf_folder_zoom() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("places.toml");
    let mut places = Places::new(Some(store.clone()));

    let pdf_a = PathBuf::from("/course/week3/lecture-1.pdf");
    let notes = PathBuf::from("/course/week3/notes.md");
    let pdf_b = PathBuf::from("/course/week3/lecture-2.pdf");

    let outline = Place {
        x: 0.,
        y: 0.,
        zoom: 1.,
        layout: Layout::Continuous,
        sidebar_only: true,
        ..place(0)
    };
    places
        .remember(
            &pdf_a,
            Place {
                x: 0.,
                y: 40.,
                zoom: 1.5,
                ..place(2)
            },
        )
        .unwrap();
    places
        .remember(
            &notes,
            Place {
                sidebar: Some(SavedSidebar::Outline),
                ..outline
            },
        )
        .unwrap();
    let mut reloaded = Places::new(Some(store.clone()));
    assert_eq!(
        reloaded.get(&notes).and_then(|p| p.sidebar),
        Some(SavedSidebar::Outline)
    );
    let inherited = reloaded.get_or_folder_zoom(&pdf_b).unwrap();
    assert_eq!(inherited.zoom, 1.5);
    assert_eq!(inherited.layout, Layout::TwoPages);
    assert_eq!(inherited.sidebar, None);

    reloaded.remember(&notes, outline).unwrap();
    let mut reloaded2 = Places::new(Some(store));
    assert_eq!(reloaded2.get(&notes).and_then(|p| p.sidebar), None);
    let inherited2 = reloaded2.get_or_folder_zoom(&pdf_b).unwrap();
    assert_eq!(inherited2.zoom, 1.5);
    assert_eq!(inherited2.layout, Layout::TwoPages);
}

#[test]
fn a_file_that_cannot_be_read_for_a_moment_keeps_its_places() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let mode = |mode| {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let mut before = Places::new(Some(path.clone()));
    before.remember(Path::new("old"), place(1)).unwrap();
    mode(0);
    let mut store = Places::new(Some(path.clone()));
    assert_eq!(store.get(Path::new("old")), None);
    assert!(store.remember(Path::new("new"), place(2)).is_err());
    mode(0o644);
    store.remember(Path::new("next"), place(3)).unwrap();
    let mut reopened = Places::new(Some(path.clone()));
    for (name, page) in [("old", 1), ("new", 2), ("next", 3)] {
        assert_eq!(reopened.get(Path::new(name)), Some(place(page)), "{name}");
    }
}

#[test]
fn a_damaged_list_of_places_is_copied_before_it_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("places.toml");
    let copy = dir.path().join("places.unreadable.toml");
    let damaged = "[[document]\npath = ";
    std::fs::write(&path, damaged).unwrap();
    let mut places = Places::new(Some(path.clone()));
    let place = Place {
        page: 3,
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        fit: None,
        layout: Layout::default(),
        sidebar: None,
        filmstrip: false,
        sidebar_only: false,
    };
    let read = Path::new("/docs/read.pdf");
    places.remember(read, place).unwrap();
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), damaged);
    assert_eq!(Places::new(Some(path)).get(read), Some(place));
    // Clear Recents leaves no list behind, nor a copy of one.
    places.clear().unwrap();
    assert!(!copy.exists());
}
