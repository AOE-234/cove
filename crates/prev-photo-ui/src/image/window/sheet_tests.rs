use super::*;

type Step = fn(&mut ImageWindow);
type Open = fn(&ImageWindow) -> bool;

fn sheets() -> [(&'static str, Step, Open); 7] {
    [
        (
            "the question before closing",
            |w| w.close_prompt = true,
            |w| w.close_prompt,
        ),
        (
            "the question about unsaved changes",
            |w| w.ask_unsaved(),
            |w| w.unsaved_prompt,
        ),
        (
            "the question about the file's name",
            |w| {
                w.pending_export = Some(PendingExport {
                    path: prev_store::atomic::ExportTarget::capture("/nowhere/photo.txt".into()),
                    format: SaveFormat::Png,
                    format_choice: "png".into(),
                    scale: None,
                    exact_size: None,
                    svg_background: None,
                });
            },
            |w| w.pending_export.is_some(),
        ),
        (
            "Export",
            |w| drop(w.shortcut(Action::Export)),
            ImageWindow::export_dialog_open,
        ),
        (
            "the Mac's save window",
            |w| w.export_picker_open = 1,
            |w| w.export_picker_open == 1,
        ),
        (
            "Revert To",
            |w| w.chrome.versions = Some(reading::versions::Sheet::Listing),
            ImageWindow::reverting,
        ),
        ("Tips", |w| drop(w.shortcut(Action::Tips)), |w| w.tips),
    ]
}

fn two_photos() -> (tempfile::TempDir, ImageWindow) {
    let dir = tempfile::tempdir().unwrap();
    let files = ["first.png", "second.png"]
        .map(|name| (write_png(&dir, name, 40, 30, [90, 120, 60, 255]), PNG));
    let win = open_loaded(files.into());
    (dir, win)
}

#[test]
fn no_key_reaches_the_photo_behind_a_sheet() {
    use crate::shortcuts::ToolKey;
    for (sheet, show, shown) in sheets() {
        let (dir, mut win) = two_photos();
        show(&mut win);
        assert!(shown(&win), "{sheet} opens");
        assert!(win.folder_blocked(), "{sheet}");
        assert!(win.blocks_shortcut_input(), "{sheet}");
        for key in [Named::ArrowRight, Named::End, Named::Space] {
            let _ = win.key(&Key::Named(key), Modifiers::empty());
        }
        let trash = win.key(&Key::Named(Named::Backspace), Modifiers::COMMAND);
        assert!(trash.is_none(), "{sheet}");
        let _ = win.update(Message::TrashCurrent);
        for action in [
            Action::RotateRight,
            Action::NextPage,
            Action::LastPage,
            Action::ShowMarkup,
            Action::Tool(ToolKey::Pen),
            Action::Crop,
            Action::Save,
            Action::Undo,
        ] {
            assert!(win.shortcut(action).is_some(), "{sheet}: {action:?}");
        }
        assert_eq!((win.current, win.order.len()), (0, 2), "{sheet}");
        assert!(!win.marked() && !win.cropping, "{sheet}");
        assert!(win.item_matches_clean_disk_file(0), "{sheet}");
        assert!(dir.path().join("first.png").exists(), "{sheet}");
        assert!(shown(&win), "{sheet} still asks");
        for action in [
            Action::CloseWindow,
            Action::Quit,
            Action::Settings,
            Action::Open,
            Action::ToggleFullscreen,
        ] {
            assert!(win.shortcut(action).is_none(), "{sheet}: {action:?}");
        }
    }
}

#[test]
fn escape_answers_the_sheet_in_front_and_nothing_behind_it() {
    for (sheet, show, shown) in sheets() {
        let (_dir, mut win) = two_photos();
        win.panel = Some(Panel::AdjustColor);
        win.chrome.search.query = "second".into();
        show(&mut win);
        let answer = win.shortcut(Action::Escape);
        if sheet == "the Mac's save window" {
            assert!(shown(&win));
            continue;
        }
        for message in outputs(answer.expect(sheet)) {
            let _ = win.update(message);
        }
        assert!(!shown(&win), "{sheet} closes");
        assert!(!win.sheet_open(), "{sheet}");
        assert_eq!(win.panel, Some(Panel::AdjustColor), "{sheet}");
        assert_eq!(win.chrome.search.query, "second", "{sheet}");
        assert!(!win.closing, "{sheet}");
        assert!(!win.folder_blocked(), "{sheet}");
        let _ = win.key(&Key::Named(Named::ArrowRight), Modifiers::empty());
        assert_eq!(win.current, 1, "{sheet}");
    }
}

#[test]
fn a_selected_mark_stays_when_delete_and_escape_answer_a_sheet() {
    use crate::pdf::viewer::editing::EditMessage;
    for (sheet, show, shown) in sheets() {
        let (_dir, mut win) = two_photos();
        let opening = win.update(Message::ToggleMarkup);
        run(&mut win, opening);
        let text = EditMessage::PasteText("Grade: A".into(), None);
        let paste = win.update(Message::Markup(0, pdf_window::Message::Edit(text)));
        run(&mut win, paste);
        show(&mut win);
        assert!(shown(&win), "{sheet} opens");
        let delete = Key::Named(Named::Delete);
        assert!(win.key(&delete, Modifiers::empty()).is_none(), "{sheet}");
        if sheet == "the Mac's save window" {
            win.export_picker_open = 0;
        } else {
            let answer = win.shortcut(Action::Escape).unwrap();
            run(&mut win, answer);
        }
        assert!(!shown(&win), "{sheet}");
        let deleted = win.key(&delete, Modifiers::empty());
        run(&mut win, deleted.expect(sheet));
        assert!(win.key(&delete, Modifiers::empty()).is_none(), "{sheet}");
    }
}

#[test]
fn only_the_shortcut_list_decides_which_key_saves_a_photo() {
    let (_dir, mut win) = two_photos();
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert!(win.has_unsaved_pixel_edits());
    let key = Key::Character("s".into());
    assert!(win.key(&key, Modifiers::COMMAND).is_none());
    assert!(win.has_unsaved_pixel_edits());
    assert!(win.shortcut(Action::Save).is_some());
}
