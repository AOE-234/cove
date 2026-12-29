//! Files copied in Finder and pasted with ⌘V, on the test's own pasteboard:
//! what each choice does, read again from disk.
use super::*;
use crate::app::WindowPick as Pick;
use prev::paste::copy_test_files;
use prev_store::settings::OpenSeveral::{SeparateWindows, SplitView, Tabs};

/// ⌘V with `files` copied, up to the menu.
fn menu(d: &mut Driver, id: window::Id, files: &[&Path]) {
    copy_test_files(files);
    let task = d.prev.shortcut(d.prev.doc(id), Action::Paste);
    d.add(task);
    assert!(d.run_until(LIMIT, |d| d.prev.windows[&id].menu.is_some()));
}

fn pick(d: &mut Driver, id: window::Id, files: &[&Path], pick: Pick) {
    menu(d, id, files);
    d.send(Message::WindowMenu(id, Some(pick)));
    assert!(d.prev.windows[&id].menu.is_none());
}

fn said(d: &mut Driver, id: window::Id, why: &str) -> bool {
    d.run_until(LIMIT, |d| {
        let tab = d.prev.windows[&id].active_tab();
        tab.notice.as_deref() == Some(why) || d.pdf(id).is_some_and(|p| p.notice() == Some(why))
    })
}

/// Saves and waits for the file: a save puts a new one in its place.
fn saved(d: &mut Driver, id: window::Id) {
    d.save_now(id);
    let doc = d.prev.doc(id);
    let state = prev::saving::SaveState::Saved;
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == state));
}

fn png(path: &Path, width: u32, height: u32) {
    let red = ::image::Rgba([200, 20, 20, 255]);
    ::image::RgbaImage::from_pixel(width, height, red)
        .save(path)
        .unwrap();
}

/// Same name, two folders: Omar's essay goes into Blue's, in one Undo step,
/// and only there, also when Omar's comes to the front before it is read.
#[test]
fn a_pasted_pdf_goes_into_the_pdf_that_was_in_front() {
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, blue_path) = essay(&mut d, dir.path(), "Blue");
    let (omar, omar_path) = essay(&mut d, dir.path(), "Omar");
    saved(&mut d, omar);
    let before = std::fs::read(&omar_path).unwrap();

    // Its answer comes once another tab is in front: no menu, no change.
    let notes = dir.path().join("Notes.md");
    std::fs::write(&notes, "# Notes\n").unwrap();
    let front = d.prev.doc(blue);
    copy_test_files(&[&omar_path]);
    let late = d.prev.shortcut(front, Action::Paste);
    let open = d.prev.open_from(vec![notes], OpenFrom::Strip(blue));
    d.add(open);
    assert!(d.run_until(LIMIT, |d| d.tabs(blue).len() == 2));
    d.add(late);
    d.run_for(Duration::from_millis(200));
    assert!(d.prev.windows.values().all(|w| w.menu.is_none()));
    let back = d.prev.select(blue, front);
    d.add(back);

    pick(&mut d, blue, &[&omar_path], Pick::AddPages);
    d.send(Message::WindowFocused(omar));
    assert!(has_pages(&mut d, blue, 2 * PAGES));
    for (action, count) in [(Action::Undo, PAGES), (Action::Redo, 2 * PAGES)] {
        let task = d.prev.shortcut(front, action);
        d.add(task);
        assert!(has_pages(&mut d, blue, count));
    }
    assert_eq!(d.viewer(omar).page_count(), PAGES);
    d.close_and_wait(omar, LIMIT);
    d.close_and_wait(blue, LIMIT);
    let pages: [&[&str]; 4] = [&["Blue"], &[], &["Omar"], &[]];
    assert_eq!(on_disk(&blue_path), pages);
    assert_eq!(std::fs::read(&omar_path).unwrap(), before);
}

