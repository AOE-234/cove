use super::*;
use prev::app::updates::{Event, State};

fn assert_restart_blocked(d: &mut Driver) {
    assert!(!d.run_until(Duration::from_millis(30), |d| d.exited
        || !d.prev.updates.handoffs.is_empty()));
}

fn restart(d: &mut Driver, root: &Path) {
    d.prev.updates.fixture(root);
    d.send(Message::Updates(Event::Act));
}

#[test]
fn typed_grade_and_late_edit_both_reach_disk_before_restart() {
    let (dir, a) = form_in_folder();
    let (_other, b) = form_in_folder();
    let original = std::fs::read(&b).unwrap();
    let (mut d, w) = Driver::new().with_file(&a);
    d.open(&b);
    type_grade(&mut d, w);
    let release = d.block_pdf_worker(w, LIMIT);
    restart(&mut d, dir.path());
    assert_restart_blocked(&mut d);
    assert_eq!(d.prev.save_state(d.prev.doc(w)), SaveState::Saving);
    assert!(notes_on_disk(&a).is_empty());
    release();
    wait_for(&mut d, "grade and exit", |d| d.exited);
    assert_eq!(d.prev.updates.handoffs, [true]);
    assert_eq!(notes_on_disk(&a), ["Grade A"]);
    assert!(notes_on_disk(&b).is_empty());
    assert_eq!(std::fs::read(&b).unwrap(), original);

    let (mut d, wa) = Driver::new().with_file(&a);
    let wb = d.open(&b);
    let release = d.block_pdf_worker(wb, LIMIT);
    d.edit(wb, note("Pending"));
    restart(&mut d, dir.path());
    wait_for(&mut d, "first pass", |d| {
        !d.prev.closing.contains_key(&d.prev.doc(wa))
    });
    d.edit(wa, fill(&a, "Late"));
    release();
    wait_for(&mut d, "late edit", |d| d.exited);
    assert_eq!(field_on_disk(&a, "name").value, "Late");
    assert_eq!(notes_on_disk(&b), ["Pending"]);
    assert_eq!(d.prev.updates.handoffs, [true]);
}

#[test]
fn pending_grade_and_form_hold_restart_and_quit_until_both_files_are_safe() {
    for relaunch in [true, false] {
        let (dir, a) = form_in_folder();
        let (_other, b) = form_in_folder();
        let before = std::fs::read(&b).unwrap();
        let (mut d, wa) = Driver::new().with_file(&a);
        let wb = d.open(&b);
        d.edit(wa, note("Grade A"));
        click_field(&mut d, wa, "name");
        type_text(&mut d, wa, "Ada");
        let release = d.block_pdf_worker(wa, LIMIT);
        d.prev.updates.fixture(dir.path());
        if relaunch {
            d.send(Message::Updates(Event::Act));
        } else {
            d.quit(wb);
        }
        assert_restart_blocked(&mut d);
        assert_eq!(d.prev.save_state(d.prev.doc(wa)), SaveState::Saving);
        release();
        wait_for(&mut d, "safe exit", |d| d.exited);
        assert_eq!(d.prev.updates.handoffs, [relaunch]);
        assert_eq!(notes_on_disk(&a), ["Grade A"]);
        assert_eq!(field_on_disk(&a, "name").value, "Ada");
        assert!(notes_on_disk(&b).is_empty());
        assert_eq!(std::fs::read(&b).unwrap(), before);
    }
}

#[test]
fn update_319_start_button_restart_waits_for_pending_grade() {
    let (dir, a) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&a);
    d.edit(w, note("Grade A"));
    let release = d.block_pdf_worker(w, LIMIT);
    d.prev.updates.fixture(dir.path());
    d.send(Message::Updates(Event::Button));
    assert_restart_blocked(&mut d);
    assert!(d.prev.updates.asking && !d.prev.updates.restart);
    d.send(Message::Updates(Event::Answered(true)));
    assert_restart_blocked(&mut d);
    assert_eq!(d.prev.save_state(d.prev.doc(w)), SaveState::Saving);
    release();
    wait_for(&mut d, "safe exit", |d| d.exited);
    assert_eq!(d.prev.updates.handoffs, [true]);
    assert_eq!(notes_on_disk(&a), ["Grade A"]);
}

