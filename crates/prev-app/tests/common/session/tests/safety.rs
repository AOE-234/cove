//! File commands on a restored tab, using generated files and the headless
//! menu dispatcher. Never answer the simulated Trash question or call a service.
use super::*;

fn sample(path: &Path) -> View {
    match path.extension().unwrap().to_str().unwrap() {
        "pdf" => {
            fs::write(path, form_pdf()).unwrap();
            View::Pdf { place: None }
        }
        "md" => {
            fs::write(path, "# Reading\n").unwrap();
            View::Markdown {
                y: 0.,
                size: 16,
                full_width: false,
                outline: false,
            }
        }
        "png" => {
            ::image::RgbaImage::new(12, 12).save(path).unwrap();
            View::Photos {
                zoomed: None,
                listed_only: false,
            }
        }
        "svg" => {
            fs::write(path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="10" height="5"/></svg>"#).unwrap();
            View::Photos {
                zoomed: None,
                listed_only: false,
            }
        }
        _ => unreachable!(),
    }
}

fn tab_for(path: &Path) -> saved::Tab {
    saved::Tab {
        view: sample(path),
        files: vec![Reference {
            identity: FileIdentity::of_path(path).unwrap(),
            path: path.to_owned(),
        }],
        current: 0,
    }
}

fn sleeping(name: &str) -> (tempfile::TempDir, Driver, PathBuf, window::Id, DocId) {
    let root = crate::app::test_folder();
    let path = root.path().canonicalize().unwrap().join(name);
    let front = path.with_file_name(if name.ends_with(".pdf") {
        "front.pdf"
    } else {
        "front.md"
    });
    let tabs = vec![tab_for(&path), tab_for(&front)];
    let mut setup = Driver::new();
    let store = enable(&mut setup, root.path());
    setup
        .prev
        .session
        .store
        .finish(vec![saved::Window {
            frame: None,
            active: 1,
            tabs,
        }])
        .unwrap();
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &path);
    let doc = d.prev.tab_showing(&path).unwrap();
    assert!(d.prev.session.sleeping.contains_key(&doc));
    d.send(Message::WindowFocused(window));
    d.prev.settings.ask_before_trash = true;
    (root, d, path, window, doc)
}

fn blocked(d: &mut Driver, doc: DocId) {
    let menu = d.prev.menu_state();
    let share = d.prev.tab(doc).unwrap().content.share_path(false).is_some();
    d.send(Message::External(External::Menu(Action::MoveToTrash)));
    assert_eq!(
        [
            menu.trash,
            !d.prev.trash_questions.is_empty(),
            share,
            menu.rename,
            menu.reveal,
            menu.save,
            menu.export,
            menu.print,
            d.prev.drop_offer(doc).is_some(),
        ],
        [false; 9],
        "Trash, asked, Share target, Rename, Reveal, Save, Export, Print, Add to PDF"
    );
    assert!(iced_runtime::task::into_stream(d.prev.shortcut(doc, Action::Rename)).is_none());
    assert!(d.prev.markdown_mut(doc).is_none() && d.prev.pdf_mut(doc).is_none());
    if let Some(images) = d.prev.images_mut(doc) {
        assert!(!images.share_status().permits(true) && images.trash_target().is_none());
    }
}

#[test]
fn rejected_files_own_no_file_commands_across_all_formats() {
    for name in ["paper.pdf", "notes.md", "picture.png", "drawing.svg"] {
        let (_root, mut d, path, window, doc) = sleeping(name);
        let other = path.with_file_name(format!("new-{name}"));
        sample(&other);
        fs::rename(other, &path).unwrap();
        let replacement = FileIdentity::of_path(&path).unwrap();
        select(&mut d, &path);
        blocked(&mut d, doc);
        if name.ends_with(".md") {
            d.send_markdown(
                doc,
                markdown::Message::FileLoaded(
                    0,
                    path.clone(),
                    Ok(("# A different file".into(), replacement.clone())),
                ),
            );
            blocked(&mut d, doc);
        }
        assert!(d.prev.snapshot_tab(d.prev.tab(doc).unwrap()).is_none());
        d.send(Message::External(External::OpenPaths(vec![path.clone()])));
        assert!(d.run_until(LIMIT, |d| {
            d.prev.open_batches.is_empty()
                && d.prev.tab_showing(&path).is_some_and(|id| {
                    id != doc
                        && d.prev
                            .snapshot_tab(d.prev.tab(id).unwrap())
                            .is_some_and(|tab| tab.files[tab.current].identity == replacement)
                })
        }));
        let fresh = d.prev.tab_showing(&path).unwrap();
        assert_eq!(
            d.prev.tab(fresh).unwrap().content.share_path(false),
            Some(path.as_path())
        );
        d.send(Message::Strip(window, tabs::StripMessage::Select(doc)));
        blocked(&mut d, doc);
        d.send(Message::Perform(window, Action::CloseWindow));
        assert!(d.run_until(LIMIT, |d| d.prev.tab(doc).is_none()));
        assert!(d.prev.tab(fresh).is_some());
        replacement.require_at(&path).unwrap();
    }
}