#[test]
fn a_pdf_can_be_added_to_itself_and_several_files_go_in_together() {
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, path) = essay(&mut d, dir.path(), "Blue");
    saved(&mut d, blue);
    pick(&mut d, blue, &[&path], Pick::AddPages);
    assert!(has_pages(&mut d, blue, 2 * PAGES));
    let leaf = dir.path().join("Leaf.png");
    png(&leaf, 40, 20);
    let (other, omar) = essay(&mut d, dir.path(), "Omar");
    saved(&mut d, other);
    pick(&mut d, blue, &[&omar, &leaf], Pick::AddPages);
    assert!(has_pages(&mut d, blue, 3 * PAGES + 1));
    let task = d.prev.shortcut(d.prev.doc(blue), Action::Undo);
    d.add(task);
    assert!(has_pages(&mut d, blue, 2 * PAGES), "one step");
    d.close_and_wait(blue, LIMIT);
    let twice: [&[&str]; 4] = [&["Blue"], &[], &["Blue"], &[]];
    assert_eq!(on_disk(&path), twice);
}

/// ⌘V and Return puts a picture file where ⌘V alone used to, and on that
/// page even when another one shows by the time the picture is read.
#[test]
fn a_pasted_picture_lands_where_it_did_before_there_was_a_menu() {
    let rects = |path: &Path| -> Vec<Vec<Rect>> {
        let file = MupdfEngine.open(path).unwrap();
        (0..PAGES)
            .map(|page| {
                let marks = file.annotations(page).unwrap();
                let stamps = marks.into_iter().filter(|m| m.kind == Kind::Stamp);
                stamps.map(|m| m.rect).collect()
            })
            .collect()
    };
    for size in [(40, 20), (900, 1200)] {
        let mut placed = Vec::new();
        for by_menu in [false, true] {
            let dir = test_folder();
            let mut d = Driver::timed(15);
            let (blue, path) = essay(&mut d, dir.path(), "Blue");
            let picture = dir.path().join("Leaf.png");
            png(&picture, size.0, size.1);
            if by_menu {
                pick(&mut d, blue, &[&picture], Pick::Paste);
                let next = d.prev.shortcut(d.prev.doc(blue), Action::LastPage);
                d.add(next);
            } else {
                let bytes = std::fs::read(&picture).unwrap();
                let image = prev::paste::decode(&bytes, prev_image::ImageFormat::Png).unwrap();
                paste(&mut d, blue, Clip::Image(image));
            }
            assert!(d.run_until(LIMIT, |d| d.pdf(blue).unwrap().undo_state().undo.is_some()));
            d.close_and_wait(blue, LIMIT);
            placed.push(rects(&path));
        }
        assert_eq!(placed[0], placed[1], "{size:?}");
        assert_eq!((placed[0][0].len(), placed[0][1].len()), (1, 0), "{size:?}");
    }
}

#[test]
fn a_picture_file_is_pasted_on_the_photo_in_front() {
    let dir = test_folder();
    let (photo, leaf) = (dir.path().join("Lab.png"), dir.path().join("Leaf.png"));
    ::image::RgbaImage::from_pixel(300, 200, ::image::Rgba([255; 4]))
        .save(&photo)
        .unwrap();
    png(&leaf, 60, 40);
    let before = std::fs::read(&photo).unwrap();
    for marked in [false, true] {
        let (mut d, id) = Driver::new().with_file(&photo);
        assert!(d.run_until(LIMIT, |d| {
            d.images(id)
                .is_some_and(|i| i.save_state() == prev::saving::SaveState::Saved)
        }));
        if marked {
            d.open_photo_markup(id, None, LIMIT);
        }
        menu(&mut d, id, &[&leaf]);
        assert_eq!(
            d.images(id).unwrap().is_marking_up(),
            marked,
            "no change yet"
        );
        d.send(Message::WindowMenu(id, Some(Pick::Paste)));
        assert!(d.run_until(LIMIT, |d| {
            let undo = d.images(id).unwrap().undo_state().undo;
            undo.is_some() && d.images(id).unwrap().is_marking_up()
        }));
        let copy = dir.path().join(format!("Copy {marked}.png"));
        d.export_photo_png(id, &copy);
        assert!(d.run_until(LIMIT, |_| copy.exists()));
        let exported = ::image::open(&copy).unwrap().to_rgba8();
        let red = exported.pixels().filter(|p| p.0[0] > 150 && p.0[1] < 90);
        assert!(red.count() > 500, "{marked}");
        assert_eq!(std::fs::read(&photo).unwrap(), before);
    }
}

