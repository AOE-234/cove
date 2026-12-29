//! One PDF, three views, two windows and a Start row with a cached picture.
use super::*;
use crate::app::property_tests::random::Rng;
use prev::pdf::history::PageChange;
use prev::pdf::window::Message as P;
use prev_pdf::engine::Bitmap;
use prev_pdf::geometry::Size;
use prev_store::bookmarks::{Bookmark, BookmarkStore};

fn pdf(d: &Driver, doc: DocId) -> &PdfWindow {
    let Content::Document(document) = &d.prev.tab(doc).unwrap().content else {
        panic!()
    };
    document.pdf.as_deref().unwrap()
}

fn cache_picture(d: &mut Driver, path: &Path) {
    let id = window::Id::unique();
    let tab = d.prev.new_tab(Content::Start(start::Start {
        viewport: 704.,
        ..Default::default()
    }));
    d.prev
        .windows
        .insert(id, Window::new(tab, iced::Size::new(640., 900.)));
    d.prev.settings.show_recent_previews = true;
    let key = start::preview::Key::now(path).unwrap();
    d.prev.recent_files = vec![start::RecentFile {
        preview: Some(key.clone()),
        ..start::RecentFile::at(path.to_owned())
    }];
    render_picture(d, &key);
}

fn render_picture(d: &mut Driver, key: &start::preview::Key) {
    let picture = start::preview::thumbnail(&key.path).expect("first page");
    d.prev.previews.insert(key.clone(), Some(picture));
    assert_eq!(
        d.prev.pictures().of(&d.prev.recent_files[0]).unwrap().0,
        key
    );
}

#[test]
fn start_preview_and_dirty_badge_follow_duplicate_tab_saves_and_closes() {
    let (_dir, path) = form_in_folder();
    let mut d = Driver::new();
    cache_picture(&mut d, &path);
    let old = d.prev.recent_files[0].preview.clone();
    let w = d.open(&path);
    let b = drag(&mut d, w, &path, true);
    d.edit(w, note("New feedback"));
    d.send(Message::Strip(w, tabs::StripMessage::Close(b)));
    assert!(d.run_until(LIMIT, |d| d.prev.tab(b).is_none()));
    assert!(d.prev.pictures().of(&d.prev.recent_files[0]).is_none());
    d.close_and_wait(w, LIMIT);
    assert_eq!(notes_on_disk(&path), ["New feedback"]);
    let now = start::preview::Key::now(&path);
    assert_ne!(old, now);
    if let Some((shown, _)) = d.prev.pictures().of(&d.prev.recent_files[0]) {
        assert_eq!(Some(shown), now.as_ref());
    }

    // In-progress typing marks sibling dirty without blocking sibling close.
    let (_dir, path) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    click_field(&mut d, w, "name");
    d.send_pdf(b, P::Edit(EditMessage::FieldInput("91".into())));
    assert_eq!(d.prev.tab_badge(a, b), tabs::Badge::Dirty);
    d.send(Message::Strip(w, tabs::StripMessage::Close(a)));
    assert!(d.run_until(LIMIT, |d| d.prev.tab(a).is_none()));
    d.quit_and_wait(w, LIMIT);
    check_grade_with_qpdf(&path, Some("91"));
}

#[derive(Clone, Debug)]
struct Page {
    id: usize,
    turned: bool,
    notes: Vec<String>,
}

impl Page {
    fn color(&self) -> [u8; 4] {
        [55 + self.id as u8 * 45, 80, 105, 255]
    }
    fn size(&self) -> Size {
        let w = 240. + self.id as f32 * 20.;
        if self.turned {
            Size::new(160., w)
        } else {
            Size::new(w, 160.)
        }
    }
}

fn packet(path: &Path, pages: &[Page]) {
    let mut document = prev_pdf::PictureDocument::new();
    for page in pages {
        let size = page.size();
        document
            .add(
                &Bitmap {
                    width: 1,
                    height: 1,
                    pixels: page.color().to_vec(),
                },
                size,
                Rect::new(0., 0., size.width, size.height),
            )
            .unwrap();
    }
    std::fs::write(path, document.finish().unwrap()).unwrap();
}

fn make_pages(count: usize) -> Vec<Page> {
    (0..count)
        .map(|id| Page {
            id,
            turned: false,
            notes: vec![],
        })
        .collect()
}

fn check_disk(path: &Path, pages: &[Page], marks: &[Bookmark]) {
    let disk = MupdfEngine.open(path).unwrap();
    assert_eq!(disk.page_count().unwrap(), pages.len());
    for (i, page) in pages.iter().enumerate() {
        assert_eq!(disk.page_size(i).unwrap(), page.size());
        let notes: Vec<_> = disk
            .annotations(i)
            .unwrap()
            .into_iter()
            .map(|n| n.contents)
            .collect();
        assert_eq!(notes, page.notes);
    }
    let store = BookmarkStore::load_from(&prev_store::bookmarks::default_path().unwrap());
    assert_eq!(store.get(path), marks);
}

