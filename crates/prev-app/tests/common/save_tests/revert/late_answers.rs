use super::*;

type Held = iced::Task<Message>;

fn hold_edit(driver: &mut Driver, id: window::Id, text: &str) -> Held {
    let edit = pdf_window::Message::Edit(EditMessage::Agent(Box::new(note(text))));
    let doc = driver.prev.doc(id);
    driver.prev.update(Message::Pdf(doc, edit))
}

fn hold_save(driver: &mut Driver, id: window::Id) -> Held {
    driver.prev.shortcut(driver.prev.doc(id), Action::Save)
}

fn state(driver: &Driver, id: window::Id) -> SaveState {
    driver.pdf(id).unwrap().save_state()
}

fn hear_edit(driver: &mut Driver, id: window::Id, held: Held) {
    let heard = driver.pdf(id).unwrap().edits() + 1;
    driver.add(held);
    assert!(driver.run_until(LIMIT, |d| d.pdf(id).unwrap().edits() == heard));
}

fn go_back_with_a_late_answer(before_confirming: bool) {
    let (_dir, path) = form_in_folder();
    let original = std::fs::read(&path).unwrap();
    let (_other_dir, namesake) = form_in_folder();
    assert_eq!(path.file_name(), namesake.file_name());
    let (mut driver, _) = Driver::timed(600_000).with_file(&namesake);
    let id = driver.open(&path);
    let mut edit = Some(hold_edit(&mut driver, id, "Grade"));
    let list = versions(&mut driver, id);
    assert_eq!(notes_on_disk(&path), ["Grade"]);
    assert!(driver.viewer(id).has_edits_in_flight());

    if before_confirming {
        hear_edit(&mut driver, id, edit.take().unwrap());
        assert_eq!(state(&driver, id), SaveState::Saved, "the file holds it");
    }
    choose(&mut driver, id, &list[0]);
    assert_eq!(driver.pdf(id).unwrap().notice(), None);
    if let Some(edit) = edit {
        hear_edit(&mut driver, id, edit);
    }
    assert!(driver.run_until(LIMIT, |d| {
        std::fs::read(&path).unwrap() == original && d.pdf(id).unwrap().can_revert()
    }));
    assert_eq!(driver.pdf(id).unwrap().notice(), None);

    driver.edit(id, note("After"));
    driver.close_and_wait(id, LIMIT);
    assert_notes(&path, &["After"], &["Grade"]);
    assert_eq!(std::fs::read(&namesake).unwrap(), original);
}

#[test]
fn a_pdf_goes_back_when_a_saved_edit_is_answered_before_confirming() {
    go_back_with_a_late_answer(true);
}

#[test]
fn a_pdf_goes_back_when_a_saved_edit_is_answered_after_confirming() {
    go_back_with_a_late_answer(false);
}

#[test]
fn going_back_waits_for_the_save_after_a_pause() {
    for ending in ["done", "cancelled", "failed"] {
        let (_dir, path) = form_in_folder();
        let original = std::fs::read(&path).unwrap();
        let (mut driver, id) = Driver::timed(600_000).with_file(&path);
        driver.edit(id, note("Grade"));
        let list = versions(&mut driver, id);
        let graded = std::fs::read(&path).unwrap();
        let doc = driver.prev.doc(id);
        let due = pdf_window::Message::AutosaveDue(driver.pdf(id).unwrap().edits());
        let answer = driver.prev.update(Message::Pdf(doc, due));
        assert_eq!(state(&driver, id), SaveState::Saving, "{ending}");
        choose(&mut driver, id, &list[0]);
        assert_eq!(driver.pdf(id).unwrap().notice(), None, "{ending}");
        assert!(driver.pdf(id).unwrap().refuses_edits(), "{ending}");
        assert_eq!(std::fs::read(&path).unwrap(), graded, "{ending}");
        match ending {
            "cancelled" => {
                let cancel = pdf_window::RevertMessage::Cancel;
                driver.send_pdf(doc, pdf_window::Message::Revert(cancel));
                assert!(!driver.pdf(id).unwrap().refuses_edits());
                driver.add(answer);
            }
            "failed" => {
                drop(answer);
                let failed = pdf_window::Message::Saved(0, 0, Err("disk full".into()));
                driver.send_pdf(doc, failed);
                assert!(driver.pdf(id).unwrap().save_failed());
                assert!(driver.pdf(id).unwrap().notice().is_some());
                assert!(!driver.pdf(id).unwrap().refuses_edits());
            }
            _ => {
                driver.add(answer);
                assert!(driver.run_until(LIMIT, |d| {
                    std::fs::read(&path).unwrap() == original && d.pdf(id).unwrap().can_revert()
                }));
                assert_eq!(driver.pdf(id).unwrap().notice(), None);
                continue;
            }
        }
        // waits: proves that the older version is not written after all.
        driver.run_for(Duration::from_millis(100));
        assert_eq!(std::fs::read(&path).unwrap(), graded, "{ending}");
    }
}