/// A file that changed place, went, was replaced or locked while the menu
/// was up changes nothing, and a message says why. Pages on their way in
/// hold the next ones back as they do for a drop.
#[test]
fn a_file_that_is_no_longer_the_one_copied_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let gone = prev::fl!("rename-missing");
    let locked = std::io::Error::from_raw_os_error(13).to_string();
    let locked = prev::fl!("app-cannot-read", error = locked);
    for (what, why) in [("moved", &gone), ("replaced", &gone), ("locked", &locked)] {
        for choice in [Pick::AddPages, Pick::Paste] {
            let dir = test_folder();
            let mut d = Driver::timed(15);
            let (blue, path) = essay(&mut d, dir.path(), "Blue");
            let (leaf, other) = (dir.path().join("Leaf.png"), dir.path().join("Other.png"));
            png(&leaf, 40, 20);
            png(&other, 60, 40);
            menu(&mut d, blue, &[&leaf]);
            match what {
                "moved" => std::fs::rename(&leaf, dir.path().join("Moved.png")).unwrap(),
                "replaced" => std::fs::rename(&other, &leaf).unwrap(),
                _ => {
                    let closed = std::fs::Permissions::from_mode(0o000);
                    std::fs::set_permissions(&leaf, closed).unwrap();
                }
            }
            d.send(Message::WindowMenu(blue, Some(choice)));
            assert!(said(&mut d, blue, why), "{what} {choice:?}");
            assert_eq!(d.viewer(blue).page_count(), PAGES);
            d.close_and_wait(blue, LIMIT);
            assert_eq!(on_disk(&path), [["Blue"].as_slice(), &[]], "{what}");
        }
    }
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, _) = essay(&mut d, dir.path(), "Blue");
    let (_, omar) = essay(&mut d, dir.path(), "Omar");
    menu(&mut d, blue, &[&omar]);
    let release = d.block_pdf_worker(blue, LIMIT);
    d.page_action(d.prev.doc(blue), PageAction::InsertBlank);
    assert!(d.viewer(blue).page_change_pending());
    d.send(Message::WindowMenu(blue, Some(Pick::AddPages)));
    assert!(said(&mut d, blue, &prev::fl!("pages-insert-busy")));
    release();
    assert!(has_pages(&mut d, blue, PAGES + 1));
}