#[test]
fn changed_file_timeout_and_layout_error_leave_offer_ready() {
    for reason in ["changed", "timeout", "layout"] {
        let (dir, a) = form_in_folder();
        let (mut d, w) = Driver::new().with_file(&a);
        d.edit(w, note("Grade A"));
        let release = d.block_pdf_worker(w, LIMIT);
        if reason == "changed" {
            replace_on_disk(&a, &form_pdf());
        }
        restart(&mut d, dir.path());
        if reason == "timeout" {
            d.send(Message::SystemQuitWaitOver(d.prev.system_quit_ticket));
        }
        if reason == "layout" {
            std::fs::create_dir(d.prev.updates.restart_path().unwrap()).unwrap();
        }
        release();
        wait_for(&mut d, "cancel", |d| !d.prev.quit_in_progress());
        assert!(!d.exited && !d.prev.updates.restart && d.prev.updates.handoffs.is_empty());
        assert!(matches!(d.prev.updates.state, State::Ready(..)));
        if reason == "layout" {
            assert!(d.prev.updates.problem.is_some());
        }
        if reason == "changed" {
            assert!(notes_on_disk(&a).is_empty());
        }
    }
}

#[test]
fn opt_out_drops_stage_ignores_old_completion_and_suppresses_actions() {
    let (dir, a) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&a);
    d.prev.updates.fixture(dir.path());
    let State::Ready(_, stage) = &d.prev.updates.state else {
        unreachable!()
    };
    let path = stage.dir.clone();
    d.send(Message::Updates(Event::Enable(false)));
    assert!(!path.exists());
    for event in [
        Event::Act,
        Event::Timer(1),
        Event::Finished(0, State::Failed),
    ] {
        d.send(Message::Updates(event));
        assert!(matches!(d.prev.updates.state, State::Idle));
    }
    d.quit_and_wait(w, LIMIT);
    assert!(d.prev.updates.handoffs.is_empty());
    let mut second = Driver::new();
    second.prev.updates.fixture(dir.path());
    assert!(!second.prev.updates.enabled);
}

#[test]
fn unexported_photo_and_closed_window_writes_veto_restart() {
    let (dir, p) = png_in_folder(500, 400);
    let (mut d, w) = Driver::new().with_file(&p);
    d.open_photo_markup(w, Some("Grade A"), LIMIT);
    restart(&mut d, dir.path());
    assert!(!d.prev.updates.restart && d.prev.updates.handoffs.is_empty());
    let output = dir.path().join("export.png");
    d.export_photo_png(w, &output);
    wait_for(&mut d, "exported image", |_| ::image::open(&output).is_ok());
    assert_ne!(
        ::image::open(output).unwrap().to_rgba8(),
        ::image::open(p).unwrap().to_rgba8()
    );

    let (dir, a) = form_in_folder();
    let (_other, b) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&a);
    d.open(&b);
    let release = d.block_pdf_worker(w, LIMIT);
    d.edit(w, note("Closed"));
    d.send(Message::WindowClosed(w));
    restart(&mut d, dir.path());
    assert!(d.prev.updates.handoffs.is_empty());
    release();
    wait_for(&mut d, "last write", |d| d.exited);
    assert_eq!(d.prev.updates.handoffs, [true]);
    assert_eq!(notes_on_disk(&a), ["Closed"]);
}