#[test]
fn an_edit_made_after_a_save_stays_unsaved_in_whatever_order_they_are_answered() {
    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for order in ORDERS {
        for way_out in ["close", "quit", "autosave", "share", "export"] {
            let case = format!("{order:?}, {way_out}");
            let (dir, path) = form_in_folder();
            let pause = if way_out == "autosave" { 25 } else { 600_000 };
            let (mut driver, id) = Driver::timed(pause).with_file(&path);
            driver.send(Message::WindowFocused(id));
            let mut held = [
                Some(hold_edit(&mut driver, id, "Before")),
                Some(hold_save(&mut driver, id)),
                Some(hold_edit(&mut driver, id, "After")),
            ];
            let both = |path: &Path| {
                let mut notes = notes_on_disk(path);
                notes.sort();
                notes == ["After", "Before"]
            };
            for which in order {
                let answer = held[which].take().unwrap();
                if which == 1 {
                    driver.add(answer);
                    assert!(driver.run_until(LIMIT, |d| state(d, id) != SaveState::Saving));
                } else {
                    hear_edit(&mut driver, id, answer);
                }
                let saved = state(&driver, id) == SaveState::Saved;
                assert!(!saved || both(&path), "{case}: said to be saved");
            }
            match way_out {
                "close" => driver.close_and_wait(id, LIMIT),
                "quit" => driver.quit_and_wait(id, LIMIT),
                "autosave" => assert!(driver.run_until(LIMIT, |_| both(&path)), "{case}"),
                "share" => {
                    let _ = prev::share_macos::take_settled();
                    driver.send(Message::External(External::SaveForShare));
                    assert!(driver.run_until(LIMIT, |d| d.prev.share_wait.is_none()));
                    assert_eq!(prev::share_macos::take_settled(), Some(true), "{case}");
                }
                _ => {
                    let copy = dir.path().join("copy.pdf");
                    driver.export(id, &[], &copy);
                    assert!(driver.run_until(LIMIT, |d| {
                        copy.exists() && !d.pdf(id).unwrap().has_exports_running()
                    }));
                    assert!(both(&copy), "{case}");
                    driver.close_and_wait(id, LIMIT);
                }
            }
            assert!(both(&path), "{case}: {:?}", notes_on_disk(&path));
            assert_notes(&path, &["Before", "After"], &[]);
        }
    }
}

fn note_from_a_tool(driver: &mut Driver, doc: DocId, text: &str) -> Result<(), String> {
    let (send, answer) = std::sync::mpsc::channel();
    let note = serde_json::json!({"doc": doc.0, "page": 1, "x": 40, "y": 60, "text": text});
    let call = prev::control::Call::local(
        "tools/call",
        serde_json::json!({"name": "add_note", "arguments": note}),
        move |result| send.send(result).unwrap(),
    );
    let task = driver.prev.run_tool_for_user(call, "test".into());
    driver.add(task);
    let answer = answer.recv_timeout(LIMIT).unwrap();
    answer.map(drop).map_err(|error| error.message)
}

#[test]
fn a_tool_is_told_when_its_note_is_refused_during_a_go_back() {
    let (_dir, path) = form_in_folder();
    let original = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::timed(600_000).with_file(&path);
    let doc = driver.prev.doc(id);
    note_from_a_tool(&mut driver, doc, "Grade").unwrap();
    let list = versions(&mut driver, id);
    let wait = "Another change to this PDF is still open or in progress. Finish it or wait a moment, then try again.";
    let refused = |driver: &mut Driver| note_from_a_tool(driver, doc, "Meanwhile").unwrap_err();
    assert_eq!(refused(&mut driver), wait);
    choose(&mut driver, id, &list[0]);
    assert_eq!(refused(&mut driver), wait);
    assert!(driver.run_until(LIMIT, |d| {
        std::fs::read(&path).unwrap() == original && d.pdf(id).unwrap().can_revert()
    }));
    note_from_a_tool(&mut driver, doc, "After").unwrap();
    driver.close_and_wait(id, LIMIT);
    assert_eq!(notes_on_disk(&path), ["After"]);
}

