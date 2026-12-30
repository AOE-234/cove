use super::*;
use crate::shortcuts::Action;
use crate::ui::reading::actions::PageAction;

pub(super) fn add(window: &mut PdfWindow, page: usize, id: &str, kind: Kind) {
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
fn a_note_that_cannot_be_read_gets_its_own_color_back_with_a_notice() {
    let (_dir, path, mut a) = open(&WIDTHS);
    add(&mut a, 3, "late", Kind::Note);
    save(&mut a);
    a.sidebar = Some(Sidebar::Notes);
    let notes = a.load_notes();
    deliver_until(&mut a, notes, |a| !a.notes.is_empty());
    let card = |a: &PdfWindow| {
        let (_, notes) = a.notes.iter().find(|(page, _)| *page == 3).unwrap();
        notes[0].style.color
    };
    let own = card(&a);
    a.viewer_mut().unwrap().markup.remove(&3);
    let late = a.update(Message::SetNoteColor(3, "late".into(), Rgb::BLACK));
    assert_eq!(card(&a), Some(Rgb::BLACK));
    let unread = |message| match message {
        Message::NoteColorReady {
            id, color, ticket, ..
        } => Message::NoteColorReady {
            id,
            color,
            ticket,
            annotation: None,
        },
        other => other,
    };
    let answers = super::super::tests::all_outputs(late).into_iter();
    let next: Vec<_> = answers.map(|message| a.update(unread(message))).collect();
    deliver_until(&mut a, Task::batch(next), |a| card(a) == own);
    assert_eq!(a.pending_note_colors, 0);
    let failed = crate::fl!("markup-note-color-failed");
    assert_eq!(a.notice(), Some(failed.as_str()));
    save(&mut a);
    let notes = MupdfEngine.open(&path).unwrap().annotations(3).unwrap();
    assert_eq!(notes[0].style.color, own);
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
        let _ = a.toggle_bookmark(page);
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
fn moving_pages_never_drops_bookmarks_that_could_not_be_read_at_opening() {
    if !super::super::save_tests::alone() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let store = bookmarks::default_path().unwrap();
    let mode = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&store, mode).unwrap();
    };
    for (readable_again, expected) in [(true, vec![0]), (false, vec![3])] {
        let (_dir, _path, mut a) = open(&WIDTHS);
        let _ = a.toggle_bookmark(3);
        *a.bookmarks.borrow_mut() = Default::default();
        mode(if readable_again { 0o644 } else { 0 });
        let moved = a.viewer_mut().unwrap().move_pages(&[3], 0);
        let moved = a.viewer_task(moved);
        deliver(&mut a, moved);
        save(&mut a);
        mode(0o644);
        let all = BookmarkStore::read_for_update(&store).unwrap();
        let pages: Vec<_> = all.get(&a.path).iter().map(|b| b.page).collect();
        assert_eq!(pages, expected);
    }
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

#[test]
fn edits_made_before_redacting_are_saved_first() {
    let (_dir, path, _) = open(&WIDTHS[..2]);
    let page = |entries: &str| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] {entries} >>").into_bytes()
    };
    let picture = b"q 20 0 0 20 100 100 cm BI /W 1 /H 1 /BPC 8 ID x EI Q";
    let file = assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(""),
        page("/Contents 5 0 R /Resources << >>"),
        stream_object("", picture),
    ]);
    std::fs::write(&path, file).unwrap();
    let (mut a, opening) = PdfWindow::open(path.clone());
    deliver(&mut a, opening);
    add(&mut a, 0, "grade", Kind::Note);
    for page in [0, 1] {
        add(&mut a, page, &format!("hide {page}"), Kind::Redact);
    }
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    let apply = a.apply_redactions();
    deliver(&mut a, apply);
    let half = crate::fl!("pdf-half-redacted");
    let saved = std::fs::read(&path).unwrap();
    let doc = MupdfEngine.open(&path).unwrap();
    let marks = doc.annotations(0).unwrap();
    assert!(marks.iter().any(|mark| mark.id == "grade"));
    assert!(marks.iter().any(|mark| mark.id == "hide 0"));

    let late = Message::Saved(a.save_generation, 0, Err("late".into()));
    let _ = a.update(late);
    sync(&mut a, &mut b);
    let (mut c, ready) = b.duplicate_tab().unwrap();
    deliver(&mut c, ready);
    for tab in [&mut a, &mut b, &mut c] {
        save(tab);
        assert_eq!(tab.save_state(), SaveState::Saved);
        assert_eq!(tab.shown_notice(), Some(half.as_str()));
        assert!(!tab.save_failed && !tab.can_revert());
        assert!(tab.export_document().1.is_none());
        tab.sidebar = Some(Sidebar::Thumbnails);
        let _ = tab.update(Message::ThumbnailPressed(0));
        for x in [50., 20.] {
            let _ = tab.update(Message::ThumbnailsViewportMoved(iced::Point::new(x, 80.)));
        }
        assert!(tab.is_dragged(0));
        assert!(iced_runtime::task::into_stream(tab.drag_pages_out()).is_none());
        assert_eq!(tab.shown_notice(), Some(half.as_str()));
    }
    assert_eq!(std::fs::read(&path).unwrap(), saved);
}

