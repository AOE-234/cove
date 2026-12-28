use super::*;
use crate::pdf::viewer::editing::ToolSetting;
use crate::shortcuts::Action;
use crate::ui::color_picker::Action as Pick;

fn place(window: &mut PdfWindow, id: &str, kind: Kind, words: &str, at: f32) {
    let rect = Rect::new(at, 60., at + 24., 84.);
    let mut annotation = Annotation::new(id, kind, rect);
    annotation.contents = words.into();
    let edit = AgentEdit::Add {
        page: 0,
        annotation,
    };
    let task = window.update(Message::Edit(EditMessage::Agent(Box::new(edit))));
    deliver(window, task);
}

fn edit(window: &mut PdfWindow, message: EditMessage) -> Task<Message> {
    window.update(Message::Edit(message))
}

fn press(window: &mut PdfWindow, x: f32, y: f32) -> Task<Message> {
    let viewer = window.viewer().unwrap();
    let (x, y) = viewer.layout.to_document(0, Point::new(x, y)).unwrap();
    window.update(Message::Viewer(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    }))
}

fn type_words(window: &mut PdfWindow, words: &str) {
    use iced::widget::text_editor::Motion;
    let _ = edit(
        window,
        EditMessage::TextAction(Type::Move(Motion::DocumentEnd)),
    );
    for letter in words.chars() {
        let _ = edit(
            window,
            EditMessage::TextAction(Type::Edit(Edit::Insert(letter))),
        );
    }
}

fn saved_marks(window: &mut PdfWindow, path: &Path) -> Vec<Annotation> {
    save(window);
    MupdfEngine.open(path).unwrap().annotations(0).unwrap()
}

#[test]
fn a_note_opened_again_before_its_edit_is_answered_has_the_new_words() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    place(&mut a, "note", Kind::Note, "Good", 60.);
    place(&mut a, "other", Kind::Note, "Other", 120.);
    let _ = edit(&mut a, EditMessage::SetTool(Tool::Note));
    let _ = press(&mut a, 72., 72.);
    type_words(&mut a, " work");
    let first = edit(&mut a, EditMessage::CommitText);
    let _ = press(&mut a, 132., 72.);
    type_words(&mut a, "!");
    let second = edit(&mut a, EditMessage::CommitText);
    let _ = press(&mut a, 72., 72.);
    let open = a.viewer().unwrap().edit.text.as_ref().unwrap();
    assert_eq!(open.content.text().trim_end(), "Good work");
    type_words(&mut a, ", Sam");
    let third = edit(&mut a, EditMessage::CommitText);
    deliver(&mut a, Task::batch([first, second, third]));
    let words = |marks: Vec<Annotation>| marks.into_iter().map(|m| m.contents).collect::<Vec<_>>();
    assert_eq!(
        words(saved_marks(&mut a, &path)),
        ["Good work, Sam", "Other!"]
    );
    let undo = a.shortcut(Action::Undo).unwrap();
    deliver(&mut a, undo);
    assert_eq!(words(saved_marks(&mut a, &path)), ["Good work", "Other!"]);
}

#[test]
fn a_second_quick_change_to_a_mark_keeps_the_first() {
    let color = Rgb::from_channels([10, 120, 200]);
    for drag in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS[..1]);
        place(&mut a, "box", Kind::FreeText, "9/10", 60.);
        a.viewer_mut().unwrap().edit.selected = Some((0, "box".into()));
        let restyle = |a: &mut PdfWindow, change| edit(a, EditMessage::ToolSetting(change, false));
        let first = restyle(&mut a, ToolSetting::TextColor(color));
        let before = a.viewer().unwrap().annotation(0, "box").unwrap().rect;
        let second = if drag {
            let _ = press(&mut a, 72., 72.);
            let viewer = a.viewer().unwrap();
            let (x, y) = viewer
                .layout
                .to_document(0, Point::new(102., 112.))
                .unwrap();
            let _ = a.viewer_update(PdfMessage::Drag { x, y });
            a.viewer_update(PdfMessage::Release { x, y })
        } else {
            restyle(&mut a, ToolSetting::TextSize(31.))
        };
        deliver(&mut a, Task::batch([first, second]));
        let mark = saved_marks(&mut a, &path).remove(0);
        assert_eq!(mark.style.text_color, color);
        if drag {
            assert!(mark.rect.x0 > before.x0 + 20.);
        } else {
            assert_eq!(mark.style.font_size, 31.);
        }
    }
}