#[test]
fn verified_restore_neighbor_isolation_and_early_close() {
    // 1. Rejected neighbor does not disable the verified picture.
    let (_root, mut d, path, window, doc) = sleeping("picture.png");
    let neighbor = path.with_file_name("neighbor.svg");
    sample(&neighbor);
    let ready = d.prev.session.sleeping.get_mut(&doc).unwrap();
    ready.tab.files.push(Reference {
        identity: FileIdentity::of_path(&neighbor).unwrap(),
        path: neighbor.clone(),
    });
    ready.kinds.push(FileKind::Svg);
    let other = path.with_file_name("new.svg");
    sample(&other);
    fs::rename(other, &neighbor).unwrap();
    select(&mut d, &path);
    assert!(d.run_until(LIMIT, |d| d.prev.session.photos.is_empty()));
    assert!(d.prev.menu_state().trash);
    d.send(Message::Image(doc, image_window::Message::Select(1)));
    assert_eq!(d.images(window).unwrap().current_path(), neighbor);
    blocked(&mut d, doc);
    d.send(Message::Image(doc, image_window::Message::Select(0)));
    assert_eq!(d.images(window).unwrap().current_path(), path);
    assert!(d.prev.menu_state().trash && d.prev.drop_offer(doc).is_some());

    // 2. File commands wait for verified restore reply across all formats.
    for name in ["paper.pdf", "notes.md", "picture.png", "drawing.svg"] {
        let (_root, mut d, path, window, doc) = sleeping(name);
        assert!(d.prev.tab(doc).unwrap().content.share_path(false).is_none());
        d.send(Message::Strip(window, tabs::StripMessage::Select(doc)));
        assert!(d.prev.session.opening.contains_key(&doc));
        blocked(&mut d, doc);
        loaded(&mut d);
        let menu = d.prev.menu_state();
        assert!(menu.trash && menu.rename && menu.reveal, "{name}");
        assert_eq!(
            d.prev.tab(doc).unwrap().content.share_path(false),
            Some(path.as_path())
        );
        d.send(Message::External(External::Menu(Action::MoveToTrash)));
        assert_eq!(d.prev.trash_questions.len(), 1);
    }

    // 3. Closing before verification never resurrects a tab or loses its reference.
    let (_root, mut d, path, window, doc) = sleeping("notes.md");
    d.send(Message::Strip(window, tabs::StripMessage::Select(doc)));
    assert!(d.prev.session.opening.contains_key(&doc));
    d.send(Message::Perform(window, Action::CloseWindow));
    assert!(d.prev.tab(doc).is_none());
    d.send_markdown(
        doc,
        markdown::Message::Loaded(Ok(("late".into(), FileIdentity::of_path(&path).unwrap()))),
    );
    assert!(d.prev.tab(doc).is_none());
    d.send(reopen(window));
    loaded(&mut d);
    let fresh = d.prev.tab_showing(&path).unwrap();
    assert!(fresh != doc && d.prev.markdown_mut(fresh).unwrap().session_file().is_some());
}

