use super::*;
use crate::shortcuts::Action;
use crate::ui::reading::actions::PageAction;

fn add(window: &mut PdfWindow, page: usize, id: &str, kind: Kind) {
    let annotation = Annotation::new(id, kind, Rect::new(0., 0., 24., 24.));
    let add = AgentEdit::Add { page, annotation };
    let task = window.update(Message::Edit(EditMessage::Agent(Box::new(add))));
    deliver(window, task);
}

fn answer(window: &mut PdfWindow, task: Task<Message>) -> Task<Message> {
    let answers = super::super::tests::all_outputs(task);
    assert!(!answers.is_empty(), "nothing left to wait for");
    Task::batch(answers.into_iter().map(|message| window.update(message)))
}

fn finish_color(window: &mut PdfWindow, mut task: Task<Message>) {
    while window.pending_note_colors > 0 {
        task = answer(window, task);
    }
    deliver(window, task);
}

#[test]
fn a_late_note_color_never_lands_on_another_page() {
    let (_dir, path, mut a) = open(&WIDTHS);
    add(&mut a, 3, "late", Kind::Note);
    save(&mut a);
    let read = |page| MupdfEngine.open(&path).unwrap().annotations(page).unwrap();
    assert_ne!(read(3)[0].style.color, Some(Rgb::BLACK));
    a.viewer_mut().unwrap().markup.remove(&3);
    let late = a.update(Message::SetNoteColor(3, "late".into(), Rgb::BLACK));
    assert_eq!(a.pending_note_colors, 1);
    let moved = a.viewer_mut().unwrap().move_pages(&[3], 0);
    let moved = a.viewer_task(moved);
    deliver(&mut a, moved);
    finish_color(&mut a, late);
    assert_eq!(a.pending_note_colors, 0);
    assert_eq!(a.notice(), None);
    save(&mut a);
    assert_eq!(read(0)[0].style.color, Some(Rgb::BLACK));
    assert!(read(3).is_empty());
}

#[test]
fn a_note_color_waits_for_a_page_change_or_rename_and_is_then_saved() {
    for change in ["turn", "move", "rename"] {
        let (_dir, path, mut a) = open(&WIDTHS);
        add(&mut a, 3, "late", Kind::Note);
        save(&mut a);
        a.viewer_mut().unwrap().markup.remove(&3);
        let late = a.update(Message::SetNoteColor(3, "late".into(), Rgb::BLACK));
        let answers = super::super::tests::all_outputs(late);
        let viewer = a.viewer_mut().unwrap();
        let running = match change {
            "turn" => viewer.rotate_pages_at(1, Some(3)),
            "move" => viewer.move_pages(&[3], 0),
            _ => Task::none(),
        };
        let running = a.viewer_task(running);
        if change == "rename" {
            let mut name = RenameController::named("pages.pdf");
            name.transition(RenamePhase::Renaming {
                target: path.clone(),
            });
            a.name_popover = Some(name);
        }
        let waiting: Vec<_> = answers.into_iter().map(|m| a.update(m)).collect();
        assert_eq!(a.pending_note_colors, 1, "{change}");
        assert_eq!(a.save_state(), SaveState::Saving, "{change}");
        a.name_popover = None;
        deliver(&mut a, running);
        finish_color(&mut a, Task::batch(waiting));
        assert_eq!(a.pending_note_colors, 0, "{change}");
        save(&mut a);
        let page = if change == "move" { 0 } else { 3 };
        let notes = MupdfEngine.open(&path).unwrap().annotations(page).unwrap();
        assert_eq!(notes[0].style.color, Some(Rgb::BLACK), "{change}");
    }
}

#[test]
fn a_covered_page_ignores_commands_until_the_sheet_is_answered() {
    type Cover = (&'static str, fn(&mut PdfWindow));
    let covers: [Cover; 5] = [
        ("export", |w| {
            let _ = w.update(Message::PageAction(PageAction::Export));
            assert!(w.export_dialog.is_some());
        }),
        ("signature", |w| {
            let _ = w.update(Message::NewSignature);
            assert!(w.signature_dialog.is_some());
        }),
        ("unsaved", PdfWindow::ask_unsaved),
        ("rename", |w| {
            let _ = w.open_name_popover_with_text("pages");
        }),
        ("favorite", |w| {
            let _ = w.update(Message::Customize(Customize::Open));
            let _ = w.update(Message::Favorite(FavoriteEvent::New));
            w.customizing = None;
            assert!(w.markup_customizing.is_some());
        }),
    ];
    for (name, cover) in covers {
        let (_dir, _path, mut a) = open(&WIDTHS);
        add(&mut a, 0, "grade", Kind::Note);
        cover(&mut a);
        let sent = a.viewer().unwrap().edits_sent();
        for action in [
            Action::RotateRight,
            Action::Undo,
            Action::Page(PageAction::Delete),
        ] {
            assert!(a.shortcut(action).is_some(), "{name}");
        }
        if name != "rename" {
            assert!(a.shortcut(Action::LastPage).is_some());
        }
        assert!(a.shortcut(Action::CloseWindow).is_none(), "{name}");
        let viewer = a.viewer().unwrap();
        assert_eq!((viewer.edits_sent(), viewer.current), (sent, 0), "{name}");
        assert!(!viewer.page_change_pending(), "{name}");
        let _ = a.shortcut(Action::Escape);
        assert!(!a.sheet_open() && !a.is_customizing(), "{name}");
        let _ = a.shortcut(Action::LastPage);
        assert_eq!(a.viewer().unwrap().current, 4, "{name}");
    }
}

#[test]
fn escape_answers_a_failed_insert_like_its_button() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    a.insert_failed = true;
    a.ask_unsaved();
    assert_eq!(a.save_state(), SaveState::Failed);
    let _ = a.shortcut(Action::Escape);
    assert!(!a.unsaved_prompt);
    assert_eq!(a.save_state(), SaveState::Saved);
}