fn check_views(d: &mut Driver, docs: &[DocId], pages: &[Page], marks: &[Bookmark], dirty: bool) {
    assert!(d.run_until(LIMIT, |d| docs.iter().all(|&doc| {
        let v = viewer(d, doc);
        !v.has_edits_in_flight() && (0..v.page_count()).all(|i| v.previews.contains_key(&i))
    })));
    assert!(d.prev.pictures().of(&d.prev.recent_files[0]).is_none());
    let mut reply = viewer(d, docs[0]).handle.all_annotations();
    let mut actual = None;
    assert!(d.run_until(LIMIT, |_| {
        actual = reply.try_recv().unwrap();
        actual.is_some()
    }));
    let notes: Vec<_> = actual
        .unwrap()
        .unwrap()
        .into_iter()
        .flat_map(|(i, notes)| notes.into_iter().map(move |n| (i, n.contents)))
        .collect();
    let expected: Vec<_> = pages
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.notes.iter().cloned().map(move |t| (i, t)))
        .collect();
    assert_eq!(notes, expected, "worker page assignments");
    for &doc in docs {
        let window = d.prev.locate(doc).unwrap().0;
        let active = d.prev.doc(window);
        let badge = if dirty && doc != active {
            tabs::Badge::Dirty
        } else {
            tabs::Badge::None
        };
        assert_eq!(d.prev.tab_badge(doc, active), badge);
        assert_eq!(
            d.prev.save_state(doc),
            if dirty {
                SaveState::Owed
            } else {
                SaveState::Saved
            }
        );
        assert_eq!(&*pdf(d, doc).bookmarks(), marks);
        let v = viewer(d, doc);
        assert_eq!(
            (v.page_count(), v.previews.len()),
            (pages.len(), pages.len())
        );
        for (i, page) in pages.iter().enumerate() {
            assert_eq!(v.info.page_sizes[i], page.size());
            let iced::widget::image::Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = &v.previews[&i]
            else {
                panic!()
            };
            let mid = ((height / 2 * width + width / 2) * 4) as usize;
            assert_eq!(
                (&pixels[mid..mid + 4], width < height),
                (&page.color()[..], page.turned)
            );
        }
    }
}