fn reduced_group(asleep: bool) -> (tempfile::TempDir, Driver, PathBuf, PathBuf, PathBuf) {
    let root = crate::app::test_folder();
    let first = root.path().canonicalize().unwrap().join("one.svg");
    let second = first.with_file_name("two.svg");
    let files = [&first, &second]
        .into_iter()
        .map(|p| {
            sample(p);
            Reference {
                identity: FileIdentity::of_path(p).unwrap(),
                path: p.clone(),
            }
        })
        .collect();
    let mut setup = Driver::new();
    let store = enable(&mut setup, root.path());
    let mut tabs = vec![saved::Tab {
        view: View::Photos {
            zoomed: None,
            listed_only: false,
        },
        files,
        current: 0,
    }];
    if asleep {
        tabs.push(tab_for(&first.with_file_name("front.md")));
    }
    setup
        .prev
        .session
        .store
        .finish(vec![saved::Window {
            frame: None,
            active: tabs.len() - 1,
            tabs,
        }])
        .unwrap();
    assert!(!fs::read_to_string(&store).unwrap().contains("listed_only"));
    let replacement = first.with_file_name("other.svg");
    sample(&replacement);
    fs::rename(replacement, &second).unwrap();
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    (root, d, store, first, second)
}

fn check_group(d: &mut Driver, first: &Path, second: &Path) {
    let window = owner(d, first);
    let doc = d.prev.doc(window);
    let listing = vec![
        (first.to_owned(), Source::Svg),
        (second.to_owned(), Source::Svg),
    ];
    d.send_image(
        doc,
        image_window::Message::FolderDiscovered(1, Some(listing)),
    );
    let images = d.images(window).unwrap();
    assert_eq!(images.paths().collect::<Vec<_>>(), [first]);
    assert!(images.current_file_available());
}

#[test]
fn reduced_photo_groups_stay_restricted_across_discovery_quit_sleep_and_reopen() {
    // 1. Rejected sibling cannot return via discovery or subsequent quits; Finder open still works.
    let (_root, mut d, store, first, second) = reduced_group(false);
    check_group(&mut d, &first, &second);
    for _ in 0..2 {
        let window = owner(&mut d, &first);
        quit(&mut d, window);
        let saved = fs::read_to_string(&store).unwrap();
        assert!(saved.contains("one.svg") && !saved.contains("two.svg"));
        d = launch(&store, vec![]);
        loaded(&mut d);
        check_group(&mut d, &first, &second);
    }
    d.send(Message::External(External::OpenPaths(vec![second.clone()])));
    let replacement = FileIdentity::of_path(&second).unwrap();
    assert!(d.run_until(LIMIT, |d| {
        d.prev
            .tab_showing(&second)
            .and_then(|doc| d.prev.snapshot_tab(d.prev.tab(doc)?))
            .is_some_and(|tab| tab.files[tab.current].identity == replacement)
    }));

    // 2. Sleeping reduced group remembers restriction before first view.
    let (_root, mut d, store, first, second) = reduced_group(true);
    let window = owner(&mut d, &first);
    assert!(
        d.prev
            .session
            .sleeping
            .contains_key(&d.prev.tab_showing(&first).unwrap())
    );
    quit(&mut d, window);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    select(&mut d, &first);
    check_group(&mut d, &first, &second);

    // 3. Reduced group stays restricted after Reopen Closed Tab.
    let (_root, mut d, _, first, second) = reduced_group(false);
    let front = first.with_file_name("another.pdf");
    sample(&front);
    let other = d.open(&front);
    let window = owner(&mut d, &first);
    d.send(Message::WindowFocused(window));
    d.send(Message::Perform(window, Action::CloseWindow));
    assert!(d.run_until(LIMIT, |d| d.prev.tab_showing(&first).is_none()));
    d.send(Message::WindowFocused(other));
    d.send(reopen(other));
    loaded(&mut d);
    check_group(&mut d, &first, &second);

    // 4. Ordinary single photo still browses its folder after relaunch.
    let dir = crate::app::test_folder();
    let (first, second) = (dir.path().join("one.svg"), dir.path().join("two.svg"));
    sample(&first);
    let mut d = Driver::new();
    let store = enable(&mut d, dir.path());
    d.send(Message::External(External::OpenPaths(vec![first.clone()])));
    assert!(d.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty()
            && d.prev.tab_showing(&first).is_some()
            && d.prev.session.photos.is_empty()
    }));
    let w = owner(&mut d, &first);
    quit(&mut d, w);
    sample(&second);
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &first);
    assert!(d.run_until(LIMIT, |d| {
        d.images(window).is_some_and(|i| i.folder_browsing())
    }));
    assert_eq!(
        d.images(window).unwrap().paths().collect::<Vec<_>>(),
        [&first, &second]
    );
}