#[test]
fn markdown_edit_is_never_discarded_on_restart() {
    use iced::widget::text_editor;
    use markdown::Message as M;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.md");
    std::fs::write(&file, "exam").unwrap();
    let mut d = Driver::new();
    let (_, doc) = d.open_markdown(&file, LIMIT);
    d.send_markdown(doc, M::ToggleEdit);
    d.send_markdown(
        doc,
        M::EditAction(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
    );
    restart(&mut d, dir.path());
    assert_restart_blocked(&mut d);
    assert!(!d.prev.updates.restart);
    assert_eq!(d.prev.save_state(doc), SaveState::Owed);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "exam");
    d.send_markdown(doc, M::LeaveDecision(markdown::LeaveChoice::Save));
    wait_for(&mut d, "note and exit", |d| d.exited);
    assert_eq!(d.prev.updates.handoffs, [true]);
    let plan = std::fs::read_to_string(d.prev.updates.restart_path().unwrap()).unwrap();
    assert!(plan.contains("notes.md"), "{plan}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "!exam");
}

#[test]
fn only_the_answer_that_lets_a_restart_go_on_restarts() {
    use image_window::{CloseChoice, Message as I};
    for case in ["discard", "cancel", "off", "mac"] {
        let (dir, a) = png_in_folder(100, 100);
        let (_other, b) = png_in_folder(100, 100);
        let (mut d, first) = Driver::new().with_file(&a);
        let second = d.open(&b);
        d.open_photo_markup(first, Some("Grade A"), LIMIT);
        d.open_photo_markup(second, Some("Grade B"), LIMIT);
        let docs = [d.prev.doc(first), d.prev.doc(second)];
        restart(&mut d, dir.path());
        assert_eq!(d.prev.close_prompts.len(), 2, "{case}");
        match case {
            "cancel" => {
                d.send_image(docs[0], I::Close(CloseChoice::Cancel));
                assert!(d.prev.close_prompts.is_empty());
                d.quit(first);
            }
            "off" => d.send(Message::Updates(Event::Enable(false))),
            "mac" => {
                d.send(Message::External(External::SystemQuitRequested));
                assert_eq!(d.prev.system_quit_replies, [false]);
            }
            _ => {}
        }
        for doc in docs {
            assert!(d.prev.updates.handoffs.is_empty() && !d.exited, "{case}");
            d.send_image(doc, I::Close(CloseChoice::Discard));
        }
        wait_for(&mut d, "exit", |d| d.exited);
        let expected: &[bool] = match case {
            "discard" => &[true],
            "off" => &[],
            _ => &[false],
        };
        assert_eq!(d.prev.updates.handoffs, expected, "{case}");
    }
}

#[test]
fn a_note_that_could_not_be_saved_ends_the_restart() {
    use markdown::{Message as M, edit::SaveOutcome};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.md");
    std::fs::write(&file, "exam").unwrap();
    let mut d = Driver::new();
    let (_, doc) = d.open_markdown(&file, LIMIT);
    d.send_markdown(doc, M::ToggleEdit);
    let typed = iced::widget::text_editor::Edit::Insert('!');
    d.send_markdown(
        doc,
        M::EditAction(iced::widget::text_editor::Action::Edit(typed)),
    );
    restart(&mut d, dir.path());
    d.send_markdown(doc, M::SaveFinished(SaveOutcome::Failed("locked".into())));
    d.send_markdown(doc, M::LeaveDecision(markdown::LeaveChoice::DontSave));
    wait_for(&mut d, "exit", |d| d.exited);
    assert_eq!(d.prev.updates.handoffs, [false]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "exam");
}

#[test]
fn a_file_on_its_way_to_the_trash_gets_there_before_a_restart() {
    let (dir, _) = form_in_folder();
    let (_other, path) = form_in_folder();
    let path = trashed(&path);
    let (mut d, w) = Driver::new().with_file(&path);
    let release = trash_with_a_grade(&mut d, w);
    restart(&mut d, dir.path());
    release();
    reached_the_trash(&mut d, &path);
    assert_eq!(d.prev.updates.handoffs, [true]);
}

#[test]
fn a_ready_update_stays_until_a_look_finds_a_better_answer() {
    use std::time::SystemTime;
    let (dir, a) = form_in_folder();
    let (mut d, _) = Driver::new().with_file(&a);
    d.prev.updates.fixture(dir.path());
    let ready = |d: &Driver| match &d.prev.updates.state {
        State::Ready(_, stage) => Some(stage.dir.clone()),
        _ => None,
    };
    let offer = ready(&d);
    let day = Duration::from_secs(86400);
    for age in [day, 30 * day] {
        d.prev.updates.offered = Some(SystemTime::now() - age);
        let next = d.prev.update(Message::Updates(Event::Timer(0)));
        assert!(next.units() > 0, "it looks again another day");
        assert!(ready(&d).is_some());
    }
    for answer in [State::Offline, State::Failed, State::Download] {
        let next = d.prev.update(Message::Updates(Event::Finished(0, answer)));
        assert!(next.units() > 0);
        d.send(Message::Updates(Event::Progress(0, "0.14.25".into())));
        assert_eq!(ready(&d), offer);
    }
    assert!(offer.as_ref().unwrap().exists());

    d.send(Message::Updates(Event::Button));
    d.send(Message::Updates(Event::Finished(0, State::Current)));
    assert_eq!(ready(&d), offer, "the question is about this one");
    d.send(Message::Updates(Event::Answered(false)));
    d.send(Message::Updates(Event::Finished(0, State::Current)));
    assert!(matches!(d.prev.updates.state, State::Current));
    assert!(!offer.unwrap().exists());
}

#[test]
fn an_update_found_while_cove_quits_is_not_installed_unseen() {
    let (dir, a) = form_in_folder();
    let (mut d, w) = Driver::new().with_file(&a);
    d.edit(w, note("Grade A"));
    let release = d.block_pdf_worker(w, LIMIT);
    d.prev.updates.fixture(dir.path());
    let found = std::mem::replace(&mut d.prev.updates.state, State::Checking);
    assert!(matches!(found, State::Ready(..)));
    d.quit(w);
    d.send(Message::Updates(Event::Finished(0, found)));
    release();
    wait_for(&mut d, "safe exit", |d| d.exited);
    assert!(d.prev.updates.handoffs.is_empty());
    assert_eq!(notes_on_disk(&a), ["Grade A"]);
}