#[test]
fn property_two_windows_agree_after_each_shared_pdf_step() {
    let _file = crate::app::place_tests::bookmark_file_lock();
    for seed in [291, 0x0C07_E291] {
        let mut rng = Rng::new(seed);
        let dir = crate::app::test_folder();
        let path = dir.path().join("packet.pdf");
        let mut pages = make_pages(4);
        packet(&path, &pages);
        let mut d = Driver::timed(5000);
        cache_picture(&mut d, &path);
        let first = d.open(&path);
        let a = d.prev.doc(first);
        let b = drag(&mut d, first, &path, true);
        let c = drag(&mut d, first, &path, true);
        let moved = d.prev.move_tab(c, tab_move::Destination::NewWindow(None));
        d.add(moved);
        assert_ne!(d.prev.locate(c).unwrap().0, first);
        let docs = [a, b, c];
        for doc in docs {
            d.send_pdf(doc, P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)));
        }
        let (mut undo, mut redo, mut marked, mut dirty) =
            (Vec::new(), Vec::new(), [false; 4], false);
        check_views(&mut d, &docs, &pages, &[], false);
        for step in 0..32 {
            let doc = docs[rng.usize(3)];
            let w = d.prev.locate(doc).unwrap().0;
            d.send(Message::Strip(w, tabs::StripMessage::Select(doc)));
            assert_eq!(d.prev.doc(w), doc);
            let mut i = rng.usize(pages.len());
            let mut op = [0, 1, 2, 5, 6, 7, 6, 4, 3]
                .get(step)
                .copied()
                .unwrap_or_else(|| rng.usize(8));
            if step <= 2 {
                i = if step == 2 { 3 } else { 0 };
            }
            if (op == 2 || op == 1) && pages.len() == 1
                || op == 6 && undo.is_empty()
                || op == 7 && redo.is_empty()
            {
                op = 4;
            }
            if (1..=4).contains(&op) {
                undo.push(pages.clone());
                redo.clear();
                dirty = true;
            }
            match op {
                0 => {
                    let id = pages[i].id;
                    d.send(Message::Pdf(doc, P::ToggleBookmark(i)));
                    marked[id] = !marked[id];
                    if marked[id] {
                        d.send(Message::Pdf(doc, P::RenameBookmark(i)));
                        d.send_pdf(doc, P::BookmarkTitleChanged(format!("Sheet {id}")));
                        d.send(Message::Pdf(doc, P::SaveBookmarkTitle));
                    }
                }
                1 => {
                    let to = if i == pages.len() - 1 { 0 } else { pages.len() };
                    d.edit(
                        w,
                        AgentEdit::MovePages {
                            moving: vec![i],
                            to,
                        },
                    );
                    let p = pages.remove(i);
                    pages.insert(to.min(pages.len()), p);
                }
                2 => {
                    d.edit(
                        w,
                        AgentEdit::Pages(PageChange::Removed {
                            pages: vec![i],
                            removed: None,
                        }),
                    );
                    pages.remove(i);
                }
                3 => {
                    d.edit(
                        w,
                        AgentEdit::Pages(PageChange::Rotated {
                            pages: vec![i],
                            quarter_turns: 1,
                        }),
                    );
                    pages[i].turned = !pages[i].turned;
                }
                4 => {
                    let text = format!("Note {step}");
                    let AgentEdit::Add { annotation, .. } = note(&text) else {
                        unreachable!()
                    };
                    d.edit(
                        w,
                        AgentEdit::Add {
                            page: i,
                            annotation,
                        },
                    );
                    pages[i].notes.push(text);
                }
                5 => {
                    d.save_now(w);
                    assert!(d.run_until(LIMIT, |d| {
                        docs.iter()
                            .all(|id| d.prev.save_state(*id) == SaveState::Saved)
                    }));
                    dirty = false;
                }
                _ => {
                    let (from, to, cmd) = if op == 6 {
                        (&mut undo, &mut redo, EditMessage::Undo)
                    } else {
                        (&mut redo, &mut undo, EditMessage::Redo)
                    };
                    d.send(Message::Pdf(doc, P::Edit(cmd)));
                    to.push(pages);
                    pages = from.pop().unwrap();
                    dirty = true;
                }
            }
            let marks: Vec<_> = pages
                .iter()
                .enumerate()
                .filter(|(_, p)| marked[p.id])
                .map(|(page, p)| Bookmark {
                    page,
                    title: format!("Sheet {}", p.id),
                })
                .collect();
            check_views(&mut d, &docs, &pages, &marks, dirty);
            if !dirty {
                check_disk(&path, &pages, &marks);
            }
        }
        let second = d.prev.locate(c).unwrap().0;
        let final_marks = pdf(&d, a).bookmarks().to_vec();
        d.close_and_wait(first, LIMIT);
        assert!(d.prev.pictures().of(&d.prev.recent_files[0]).is_none());
        d.close_and_wait(second, LIMIT);
        check_disk(&path, &pages, &final_marks);
        let key = start::preview::Key::now(&path).unwrap();
        if let Some((shown, _)) = d.prev.pictures().of(&d.prev.recent_files[0]) {
            assert_eq!(shown, &key);
        }
        let _ = d.prev.update(Message::StartRechecked(
            d.prev.start_generation,
            d.prev.start_windows(),
            vec![(path.clone(), Some(key.clone()))],
        ));
        assert!(d.prev.previews.running().iter().any(|(k, _)| k == &key));
        render_picture(&mut d, &key);
        let (_, picture) = d.prev.pictures().of(&d.prev.recent_files[0]).unwrap();
        assert_eq!(picture.pages as usize, pages.len());
        let iced::widget::image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } = &picture.handle
        else {
            panic!()
        };
        let mid = ((height / 2 * width + width / 2) * 4) as usize;
        assert_eq!(
            (&pixels[mid..mid + 4], width < height),
            (&pages[0].color()[..], pages[0].turned)
        );
    }
}