#[test]
fn an_edit_in_another_tab_during_a_go_back_is_kept_and_the_reader_is_told() {
    let (dir, path) = form_in_folder();
    let original = std::fs::read(&path).unwrap();
    let (mut driver, id) = Driver::timed(600_000).with_file(&path);
    let first = driver.prev.doc(id);
    let task = driver
        .prev
        .open_from(vec![path.clone()], OpenFrom::Strip(id));
    driver.add(task);
    assert!(driver.run_until(LIMIT, |d| d.tabs(id).len() == 2 && d.pdf(id).is_some()));
    driver.send(Message::Strip(id, tabs::StripMessage::Select(first)));
    let other = *driver.tabs(id).iter().find(|doc| **doc != first).unwrap();
    driver.edit(id, note("Grade"));
    let list = versions(&mut driver, id);
    choose(&mut driver, id, &list[0]);
    let edit = EditMessage::Agent(Box::new(note("Meanwhile")));
    driver.send_edit(other, edit);
    assert!(driver.run_until(LIMIT, |d| {
        let pdf = d.pdf(id).unwrap();
        pdf.notice().is_some() && pdf.versions_shown().is_none() && !pdf.has_saves_running()
    }));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_ne!(state(&driver, id), SaveState::Saved);
    let copy = dir.path().join("copy.pdf");
    driver.export(id, &[], &copy);
    assert!(driver.run_until(LIMIT, |d| {
        copy.exists() && !d.pdf(id).unwrap().has_exports_running()
    }));
    assert_notes(&copy, &["Grade", "Meanwhile"], &[]);
}

#[test]
fn bookmarks_follow_a_page_change_that_is_answered_after_the_closing_save() {
    use pdf_window::{Message as P, PageAction};
    let _file = crate::app::place_tests::bookmark_file_lock();
    let store = || prev_store::bookmarks::default_path().unwrap();
    let marks = |path: &Path| {
        let all = prev_store::bookmarks::BookmarkStore::load_from(&store());
        all.get(path).iter().map(|b| b.page).collect::<Vec<_>>()
    };
    let moving = AgentEdit::MovePages {
        moving: vec![0],
        to: 3,
    };
    let mut wrong = Vec::new();
    for (name, change, bookmark, first, after) in [
        (
            "move",
            P::Edit(EditMessage::Agent(Box::new(moving))),
            0,
            310.,
            2,
        ),
        ("delete", P::PageAction(PageAction::Delete), 1, 310., 0),
        ("insert", P::PageAction(PageAction::InsertBlank), 1, 300., 2),
    ] {
        for heard_before_closing in [false, true] {
            let dir = test_folder();
            let path = dir.path().join("Paper.pdf");
            let sizes = [(300., 400.), (310., 410.), (320., 420.)];
            prev_test_kit::place::pages_of(&path, &sizes);
            let (mut driver, id) = Driver::timed(600_000).with_file(&path);
            let doc = driver.prev.doc(id);
            driver.send_pdf(doc, P::ToggleBookmark(bookmark));
            assert!(driver.run_until(LIMIT, |_| marks(&path) == [bookmark]));
            let original = std::fs::read(&path).unwrap();
            let held = driver.prev.update(Message::Pdf(doc, change.clone()));
            if heard_before_closing {
                driver.save_now(id);
            } else {
                driver.send(Message::CloseRequested(id));
            }
            assert!(driver.run_until(LIMIT, |d| {
                std::fs::read(&path).unwrap() != original && !d.pdf(id).unwrap().has_saves_running()
            }));
            driver.add(held);
            if heard_before_closing {
                assert!(driver.run_until(LIMIT, |d| !d.viewer(id).has_edits_in_flight()));
                assert_eq!(state(&driver, id), SaveState::Saved);
                if marks(&path) != [after] {
                    wrong.push(format!("{name}, still open: {:?}", marks(&path)));
                }
                driver.send(Message::CloseRequested(id));
            }
            assert!(driver.run_until(LIMIT, |d| d.closed == [id]));
            let pages = MupdfEngine.open(&path).unwrap();
            assert_eq!(pages.page_size(0).unwrap().width, first, "{name}");
            if marks(&path) != [after] {
                wrong.push(format!(
                    "{name}, {heard_before_closing}: {:?}",
                    marks(&path)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