#[test]
fn a_second_tab_also_forgets_versions_left_at_an_earlier_name() {
    let (dir, _path, mut a) = open(&WIDTHS);
    let earlier = dir.path().join("earlier.pdf");
    a.unrelocated_version_paths.push(earlier.clone());
    let (b, _) = a.duplicate_tab().unwrap();
    assert_eq!(b.unrelocated_version_paths, [earlier]);
}

#[test]
fn a_reopened_pdf_offers_to_apply_its_saved_redaction_marks() {
    let (_dir, path, mut a) = open(&WIDTHS);
    add(&mut a, 3, "hide", Kind::Redact);
    save(&mut a);
    let (mut again, opening) = PdfWindow::open(path);
    assert!(!again.can_apply_redactions());
    deliver(&mut again, opening);
    assert!(again.notes.is_empty() && again.can_apply_redactions());

    let (_dir, _path, mut plain) = open(&WIDTHS);
    let count = plain.update(Message::PageAction(PageAction::Redact));
    let _ = answer(&mut plain, count);
    assert!(!plain.can_apply_redactions());
}

#[test]
fn a_locked_version_hides_every_view_of_the_unlocked_one() {
    let (_dir, path, mut a) = open(&WIDTHS);
    add(&mut a, 0, "grade", Kind::Note);
    let _ = a.update(Message::ToggleSplitView);
    let _ = a.update(Message::ShowSidebar(Some(Sidebar::Notes)));
    let notes = a.load_notes();
    let _ = answer(&mut a, notes);
    a.note_color_strip = Some((0, "grade".into()));
    save(&mut a);
    assert!(a.split_viewer.is_some() && !a.notes.is_empty());
    let at = a.viewer().unwrap().live_place();
    let (handle, opened) = DocumentHandle::open(engine(), path);
    block_on(opened).unwrap().unwrap();
    let place = LiveReloadPlace {
        at,
        reverted: true,
        file: None,
    };
    a.live_reload_pending = Some((a.live_reload_generation, handle, place));
    let _ = a.finish_live_reload(a.live_reload_generation, Ok(Opened::NeedsPassword));
    assert!(matches!(a.state, State::Locked { .. }));
    assert!(a.split_viewer.is_none() && a.notes.is_empty());
    assert!(a.note_color_strip.is_none() && a.context.is_none());
}

#[test]
fn a_shorter_file_drops_the_bookmarks_it_has_no_pages_for() {
    let (dir, path, mut a) = open(&WIDTHS);
    for page in [1, 4] {
        let title = String::new();
        let rows = &mut a.bookmarks.borrow_mut().rows;
        rows.push(Bookmark { page, title });
    }
    let (_other, short, _) = open(&WIDTHS[..2]);
    let next = dir.path().join("next.pdf");
    std::fs::copy(short, &next).unwrap();
    std::fs::rename(next, &path).unwrap();
    let reload = a.update(Message::FileChangedOnDisk);
    let _ = answer(&mut a, reload);
    assert_eq!(a.viewer().unwrap().page_count(), 2);
    let pages: Vec<_> = a.bookmarks().iter().map(|b| b.page).collect();
    assert_eq!(pages, [1]);
}

#[test]
fn a_click_never_takes_hold_of_a_mark_on_a_page_not_shown() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    add(&mut a, 0, "corner", Kind::Square);
    let viewer = a.viewer_mut().unwrap();
    let _ = viewer.update(PdfMessage::SetMode(ViewMode::SinglePage));
    let _ = viewer.update(PdfMessage::NextPage);
    assert_eq!(viewer.current, 1);
    viewer.edit.selected = Some((0, "corner".into()));
    assert!(viewer.selected_annotation().is_some());
    let (x, y) = viewer.layout.to_document(1, Point::new(150., 20.)).unwrap();
    let _ = viewer.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    assert!(!viewer.shaping_mark());
    assert_eq!(viewer.edit.selected, None);
}