#[test]
fn failed_and_delayed_page_move_saves_preserve_exact_disk_bookmark_order() {
    let _file = crate::app::place_tests::bookmark_file_lock();
    // 1. Failed page-move save over an external replacement keeps original bookmark on disk.
    let dir = crate::app::test_folder();
    let path = dir.path().join("move.pdf");
    let pages = make_pages(2);
    packet(&path, &pages);
    let (mut d, w) = Driver::new().with_file(&path);
    let doc = d.prev.doc(w);
    d.send(Message::Pdf(doc, P::ToggleBookmark(0)));
    d.edit(
        w,
        AgentEdit::MovePages {
            moving: vec![0],
            to: 2,
        },
    );
    assert!(d.run_until(LIMIT, |d| !viewer(d, doc).has_edits_in_flight()));
    assert_eq!(pdf(&d, doc).bookmarks()[0].page, 1);
    let replacement = dir.path().join("incoming.pdf");
    packet(&replacement, &pages);
    std::fs::rename(replacement, &path).unwrap();
    d.save_now(w);
    assert!(d.run_until(LIMIT, |d| d.prev.save_state(doc) == SaveState::Failed));
    assert_eq!(pdf(&d, doc).bookmarks()[0].page, 1);
    check_disk(
        &path,
        &pages,
        &[Bookmark {
            page: 0,
            title: String::new(),
        }],
    );

    // 2. Delayed save reply publishes only the bookmark order that actually reached disk.
    let dir = crate::app::test_folder();
    let path = dir.path().join("two-orders.pdf");
    let mut pages = make_pages(3);
    packet(&path, &pages);
    let (mut d, w) = Driver::timed(5000).with_file(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    let mark = |page| Bookmark {
        page,
        title: "Named".into(),
    };
    d.send(Message::Pdf(b, P::ToggleBookmark(0)));
    d.send(Message::Pdf(b, P::RenameBookmark(0)));
    d.send_pdf(b, P::BookmarkTitleChanged("Named".into()));
    d.send(Message::Pdf(b, P::SaveBookmarkTitle));
    d.edit(
        w,
        AgentEdit::MovePages {
            moving: vec![0],
            to: 3,
        },
    );
    assert!(d.run_until(LIMIT, |d| !viewer(d, b).has_edits_in_flight()));
    pages.rotate_left(1);
    let mut stream = iced_runtime::task::into_stream(d.prev.shortcut(b, Action::Save)).unwrap();
    let mut delayed = None;
    assert!(d.run_until(LIMIT, |_| {
        while let Some(Some(action)) = stream.next().now_or_never() {
            if let Run::Output(message @ Message::Pdf(_, P::Saved(_, _, Ok(())))) = action {
                delayed = Some(message);
                return true;
            }
        }
        false
    }));
    d.send(Message::Strip(w, tabs::StripMessage::Select(a)));
    d.edit(
        w,
        AgentEdit::MovePages {
            moving: vec![2],
            to: 1,
        },
    );
    assert!(d.run_until(LIMIT, |d| !viewer(d, a).has_edits_in_flight()));
    d.send(delayed.unwrap());
    check_disk(&path, &pages, &[mark(2)]);
    for doc in [a, b] {
        assert_eq!(
            (&*pdf(&d, doc).bookmarks(), d.prev.save_state(doc)),
            (&[mark(1)][..], SaveState::Owed)
        );
    }
    d.quit_and_wait(w, LIMIT);
    pages.swap(1, 2);
    check_disk(&path, &pages, &[mark(1)]);
}

/// Two lists that both know the open PDFs, one of them only in a second
/// window. The other list is chosen in Settings while all are open.
#[test]
fn bookmarks_only_in_the_other_list_stay_when_one_is_added_after_the_switch() {
    let _file = crate::app::place_tests::bookmark_file_lock();
    let dir = crate::app::test_folder();
    let [path, neighbor] = ["graded.pdf", "neighbor.pdf"].map(|name| dir.path().join(name));
    packet(&path, &make_pages(5));
    packet(&neighbor, &make_pages(5));
    let first = prev_store::bookmarks::default_path().unwrap();
    let place = dir.path().join("lists");
    std::fs::create_dir(&place).unwrap();
    let second = place.join(first.file_name().unwrap());
    let mark = |page, title: &str| Bookmark {
        page,
        title: title.into(),
    };
    let write = |list: &Path, title: &str, page| {
        let mut store = BookmarkStore::default();
        store.replace(&path, &[mark(page, title)]);
        store.replace(&neighbor, &[mark(page, title)]);
        store.save_to(list).unwrap();
    };
    write(&first, "First list", 1);
    write(&second, "Second list", 2);
    let before = std::fs::read(&first).unwrap();

    let mut d = Driver::new();
    let w = d.open(&path);
    let a = d.prev.doc(w);
    let b = drag(&mut d, w, &path, true);
    let other = d.open(&neighbor);
    let c = d.prev.doc(other);
    assert_eq!(*pdf(&d, c).bookmarks(), [mark(1, "First list")]);
    d.send(Message::StorageChosen(Storage::Bookmarks, Ok(Some(place))));
    assert_eq!(prev_store::bookmarks::default_path().unwrap(), second);
    for doc in [a, b, c] {
        assert_eq!(*pdf(&d, doc).bookmarks(), [mark(2, "Second list")]);
    }
    for doc in [b, c] {
        d.send(Message::Pdf(doc, P::ToggleBookmark(4)));
    }
    let store = BookmarkStore::read_for_update(&second).unwrap();
    for file in [&path, &neighbor] {
        let pages: Vec<_> = store.get(file).iter().map(|b| b.page).collect();
        assert_eq!(pages, [2, 4]);
        assert_eq!(store.get(file)[0], mark(2, "Second list"));
    }
    assert_eq!(*pdf(&d, a).bookmarks(), *store.get(&path));
    assert_eq!(std::fs::read(&first).unwrap(), before);
}