#[test]
fn a_redaction_waiting_for_another_tabs_save_goes_on_once_it_is_done() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    add(&mut a, 0, "hide", Kind::Redact);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    let saving = a.write(a.save_generation, false);
    sync(&mut b, &mut a);
    let waiting = b.apply_redactions();
    deliver(&mut b, waiting);
    assert!(!b.viewer().unwrap().page_change_pending());
    deliver(&mut a, saving);
    let saved: Vec<_> = a.take_tab_changes().into_iter().collect();
    let going_on = b.sync_tab_changes(&saved);
    deliver(&mut b, going_on);
    assert!(
        MupdfEngine
            .open(&path)
            .unwrap()
            .annotations(0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_half_redacted_pdf_asks_nothing_about_unsaved_work() {
    let (_dir, _path, mut a) = open(&WIDTHS[..1]);
    a.unsaved_prompt = true;
    a.show_half_redacted();
    assert!(!a.unsaved_prompt);
}

#[test]
fn an_edit_made_while_redacting_waits_for_the_save_asks_again() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    add(&mut a, 0, "hide", Kind::Redact);
    let waiting = a.apply_redactions();
    let task = a.update(Message::Edit(EditMessage::Agent(Box::new(
        AgentEdit::Add {
            page: 0,
            annotation: Annotation::new("late", Kind::Note, Rect::new(0., 0., 24., 24.)),
        },
    ))));
    deliver(&mut a, Task::batch([waiting, task]));
    assert!(a.redact_confirm.is_some() || a.redact_confirm_pending.is_some());
    save(&mut a);
    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert_eq!(marks.len(), 2);
}

#[test]
fn a_reloaded_pdf_owes_its_first_edit_whatever_was_saved_before() {
    let (_dir, path, mut a) = open(&WIDTHS);
    for n in 0..5 {
        add(&mut a, 0, &format!("grade {n}"), Kind::Note);
    }
    save(&mut a);
    let (generation, covered) = (a.save_generation, a.viewer().unwrap().edits_sent());
    let other = std::fs::read(open(&WIDTHS[..2]).1).unwrap();
    std::fs::write(&path, other).unwrap();
    let reload = a.handle_file_changed_on_disk();
    let shown = answer(&mut a, reload);
    deliver(&mut a, shown);
    assert_eq!(a.viewer().unwrap().page_count(), 2);
    assert_eq!(a.save_state(), SaveState::Saved);

    let annotation = Annotation::new("late", Kind::Note, Rect::new(0., 0., 24., 24.));
    let edit = AgentEdit::Add {
        page: 0,
        annotation,
    };
    let held = a.update(Message::Edit(EditMessage::Agent(Box::new(edit))));
    for reply in ["none", "a save of the document before"] {
        assert!(a.has_unsaved_in_flight_edits(), "after {reply}");
        assert_eq!(a.save_state(), SaveState::Owed, "after {reply}");
        assert!(a.file_gap().is_some() && !a.share_status().permits(true));
        let _ = a.update(Message::Saved(generation, covered, Ok(())));
    }
    deliver(&mut a, held);
    save(&mut a);
    let marks = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
    assert!(marks.iter().any(|mark| mark.id == "late"));
}

#[test]
fn pages_a_pdf_would_not_insert_are_not_taken() {
    let (_other, dragged, _) = open(&[230]);
    let (_dir, _path, mut a) = open(&WIDTHS);
    let viewer = a.viewer_mut().unwrap();
    let change = crate::pdf::history::Change::Figures {
        before: Default::default(),
        after: Default::default(),
    };
    let entry = viewer.edit.history.record(change);
    viewer.checking_figure(entry);
    let (_, taken) = drop_pages(&mut a, std::fs::read(dragged).unwrap(), Drag::Move, 0);
    assert!(!taken && a.notice().is_some_and(|n| n.contains("sharpening")));
    assert_eq!(shown(&a), WIDTHS);
}

/// One name written on two pages: a redaction covers the first place, and the
/// second is being typed in from another tab meanwhile.
#[test]
fn words_typed_while_redactions_are_applied_do_not_bring_the_answer_back() {
    let widget = |page: u32| {
        format!("<< /Type /Annot /Subtype /Widget /P {page} 0 R /F 4 /Parent 5 0 R /Rect [40 200 180 220] >>")
            .into_bytes()
    };
    let page = |widget: u32| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> /Annots [{widget} 0 R] >>")
            .into_bytes()
    };
    let (dir, _, _) = open(&WIDTHS[..1]);
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, assemble_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DA (/Helv 12 Tf 0 g) >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(6),
        page(7),
        b"<< /FT /Tx /T (name) /V (Kidney) /Kids [6 0 R 7 0 R] >>".to_vec(),
        widget(3),
        widget(4),
    ])).unwrap();
    let (mut a, opening) = PdfWindow::open(path.clone());
    deliver(&mut a, opening);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    let mark = Annotation::new("redact", Kind::Redact, Rect::new(20., 60., 200., 120.));
    let add = AgentEdit::Add {
        page: 0,
        annotation: mark,
    };
    let add = a.update(Message::Edit(EditMessage::Agent(Box::new(add))));
    deliver(&mut a, add);
    save(&mut a);
    sync(&mut a, &mut b);

    let markup = b.viewer().unwrap().handle.markup(1);
    let field = flatten(block_on(markup)).unwrap().fields.remove(0);
    assert_eq!(field.value, "Kidney");
    let applied = a.viewer_mut().unwrap().apply_redactions();
    let applied = a.viewer_task(applied);
    b.viewer_mut().unwrap().focus_field(1, field);
    let _ = b.update(Message::Edit(EditMessage::FieldInput("Kidneys".into())));
    deliver(&mut a, applied);
    sync(&mut a, &mut b);
    assert!(!b.viewer().unwrap().undo_state().available(false));
    assert!(b.notice().is_some());
    save(&mut b);
    let saved = MupdfEngine
        .open(&path)
        .unwrap()
        .marks_and_fields(1)
        .unwrap();
    assert_eq!(saved.1[0].value, "");
}