#[test]
fn an_answered_edit_never_takes_the_selection_back() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    for (id, at) in [("first", 60.), ("second", 120.)] {
        place(&mut a, id, Kind::Note, id, at);
    }
    let picked = |a: &PdfWindow| a.viewer().unwrap().edit.selected.clone();
    a.viewer_mut().unwrap().edit.selected = Some((0, "first".into()));
    let color = EditMessage::SetNoteColor {
        page: 0,
        id: "first".into(),
        color: Rgb::BLACK,
    };
    let recolor = edit(&mut a, color);
    let _ = press(&mut a, 132., 72.);
    let viewer = a.viewer().unwrap();
    let (x, y) = viewer.layout.to_document(0, Point::new(132., 72.)).unwrap();
    let _ = a.viewer_update(PdfMessage::Release { x, y });
    let _ = edit(&mut a, EditMessage::CommitText);
    a.viewer_mut().unwrap().edit.selected = Some((0, "second".into()));
    deliver(&mut a, recolor);
    assert_eq!(picked(&a), Some((0, "second".into())));
    let delete = edit(&mut a, EditMessage::Delete);
    deliver(&mut a, delete);
    let left = saved_marks(&mut a, &path);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, "first");

    let added = ["third", "fourth"].map(|id| {
        let annotation = Annotation::new(id, Kind::Square, Rect::new(60., 120., 90., 150.));
        let add = AgentEdit::Add {
            page: 0,
            annotation,
        };
        edit(&mut a, EditMessage::Agent(Box::new(add)))
    });
    deliver(&mut a, Task::batch(added));
    assert_eq!(picked(&a), Some((0, "fourth".into())));
}

#[test]
fn a_note_color_picked_during_a_page_change_is_not_sent() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    place(&mut a, "note", Kind::Note, "Good", 60.);
    let _change = a.viewer_mut().unwrap().move_pages(&[0], 5);
    let sent = a.viewer().unwrap().edits_sent();
    let _ = edit(
        &mut a,
        EditMessage::SetNoteColor {
            page: 0,
            id: "note".into(),
            color: Rgb::BLACK,
        },
    );
    assert_eq!(a.viewer().unwrap().edits_sent(), sent);
    assert!(a.notice().is_some_and(|n| n.contains("page change")));
}