/// A mark under the pointer knows its page by number only. Were the pages
/// turned or moved now, letting go would put it on another student's page.
#[test]
fn pages_stay_put_while_a_mark_is_dragged() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    let v = a.viewer_mut().unwrap();
    v.edit.tool = Tool::Draw;
    let at = |v: &crate::pdf::viewer::PdfViewer, x, y| {
        v.layout.to_document(0, Point::new(x, y)).unwrap()
    };
    let (x, y) = at(v, 60., 60.);
    let _ = v.update(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    let (x, y) = at(v, 90., 80.);
    let _ = v.update(PdfMessage::Drag { x, y });
    assert!(v.dragging_mark());
    sync(&mut a, &mut b);
    for view in [&mut a, &mut b] {
        let moved = view.viewer_mut().unwrap().move_pages(&[0], 5);
        let moved = view.viewer_task(moved);
        deliver(view, moved);
        assert!(!view.viewer().unwrap().page_change_pending());
        assert_eq!(shown(view), WIDTHS);
        assert!(view.notice().is_some());
    }
    let done = a.viewer_update(PdfMessage::Release { x, y });
    deliver(&mut a, done);
    save(&mut a);
    assert_eq!(on_disk(&path), WIDTHS);
    let marks = |page| MupdfEngine.open(&path).unwrap().annotations(page).unwrap();
    assert_eq!(marks(0).len(), 1);
    assert!((1..5).all(|page| marks(page).is_empty()));

    // Let go, the pages move again.
    let moved = a.viewer_mut().unwrap().move_pages(&[0], 5);
    let moved = a.viewer_task(moved);
    deliver(&mut a, moved);
    assert_eq!(shown(&a), [210, 220, 230, 240, 200]);
}

/// Keys pressed while a page change is on its way name the page as it was.
#[test]
fn keys_wait_for_a_page_change() {
    for change in [
        EditMessage::Delete,
        EditMessage::Style(crate::pdf::viewer::editing::StyleChange::Color(Some(
            Rgb::BLACK,
        ))),
    ] {
        let (_dir, path, mut a) = open(&WIDTHS);
        for page in [0, 1] {
            add(&mut a, page, &format!("grade {page}"), Kind::Square);
        }
        let v = a.viewer_mut().unwrap();
        v.edit.selected = Some((0, "grade 0".into()));
        let color = v.annotation(0, "grade 0").unwrap().style.color;
        let moving = v.move_pages(&[0], 5);
        let moving = a.viewer_task(moving);
        let sent = a.viewer().unwrap().edits_sent();
        let _ = a.update(Message::Edit(change));
        assert_eq!(a.viewer().unwrap().edits_sent(), sent);
        deliver(&mut a, moving);
        save(&mut a);
        let marks = |page| MupdfEngine.open(&path).unwrap().annotations(page).unwrap();
        assert_eq!(marks(0)[0].id, "grade 1");
        assert_eq!(
            (marks(4)[0].id.as_str(), marks(4)[0].style.color),
            ("grade 0", color)
        );
    }
}

/// Keys typed into a folder's name or the page number are not commands for
/// the document behind them.
#[test]
fn typing_a_folder_name_or_a_page_number_never_changes_the_pages() {
    let begin: [fn(&mut PdfWindow); 2] = [
        |w| {
            let _ = w.update(Message::ShowSidebar(Some(Sidebar::Notes)));
            let _ = w.update(Message::NewNoteFolder);
            assert!(w.editing_note_folder.is_some());
        },
        |w| {
            let _ = w.shortcut(Action::GoToPage);
            assert!(w.page_input.is_some());
        },
    ];
    for begin in begin {
        let (_dir, _path, mut a) = open(&WIDTHS);
        add(&mut a, 0, "grade", Kind::Note);
        begin(&mut a);
        let sent = a.viewer().unwrap().edits_sent();
        for action in [
            Action::Undo,
            Action::Redo,
            Action::RotateLeft,
            Action::RotateRight,
            Action::Paste,
            Action::InsertBlankPage,
            Action::Page(PageAction::Delete),
            Action::ToggleBookmark,
        ] {
            assert!(a.shortcut(action).is_some(), "{action:?}");
        }
        let viewer = a.viewer().unwrap();
        assert_eq!(viewer.edits_sent(), sent);
        assert!(!viewer.page_change_pending() && a.bookmarks.borrow().rows.is_empty());
        assert!(a.editing_note_folder.is_some() || a.page_input.is_some());
        // The document answers them again once the name is done.
        a.editing_note_folder = None;
        a.page_input = None;
        let _ = a.shortcut(Action::RotateRight);
        assert!(a.viewer().unwrap().page_change_pending());
    }
}