/// Opening leaves the document in front as it was, in every format.
#[test]
fn pasted_files_open_in_tabs_windows_and_split_view() {
    let dir = test_folder();
    let (note, photo) = (dir.path().join("Rubric.md"), dir.path().join("Lab.png"));
    std::fs::write(&note, "# Rubric\n").unwrap();
    png(&photo, 300, 200);
    let form = dir.path().join("Form.pdf");
    blank_packet(&form, PAGES);
    let copied: Vec<_> = ["Blue", "Omar"]
        .iter()
        .map(|student| {
            let path = dir.path().join(student).join("essay.pdf");
            std::fs::create_dir(path.parent().unwrap()).unwrap();
            blank_packet(&path, PAGES);
            path
        })
        .collect();
    let both = [copied[0].as_path(), &copied[1]];
    let opened = |d: &mut Driver, files: &[&Path]| {
        assert!(d.run_until(LIMIT, |d| {
            files.iter().all(|path| d.prev.tab_showing(path).is_some())
        }));
    };
    for front in [&form, &photo, &note] {
        let kept = std::fs::read(front).unwrap();
        let open = |d: &mut Driver| {
            if front == &note {
                return d.open_markdown(front, LIMIT).0;
            }
            d.open(front)
        };
        let mut d = Driver::new();
        let id = open(&mut d);
        pick(&mut d, id, &both[..1], Pick::OpenSeveral(Tabs));
        opened(&mut d, &both[..1]);
        assert_eq!((d.tabs(id).len(), d.prev.windows.len()), (2, 1));

        let mut d = Driver::new();
        let id = open(&mut d);
        pick(&mut d, id, &both, Pick::OpenSeveral(Tabs));
        opened(&mut d, &both);
        assert_eq!((d.tabs(id).len(), d.prev.windows.len()), (3, 1));

        let mut d = Driver::new();
        let id = open(&mut d);
        pick(&mut d, id, &both[..1], Pick::NewWindow);
        opened(&mut d, &both[..1]);
        assert_eq!((d.tabs(id).len(), d.prev.windows.len()), (1, 2));

        let mut d = Driver::new();
        let id = open(&mut d);
        pick(&mut d, id, &both, Pick::OpenSeveral(SeparateWindows));
        opened(&mut d, &both);
        assert_eq!((d.tabs(id).len(), d.prev.windows.len()), (1, 3));

        let mut d = Driver::new();
        let id = open(&mut d);
        pick(&mut d, id, &both, Pick::Combine);
        assert!(d.run_until(LIMIT, |d| {
            let sheet = d.prev.combine_dialog.as_ref();
            sheet.is_some_and(|sheet| sheet.valid_count() == 2)
        }));
        assert_eq!(d.prev.combine_dialog.as_ref().unwrap().all_paths(), both);
        assert_eq!(std::fs::read(front).unwrap(), kept);
    }

    // On Start they take its place, as its own Open Both does.
    for (how, files, count) in [
        (Pick::Open, &both[..1], 1),
        (Pick::OpenSeveral(Tabs), &both[..], 1),
        (Pick::OpenSeveral(SplitView), &both[..], 1),
        (Pick::OpenSeveral(SeparateWindows), &both[..], 2),
    ] {
        let mut d = Driver::new();
        let start = d.prev.open_paths(Vec::new());
        d.add(start);
        let id = *d.prev.windows.keys().next().unwrap();
        pick(&mut d, id, files, how);
        opened(&mut d, files);
        let documents = d.prev.windows.values().filter(|w| {
            let front = &w.active_tab().content;
            matches!(front, Content::Document(_))
        });
        assert_eq!(documents.count(), count, "{how:?}");
    }
}

#[test]
fn a_locked_pdf_adds_nothing_and_an_open_one_keeps_all_its_marks() {
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, path) = essay(&mut d, dir.path(), "Blue");
    let (omar, omar_path) = essay(&mut d, dir.path(), "Omar");
    saved(&mut d, omar);
    let locked = dir.path().join("Locked.pdf");
    let sealed = protect_pdf(&std::fs::read(&omar_path).unwrap(), "secret");
    std::fs::write(&locked, sealed).unwrap();
    pick(&mut d, blue, &[&locked, &omar_path], Pick::AddPages);
    assert!(d.run_until(LIMIT, |d| {
        let notice = d.pdf(blue).unwrap().notice();
        notice.is_some_and(|text| text.contains("Locked.pdf is password-protected"))
    }));
    assert_eq!(d.viewer(blue).page_count(), PAGES);
    // Until this is read and dismissed, closing asks about it, as after a drop.
    d.send_pdf(d.prev.doc(blue), P::DismissNotice);

    // A second view of the same file, as the tab row gives a dropped one.
    d.edit(omar, note("94"));
    pick(&mut d, blue, &[&omar_path], Pick::OpenSeveral(Tabs));
    assert!(d.run_until(LIMIT, |d| {
        let front = d.pdf(blue);
        front.is_some_and(|pdf| pdf.path() == omar_path && pdf.viewer().is_some())
    }));
    d.edit(blue, note("Well done"));
    for id in d.prev.windows.keys().copied().collect::<Vec<_>>() {
        d.close_and_wait(id, LIMIT);
    }
    assert_eq!(on_disk(&path), [["Blue"].as_slice(), &[]]);
    assert_eq!(
        on_disk(&omar_path),
        [["Omar", "94", "Well done"].as_slice(), &[]]
    );
}