/// A name asked for on two pages, one of them being redacted: the answer in
/// the other could come back if it was opened and left meanwhile.
#[test]
fn no_form_field_opens_while_the_pages_change() {
    let (dir, _, _) = open(&WIDTHS[..1]);
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let (mut a, opening) = PdfWindow::open(path);
    deliver(&mut a, opening);
    let markup = a.viewer().unwrap().handle.markup(0);
    let fields = flatten(block_on(markup)).unwrap().fields;
    let field = fields.into_iter().find(|f| f.name == "name").unwrap();
    add(&mut a, 0, "mark", Kind::Redact);
    let applied = a.viewer_mut().unwrap().apply_redactions();
    let applied = a.viewer_task(applied);
    assert!(a.viewer().unwrap().page_change_pending());
    a.viewer_mut().unwrap().focus_field(0, field.clone());
    let _ = a.update(Message::Edit(EditMessage::FieldInput("Mary".into())));
    assert!(a.viewer().unwrap().edit.field.is_none());
    assert!(a.notice().is_some());
    deliver(&mut a, applied);
    a.viewer_mut().unwrap().focus_field(0, field);
    assert!(a.viewer().unwrap().edit.field.is_some());
}

/// Saves as long as anything is owed, as the app does before it closes a tab.
fn close(window: &mut PdfWindow) {
    for _ in 0..5 {
        if window.save_state() == crate::saving::SaveState::Saved {
            return;
        }
        save(window);
        if window.save_state() == crate::saving::SaveState::Failed {
            return;
        }
    }
    panic!("the window never finished writing");
}

