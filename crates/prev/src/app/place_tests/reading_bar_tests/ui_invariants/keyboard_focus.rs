//! The Mac runtime dispatches each operation to every open window before
//! asking the operation for the next step. Preserve that order in this test.
use super::*;
use iced::advanced::widget::operation::{Focusable, focusable};
use iced::keyboard::key::Named;

fn operate(app: &mut App, op: &mut dyn Operation) {
    let mut view = UserInterface::build(
        app.prev.view(app.id),
        app.size,
        app.cache.take().unwrap_or_default(),
        &mut app.renderer,
    );
    view.operate(&app.renderer, op);
    app.cache = Some(view.into_cache());
}

fn focused(app: &mut App) -> Vec<Rectangle> {
    #[derive(Default)]
    struct Focus(Vec<Rectangle>);
    impl Operation for Focus {
        fn focusable(
            &mut self,
            _: Option<&iced::widget::Id>,
            bounds: Rectangle,
            state: &mut dyn Focusable,
        ) {
            if state.is_focused() {
                self.0.push(bounds);
            }
        }
        fn traverse(&mut self, f: &mut dyn FnMut(&mut dyn Operation)) {
            f(self);
        }
    }
    let mut found = Focus::default();
    operate(app, &mut found);
    found.0
}

fn tab(app: &mut App, backwards: bool) {
    let modifiers = if backwards {
        Modifiers::SHIFT
    } else {
        Modifiers::empty()
    };
    app.deliver(vec![Message::Key(
        app.id,
        Key::Named(Named::Tab),
        modifiers,
    )]);
}

#[test]
fn ui_invariant_tab_and_shift_tab_stay_in_the_window_that_received_them() {
    let mut reader = fixture(980.);
    let mut other = named_fixture(940., "Another document.pdf");
    assert_ne!(reader.id, other.id);
    for backwards in [false, true] {
        operate(&mut reader, &mut focusable::unfocus());
        operate(&mut other, &mut focusable::unfocus());
        tab(&mut reader, backwards);
        assert_eq!(reader.pending.len(), 1);
        let mut op = reader.pending.pop().unwrap();
        loop {
            // Arrange for unscoped traversal to pick the other window.
            if !backwards {
                operate(&mut other, op.as_mut());
            }
            operate(&mut reader, op.as_mut());
            if backwards {
                operate(&mut other, op.as_mut());
            }
            match op.finish() {
                Outcome::Chain(next) => op = next,
                _ => break,
            }
        }
        assert!(
            focused(&mut other).is_empty(),
            "another window took focus, backwards={backwards}"
        );
        assert_eq!(
            focused(&mut reader).len(),
            1,
            "expected one focused reader control"
        );
    }
}