#[test]
fn partial_session_failures_only_restrict_same_folder_photo_replacements() {
    for (rejected_rel, can_browse) in [
        ("missing.pdf", true),
        ("other/submission.png", true),
        ("submission.png", false),
    ] {
        let root = crate::app::test_folder();
        let base = root.path().canonicalize().unwrap();
        let (first, next, rejected) = (
            base.join("one.svg"),
            base.join("two.svg"),
            base.join(rejected_rel),
        );
        fs::create_dir_all(rejected.parent().unwrap()).unwrap();
        let windows = [&first, &rejected]
            .into_iter()
            .map(|p| saved::Window {
                frame: None,
                active: 0,
                tabs: vec![tab_for(p)],
            })
            .collect();
        let mut setup = Driver::new();
        let store = enable(&mut setup, &base);
        setup.prev.session.store.finish(windows).unwrap();
        sample(&next);
        fs::rename(&rejected, base.join("previous-version")).unwrap();
        if !rejected_rel.ends_with("missing.pdf") {
            sample(&rejected);
        }
        for turn in 0..2 {
            let mut d = launch(&store, vec![]);
            loaded(&mut d);
            let window = owner(&mut d, &first);
            assert_eq!(
                d.images(window).unwrap().folder_discovery_requested(),
                can_browse,
                "{rejected_rel} launch {turn}"
            );
            if can_browse {
                assert!(d.run_until(LIMIT, |d| {
                    d.images(window).is_some_and(|i| i.folder_browsing())
                }));
                assert_eq!(
                    d.images(window).unwrap().paths().collect::<Vec<_>>(),
                    [&first, &next]
                );
            } else {
                check_group(&mut d, &first, &rejected);
            }
            assert!(d.prev.tab_showing(&rejected).is_none());
            quit(&mut d, window);
            assert!(
                !fs::read_to_string(&store)
                    .unwrap()
                    .contains(rejected.file_name().unwrap().to_str().unwrap())
            );
        }
    }
}

#[test]
fn another_photo_of_a_sleeping_tab_is_refused_for_split_view() {
    let root = crate::app::test_folder();
    let folder = root.path().canonicalize().unwrap();
    let [shown, other, front] =
        ["shown.png", "other.png", "front.pdf"].map(|name| folder.join(name));
    let mut photos = tab_for(&shown);
    photos.files.extend(tab_for(&other).files);
    let mut setup = Driver::new();
    let store = enable(&mut setup, root.path());
    let tabs = vec![photos, tab_for(&front)];
    let group = saved::Window {
        frame: None,
        active: 1,
        tabs,
    };
    setup.prev.session.store.finish(vec![group]).unwrap();
    let mut d = launch(&store, vec![]);
    loaded(&mut d);
    let window = owner(&mut d, &front);
    let asleep = d.prev.tab_showing(&shown).unwrap();
    assert!(d.prev.session.sleeping.contains_key(&asleep));

    assert!(d.run_until(LIMIT, |d| d.pdf(window).unwrap().viewer().is_some()));
    let owner = d.prev.doc(window);
    let split = d.prev.show_split(owner, None).expect("room for two panes");
    d.add(split);
    assert!(d.prev.windows[&window].choosing().is_some());
    let choose = |d: &mut Driver, path: &PathBuf| {
        let ticket = d.prev.windows[&window].choosing().unwrap().ticket;
        let files = paired::Choice::Files(Ok(vec![path.clone()]));
        d.send(Message::Choose(ticket, files));
    };
    choose(&mut d, &other);
    let notice = |d: &Driver| d.prev.windows[&window].active_tab().notice.clone();
    let paired = |d: &Driver| d.prev.windows[&window].pair().is_some();
    assert!(d.run_until(LIMIT, |d| notice(d).is_some() || paired(d)));
    assert!(!paired(&d), "another photo filled the pane");
    assert!(notice(&d).unwrap().contains("belongs to an open group"));
    assert!(d.prev.session.sleeping.contains_key(&asleep));

    choose(&mut d, &shown);
    assert!(d.run_until(LIMIT, |d| paired(d)));
    assert!(d.run_until(LIMIT, |d| d.prev.session.opening.is_empty()));
    let images = d.prev.images_mut(asleep).unwrap();
    assert_eq!(images.current_path(), shown);
}