/// The words stand in their box again, so Close asks, and are saved once a
/// PDF can hold them. The grade beside them is saved all the same.
#[test]
fn words_a_pdf_refuses_at_closing_are_not_gone() {
    use crate::saving::SaveState;
    use iced::widget::text_editor::{Action, Edit};
    let typed = |text: &str| {
        let paste = Action::Edit(Edit::Paste(std::sync::Arc::new(text.to_owned())));
        Message::Edit(EditMessage::TextAction(paste))
    };
    for note in [true, false] {
        let (_dir, path, mut a) = open(&WIDTHS);
        add(&mut a, 0, "grade", Kind::Square);
        let point = Point::new(60., 60.);
        let _ = a.update(Message::Edit(EditMessage::CreateContextText {
            page: 0,
            point,
            note,
        }));
        let _ = a.update(typed("9\u{0}2"));
        for _ in 0..2 {
            close(&mut a);
            assert_eq!(a.save_state(), SaveState::Failed, "note {note}");
            let open = a.viewer().unwrap().edit.text.as_ref().unwrap();
            assert_eq!(open.content.text().trim_end(), "9\u{0}2");
            assert_eq!(notes_on_disk(&path), [""]);
        }
        let _ = a.update(Message::Edit(EditMessage::TextAction(Action::SelectAll)));
        let _ = a.update(typed("92"));
        assert_eq!(a.save_state(), SaveState::Owed);
        close(&mut a);
        assert_eq!(a.save_state(), SaveState::Saved);
        assert_eq!(notes_on_disk(&path), ["", "92"]);
    }
}

#[test]
fn an_answer_a_form_refuses_at_closing_is_not_gone() {
    use crate::saving::SaveState;
    let (dir, _, _) = open(&WIDTHS[..1]);
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let (mut a, opening) = PdfWindow::open(path.clone());
    deliver(&mut a, opening);
    let read = || {
        let fields = MupdfEngine.open(&path).unwrap().fields(0).unwrap();
        fields.into_iter().find(|f| f.name == "name").unwrap()
    };
    a.viewer_mut().unwrap().focus_field(0, read());
    let _ = a.update(Message::Edit(EditMessage::FieldInput("Ma\u{0}ry".into())));
    close(&mut a);
    assert_eq!(a.save_state(), SaveState::Failed);
    let open = a.viewer().unwrap().edit.field.as_ref().unwrap();
    assert_eq!(open.value, "Ma\u{0}ry");
    let _ = a.update(Message::Edit(EditMessage::FieldInput("Mary".into())));
    close(&mut a);
    assert_eq!(a.save_state(), SaveState::Saved);
    assert_eq!(read().value, "Mary");
}