#[test]
fn ui_invariant_tab_reaches_the_front_dialog_and_escape_restores_the_reader() {
    let mut app = fixture(1040.);
    operate(&mut app, &mut focusable::unfocus());
    tab(&mut app, false);
    app.settle(vec![]);
    let reader = focused(&mut app);
    assert_eq!(reader.len(), 1);
    // Keep the synthetic PDF selected. No native picker or file commands.
    drop(app.prev.open_combine_dialog(app.id));
    app.settle(vec![]);
    tab(&mut app, false);
    app.settle(vec![]);
    let messages = app.pass(&[named_key(Named::Enter)]);
    assert!(
        matches!(
            &messages[..],
            [Message::Combine(combine_ui::CombineMessage::Close)]
        ),
        "Return should reach the visible close control only, got {messages:?}"
    );
    app.shortcut(Action::Escape);
    app.settle(vec![]);
    assert!(app.prev.combine_dialog.is_none());
    assert_eq!(focused(&mut app), reader, "Tab moved the covered reader");
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_commands_do_not_change_a_pdf_behind_combine_or_share() {
    for combine in [true, false] {
        let mut app = fixture(980.);
        if combine {
            drop(app.prev.open_combine_dialog(app.id));
        } else {
            app.prev
                .windows
                .get_mut(&app.id)
                .unwrap()
                .share_customizer_open = true;
        }
        app.settle(vec![]);
        let names = ["next-page", "save", "rotate-right", "move-to-trash"];
        let enabled = names.map(|name| app.prev.menu_state().enabled_for(name));
        let page = app.pdf().viewer().unwrap().current;
        let zoom = app.pdf().viewer().unwrap().layout.zoom;
        let was_shown = app.pdf().markup_bar_shown();
        // A key ignored by the front window reaches the app's key handler.
        app.deliver(vec![Message::Key(
            app.id,
            Key::Named(Named::End),
            Modifiers::empty(),
        )]);
        let after_key = app.pdf().viewer().unwrap().current;
        // A queued menu command can arrive after the dialog is up.
        for action in [Action::ZoomIn, Action::ShowMarkup] {
            app.deliver(vec![Message::External(External::Menu(action))]);
        }
        assert_eq!(
            (
                after_key,
                app.pdf().viewer().unwrap().layout.zoom,
                app.pdf().markup_bar_shown(),
                enabled
            ),
            (page, zoom, was_shown, [false; 4]),
            "hidden PDF received a command, combine={combine}"
        );
        app.deliver(vec![Message::Key(
            app.id,
            Key::Named(Named::Escape),
            Modifiers::empty(),
        )]);
        assert!(
            app.prev.combine_dialog.is_none() && !app.prev.windows[&app.id].share_customizer_open
        );
        app.deliver(vec![Message::External(External::Menu(Action::ShowMarkup))]);
        assert_ne!(
            app.pdf().markup_bar_shown(),
            was_shown,
            "restored document menu"
        );
    }
}

#[cfg(target_os = "macos")]
fn graded_markdown() -> App {
    use iced::widget::text_editor::{Action as EditAction, Edit};
    use prev::markdown::Message as M;
    let mut app = markdown_app(980.);
    let id = app.doc();
    app.deliver(vec![
        Message::Markdown(id, M::ToggleEdit),
        Message::Markdown(id, M::EditAction(EditAction::Edit(Edit::Insert('A')))),
    ]);
    app.settle(vec![]);
    assert!(app.prev.menu_state().enabled_for("undo"));
    app.deliver(vec![Message::External(External::Menu(Action::CloseWindow))]);
    app.settle(vec![]);
    assert!(
        inspect_geometry(&mut app)
            .texts
            .iter()
            .any(|(line, _)| line.contains("Do you want to save"))
    );
    app
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_markdown_save_sheet_protects_the_grade_from_queued_undo() {
    use prev::markdown::{LeaveChoice, Message as M};
    let mut app = graded_markdown();
    let id = app.doc();
    let path = app.prev.markdown_mut(id).unwrap().path().to_owned();
    let old = std::fs::read_to_string(&path).unwrap();
    let menu =
        ["undo", "redo", "save", "move-to-trash"].map(|key| app.prev.menu_state().enabled_for(key));
    app.deliver(vec![Message::External(External::Menu(Action::Undo))]);
    let mut driver = crate::app::save_tests::Driver::new();
    driver.prev = app.prev;
    driver.send(Message::Markdown(id, M::LeaveDecision(LeaveChoice::Save)));
    assert!(
        driver.run_until(Duration::from_secs(5), |d| d.closed.contains(&app.id)
            || d.exited)
    );
    let saved = std::fs::read_to_string(path).unwrap();
    assert_eq!(
        saved.trim_end(),
        format!("A{old}").trim_end(),
        "a command changed the grade behind Save"
    );
    assert_eq!(menu, [false; 4]);
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_markdown_save_sheet_keeps_keyboard_focus_until_cancelled() {
    use prev::markdown::{LeaveChoice, Message as M};
    let mut app = graded_markdown();
    let id = app.doc();
    // Tab twice to Cancel. Return should only address that control.
    for _ in 0..2 {
        tab(&mut app, false);
        app.settle(vec![]);
    }
    let reply = app.pass(&[named_key(Named::Enter)]);
    assert!(
        matches!(&reply[..], [Message::Markdown(doc, M::LeaveDecision(LeaveChoice::Cancel))] if *doc == id),
        "{reply:?}"
    );
    app.deliver(reply);
    app.settle(vec![]);
    assert!(app.prev.menu_state().enabled_for("undo"));
    assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
    app.deliver(vec![Message::External(External::Menu(Action::Undo))]);
    assert!(!app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
    assert!(app.prev.menu_state().enabled_for("redo"));
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_markdown_save_sheet_escape_keeps_both_copies_after_a_conflict() {
    use iced::widget::text_editor::{Action as EditAction, Edit};
    use prev::markdown::{LeaveChoice, Message as M};
    let mut app = graded_markdown();
    let id = app.doc();
    let path = app.prev.markdown_mut(id).unwrap().path().to_owned();
    let other = path.with_extension("new");
    std::fs::write(&other, "Another reader's revision").unwrap();
    std::fs::rename(other, &path).unwrap();
    app.deliver(vec![
        Message::Markdown(id, M::EditAction(EditAction::Edit(Edit::Insert('X')))),
        Message::Markdown(id, M::LeaveDecision(LeaveChoice::Save)),
    ]);
    finish(&mut app);
    assert!(app.prev.markdown_mut(id).unwrap().save_failed());
    app.deliver(vec![
        Message::External(External::Menu(Action::Undo)),
        Message::EscapeCaptured(app.id),
    ]);
    assert!(
        inspect_geometry(&mut app)
            .texts
            .iter()
            .any(|(line, _)| line.contains("Do you want to save"))
    );
    assert!(!app.prev.menu_state().enabled_for("undo"));
    press_key(&mut app, Named::Escape);
    assert!(app.prev.menu_state().enabled_for("undo"));
    assert!(app.prev.markdown_mut(id).unwrap().has_unsaved_edits());
    app.deliver(vec![Message::External(External::Menu(Action::Undo))]);
    assert!(
        !app.prev.markdown_mut(id).unwrap().has_unsaved_edits(),
        "a late key altered the original grade"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "Another reader's revision"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_native_recents_and_tab_menu_respect_the_front_question() {
    use prev::ui::reading::open_menu::{OpenRequest, OpenTarget};
    let mut app = fixture(1040.);
    let doc = app.doc();
    let other = app._dir.path().join("Next submission.pdf");
    numbered_packet(&other, &[(612, 792); 3]);
    drop(app.prev.open_combine_dialog(app.id));
    assert!(!app.prev.menu_state().enabled_for("open"));
    // These submenus send their own events instead of External::Menu(Open).
    for event in [
        Message::External(External::OpenRecentInNewTab(other.clone())),
        Message::External(External::OpenRecentInNewWindow(other.clone())),
        Message::Pdf(
            doc,
            pdf_window::Message::OpenFileRequest(OpenRequest::Recent(
                OpenTarget::NewTab,
                other.clone(),
            )),
        ),
        Message::Strip(app.id, tabs::StripMessage::OpenRecent(doc, other.clone())),
    ] {
        let pending = app.prev.update(event);
        drop(crate::app::tab_open::finish_probes(&mut app.prev, pending));
        assert_eq!(app.doc(), doc, "a recent file hid the dialog's owner");
        assert_eq!(
            app.prev.all_docs(),
            [doc],
            "a disabled choice still opened a file"
        );
    }
    press_key(&mut app, Named::Escape);
    assert!(app.prev.menu_state().enabled_for("open"));
    let task = app
        .prev
        .update(Message::External(External::OpenRecentInNewTab(
            other.clone(),
        )));
    drop(crate::app::tab_open::finish_probes(&mut app.prev, task));
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 2);
    assert_ne!(app.doc(), doc);
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_dialog_between_request_and_delivery_keeps_its_original_pdf() {
    let mut app = fixture(1040.);
    let doc = app.doc();
    let other = app._dir.path().join("Next submission.pdf");
    numbered_packet(&other, &[(612, 792); 3]);
    let task = app
        .prev
        .update(Message::External(External::OpenRecentInNewTab(other)));
    drop(app.prev.open_combine_dialog(app.id));
    drop(crate::app::tab_open::finish_probes(&mut app.prev, task));
    assert_eq!(app.doc(), doc);
    assert_eq!(app.prev.windows[&app.id].tabs.len(), 1);
    assert_eq!(
        app.prev.windows.len(),
        2,
        "a previously accepted request must still open"
    );
    assert_eq!(
        app.prev.combine_dialog.as_ref().unwrap().window,
        Some(app.id)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ui_invariant_finder_open_never_selects_a_hidden_tab_under_combine() {
    let mut app = fixture(1040.);
    let other = app._dir.path().join("Next submission.pdf");
    numbered_packet(&other, &[(612, 792); 3]);
    let task = app
        .prev
        .update(Message::External(External::OpenRecentInNewTab(
            other.clone(),
        )));
    drop(crate::app::tab_open::finish_probes(&mut app.prev, task));
    let second = app.doc();
    let first = app.prev.windows[&app.id].tabs[0].id;
    assert_ne!(first, second);
    drop(app.prev.select(app.id, first));
    drop(app.prev.open_combine_dialog(app.id));
    let task = app
        .prev
        .update(Message::External(External::OpenPaths(vec![other])));
    drop(crate::app::tab_open::finish_probes(&mut app.prev, task));
    assert_eq!(app.doc(), first);
    assert_eq!(
        app.prev.all_docs().len(),
        2,
        "must not create two owners for a document"
    );
}

#[test]
fn ui_invariant_focused_save_button_is_distinct_from_its_keyboard_ring() {
    let mut app = graded_markdown();
    for _ in 0..3 {
        tab(&mut app, false);
        app.settle(vec![]);
    }
    let targets = focused(&mut app);
    assert_eq!(targets.len(), 1);
    let button = targets[0];
    assert!(
        inspect_geometry(&mut app)
            .texts
            .iter()
            .any(|(label, area)| { label == "Save" && button.contains(area.center()) })
    );
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let (width, height, pixels) = render_app_rgba(&mut app, theme);
        if let Some(dir) = std::env::var_os("COVE_KEY_EVIDENCE") {
            ::image::save_buffer(
                std::path::Path::new(&dir).join(if dark { "dark.png" } else { "light.png" }),
                &pixels,
                width,
                height,
                ::image::ColorType::Rgba8,
            )
            .unwrap();
        }
        // Measure the actual pixels across the top edge of the focused
        // control. A thicker filled button is easy to miss when tabbing.
        let at = |above: i32| -> [u8; 3] {
            // The top can fall halfway through a pixel. Count outward
            // from the first row touched by the fill, excluding that row.
            let y = ((button.y * 2.).floor() as i32 - above) as usize;
            let start = (width as usize * y + (button.center_x() * 2.) as usize) * 4;
            pixels[start..start + 3].try_into().unwrap()
        };
        let (sheet, ring, gap, fill) = (at(10), at(4), at(1), at(-4));
        assert!(
            wcag_contrast(sheet, ring) >= 3.,
            "ring {ring:?} on {sheet:?}"
        );
        assert!(
            wcag_contrast(sheet, gap) < 1.1
                && wcag_contrast(ring, gap) >= 3.
                && wcag_contrast(fill, gap) >= 3.,
            "focus merges with Save, outside to inside {ring:?}, {gap:?}, {fill:?}"
        );
    }
}