/// The menu alone holds nothing back. Once Paste or Add is chosen, a close
/// waits for the file, and a reason for not taking it keeps the window open.
#[test]
fn closing_waits_for_what_was_chosen_and_not_for_the_menu() {
    for (choice, gone) in [
        (None, false),
        (Some(Pick::Paste), false),
        (Some(Pick::AddPages), false),
        (Some(Pick::Paste), true),
        (Some(Pick::AddPages), true),
    ] {
        let dir = test_folder();
        // The app's own pause before an autosave. With a very short one, a save
        // can begin just as the window goes, and the window comes back.
        let mut d = Driver::new();
        let (blue, path) = essay(&mut d, dir.path(), "Blue");
        saved(&mut d, blue);
        let leaf = dir.path().join("Leaf.png");
        png(&leaf, 40, 20);
        menu(&mut d, blue, &[&leaf]);
        let doc = d.prev.doc(blue);
        assert_eq!(d.prev.save_state(doc), prev::saving::SaveState::Saved);
        if gone {
            std::fs::remove_file(&leaf).unwrap();
        }
        if let Some(choice) = choice {
            let task = (d.prev).update(Message::WindowMenu(blue, Some(choice)));
            let saving = prev::saving::SaveState::Saving;
            assert_eq!(d.prev.save_state(doc), saving, "{choice:?}");
            d.add(task);
        }
        d.send(Message::CloseRequested(blue));
        if gone {
            assert!(said(&mut d, blue, &prev::fl!("rename-missing")));
            assert!(d.prev.closing.is_empty() && d.prev.windows.contains_key(&blue));
            continue;
        }
        assert!(
            d.run_until(LIMIT, |d| d.prev.windows.is_empty()),
            "{choice:?}"
        );
        let file = MupdfEngine.open(&path).unwrap();
        let marks = file.annotations(0).unwrap();
        let stamps = marks.iter().filter(|m| m.kind == Kind::Stamp).count();
        let expected = match choice {
            None => (PAGES, 0),
            Some(Pick::AddPages) => (PAGES + 1, 0),
            _ => (PAGES, 1),
        };
        assert_eq!((on_disk(&path).len(), stamps), expected, "{choice:?}");
    }
}

/// The page the menu opened over is gone, or its number means another one.
#[test]
fn a_picture_is_not_pasted_once_the_pages_have_changed() {
    for before_choosing in [true, false] {
        let dir = test_folder();
        let mut d = Driver::timed(15);
        let (blue, path) = essay(&mut d, dir.path(), "Blue");
        let leaf = dir.path().join("Leaf.png");
        png(&leaf, 40, 20);
        menu(&mut d, blue, &[&leaf]);
        let doc = d.prev.doc(blue);
        let choose = Message::WindowMenu(blue, Some(Pick::Paste));
        let late = (!before_choosing).then(|| d.prev.update(choose.clone()));
        d.page_action(doc, PageAction::Delete);
        assert!(has_pages(&mut d, blue, PAGES - 1));
        match late {
            Some(late) => d.add(late),
            None => d.send(choose),
        }
        assert!(
            said(&mut d, blue, &prev::fl!("pdf-paste-refused")),
            "{before_choosing}"
        );
        d.close_and_wait(blue, LIMIT);
        assert_eq!(on_disk(&path), [[] as [&str; 0]], "{before_choosing}");
        assert!(
            MupdfEngine
                .open(&path)
                .unwrap()
                .annotations(0)
                .unwrap()
                .is_empty()
        );
    }
}

/// A list made in another window stays, and the copied files join it.
#[test]
fn copied_files_join_a_combine_list_that_is_open() {
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, first) = essay(&mut d, dir.path(), "Blue");
    let (omar, second) = essay(&mut d, dir.path(), "Omar");
    let list = |d: &Driver| {
        let sheet = d.prev.combine_dialog.as_ref();
        sheet.map(|sheet| (sheet.window, sheet.all_paths()))
    };
    let open = d.prev.open_combine_dialog(blue);
    d.add(open);
    let one = (Some(blue), vec![first.clone()]);
    assert!(d.run_until(LIMIT, |d| list(d).as_ref() == Some(&one)));
    let third = dir.path().join("Rubric.pdf");
    blank_packet(&third, PAGES);
    pick(&mut d, omar, &[&second, &third], Pick::Combine);
    let all = (Some(blue), vec![first, second, third]);
    assert!(d.run_until(LIMIT, |d| list(d).as_ref() == Some(&all)));
}