#[test]
fn a_color_dragged_through_the_picker_is_one_edit() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    place(&mut a, "note", Kind::Note, "Good", 60.);
    place(
        &mut a,
        "pen",
        Kind::Ink(vec![vec![Point::new(20., 20.), Point::new(50., 50.)]]),
        "",
        20.,
    );
    let notes = a.load_notes();
    deliver(&mut a, notes);
    let count = |a: &PdfWindow| {
        let viewer = a.viewer().unwrap();
        (viewer.edit.history.recorded(), viewer.edits_sent())
    };
    let plain = saved_marks(&mut a, &path);
    let wheel = |hue: f32, commit| Pick::Hue { hue, commit };

    let _ = a.update(Message::OpenNoteCustomColor(
        0,
        "note".into(),
        Rgb::from_channels([200, 30, 30]),
    ));
    let before = count(&a);
    for at in 0..30 {
        let task = a.update(Message::NoteCustomColorAction(wheel(at as f32 * 5., false)));
        drop(task);
    }
    assert_eq!(count(&a), before);
    let task = a.update(Message::NoteCustomColorAction(wheel(200., true)));
    deliver(&mut a, task);
    assert_eq!(count(&a), (before.0 + 1, before.1 + 1));
    assert_ne!(
        saved_marks(&mut a, &path)[0].style.color,
        plain[0].style.color
    );
    let undo = a.shortcut(Action::Undo).unwrap();
    deliver(&mut a, undo);
    assert_eq!(
        saved_marks(&mut a, &path)[0].style.color,
        plain[0].style.color
    );

    a.viewer_mut().unwrap().edit.selected = Some((0, "pen".into()));
    let _ = a.update(Message::OpenColorPicker(
        ColorPalette::Pen,
        Rgb::from_channels([200, 30, 30]),
    ));
    let before = count(&a);
    for at in 0..30 {
        let _ = a.update(Message::ColorPickerAction(wheel(at as f32 * 5., false)));
        let width = ToolSetting::PenWidth(1. + at as f32 / 4.);
        let _ = edit(&mut a, EditMessage::PreviewToolSetting(width, false));
    }
    assert_eq!(count(&a), before);
    let color = a.update(Message::ColorPickerAction(wheel(200., true)));
    let width = ToolSetting::PenWidth(6.);
    let _ = edit(&mut a, EditMessage::PreviewToolSetting(width, false));
    let width = edit(&mut a, EditMessage::ApplyPreview);
    deliver(&mut a, Task::batch([color, width]));
    assert_eq!(count(&a), (before.0 + 2, before.1 + 2));
    let pen = saved_marks(&mut a, &path).remove(1);
    assert_eq!(pen.style.line_width, 6.);
    assert_ne!(pen.style.color, plain[1].style.color);
}

#[test]
fn copy_takes_the_words_from_the_pane_last_selected_in() {
    let (_dir, path, mut a) = open(&WIDTHS[..1]);
    let split = a.shortcut(Action::ToggleSplitView).unwrap();
    deliver(&mut a, split);
    let page = MupdfEngine.open(&path).unwrap().display(0).unwrap();
    let text = Arc::new(page.text().unwrap());
    a.viewer_mut().unwrap().texts.insert(0, text.clone());
    let end = text.lines[0].chars[2].quad.bounds();
    let words = |task: Task<Message>| {
        let mut stream = iced_runtime::task::into_stream(task)?;
        match block_on(stream.next())? {
            iced_runtime::Action::Clipboard(iced_runtime::clipboard::Action::Write {
                contents,
                ..
            }) => Some(format!("{contents:?}")),
            _ => None,
        }
    };
    let press = PdfMessage::Press {
        x: 1.,
        y: 1.,
        clicks: 1,
        link: None,
    };
    for main in [false, true] {
        a.viewer_mut().unwrap().select_all();
        let _ = a.update(Message::SplitViewer(press.clone()));
        let split = a.split_viewer.as_deref_mut().unwrap();
        split.texts.insert(0, text.clone());
        split.select_all();
        let mut part = split.selection().unwrap();
        part.focus = (0, Point::new(end.x1, end.center().y));
        split.replace_selection(Some(part));
        if main {
            let _ = a.update(Message::Viewer(press.clone()));
            a.viewer_mut().unwrap().select_all();
        }
        let copy = a.shortcut(Action::Copy).unwrap();
        let copied = words(copy).unwrap();
        assert!(copied.contains("Kid"), "{copied}");
        assert_eq!(copied.contains("Kidney"), main);
    }
}

#[test]
fn share_waits_for_pages_still_being_read() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    assert!(a.share_status().permits(true));
    let (_, id) = a.begin_window_insert(DropTarget::AddToThisPdf);
    assert!(!a.share_status().permits(true));
    assert!(a.share_status().waits_for_save(true));
    a.cancel_pending_insert(id.unwrap());
    assert!(a.share_status().permits(true));
}
