use super::super::meta_tests::{PNG, load_item, open_loaded, write_png};
use super::super::*;
use super::*;
use iced::keyboard::{Key, Modifiers, key::Named};

fn drag_out(win: &mut ImageWindow, index: usize) -> Option<String> {
    win.notice = None;
    let _ = win.update(Message::SidebarPressed(index));
    let _ = win.update(Message::SidebarMoved(Point::new(20., 20.)));
    let _ = win.update(Message::SidebarMoved(Point::new(60., 60.)));
    win.notice.take()
}

#[test]
fn a_filmstrip_photo_drags_out_only_when_its_file_has_everything_shown() {
    let reached = Some(crate::fl!("image-drag-failed"));
    let refused = |gap: Gap| Some(gap.text());
    let dir = tempfile::tempdir().unwrap();
    let first = write_png(&dir, "first.png", 40, 30, [200, 10, 10, 255]);
    let second = write_png(&dir, "second.png", 40, 30, [10, 200, 10, 255]);
    let svg = dir.path().join("drawing.svg");
    std::fs::write(
        &svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="30"><rect width="9" height="9"/></svg>"#,
    )
    .unwrap();
    let open = || open_loaded(vec![(first.clone(), PNG), (second.clone(), PNG)]);

    assert_eq!(drag_out(&mut open(), 1), reached);

    let mut win = open();
    let _ = win.update(Message::Select(1));
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert_eq!(drag_out(&mut win, 1), refused(Gap::Saving));
    assert_eq!(drag_out(&mut win, 0), reached);
    assert_eq!(drag_out(&mut win, 1), refused(Gap::Saving));

    let mut win = open();
    let _ = win.update(Message::ToggleMarkup);
    assert!(win.item_is_marked(0));
    assert_eq!(drag_out(&mut win, 0), refused(Gap::Loading));

    let mut win = open();
    win.chrome.rename_target = Some((1, 1));
    assert_eq!(drag_out(&mut win, 1), refused(Gap::Saving));

    let mut win = open();
    win.items[1].save_failed = true;
    assert_eq!(drag_out(&mut win, 1), refused(Gap::SaveFailed));

    let mut win = open_loaded(vec![(svg, Source::Svg), (first.clone(), PNG)]);
    assert_eq!(drag_out(&mut win, 0), reached);
    let _ = win.update(Message::Edit(Edit::RotateRight));
    assert_eq!(drag_out(&mut win, 0), refused(Gap::TurnedDrawing));

    let (mut win, _) = ImageWindow::open(vec![(first.clone(), PNG), (second.clone(), PNG)]);
    load_item(&mut win, 0);
    assert!(!win.item_decoded(1));
    assert_eq!(drag_out(&mut win, 1), reached);

    let mut win = open();
    let other = write_png(&dir, "other.png", 40, 30, [10, 10, 200, 255]);
    std::fs::rename(other, &second).unwrap();
    assert_eq!(drag_out(&mut win, 1), refused(Gap::ChangedOutside));
    std::fs::remove_file(&second).unwrap();
    assert_eq!(drag_out(&mut win, 1), None);
    assert!(!win.take_drag_started());
}

#[test]
fn a_photo_put_back_from_the_trash_can_be_dropped_in_again() {
    let dir = tempfile::tempdir().unwrap();
    let gone = write_png(&dir, "Gone.png", 4, 3, [90, 50, 70, 255]);
    let kept = write_png(&dir, "Kept.png", 4, 3, [90, 50, 70, 255]);
    let mut win = open_loaded(vec![(gone.clone(), PNG), (kept.clone(), PNG)]);
    let _ = win.update(Message::TrashCurrent);
    let trashed = win.last_trashed_path.take().expect("moved to Trash");
    std::fs::rename(&trashed, &gone).unwrap();
    for _ in 0..2 {
        let _ = win.add_images(vec![gone.clone(), kept.clone()]);
        assert_eq!(
            win.paths().collect::<Vec<_>>(),
            [kept.as_path(), gone.as_path()]
        );
        assert_eq!(win.current_path(), gone);
    }
}

#[test]
fn command_delete_in_mark_up_says_why_the_photo_stays() {
    use iced::futures::{StreamExt, executor::block_on};
    let dir = tempfile::tempdir().unwrap();
    let path = write_png(&dir, "grade.png", 120, 80, [255; 4]);
    let mut win = open_loaded(vec![(path, PNG)]);
    let mut tasks = vec![win.update(Message::ToggleMarkup)];
    while win.items[0].markup.is_none() {
        let task = tasks.pop().expect("Mark up opens");
        let Some(stream) = iced_runtime::task::into_stream(task) else {
            continue;
        };
        for action in block_on(stream.collect::<Vec<_>>()) {
            if let iced_runtime::Action::Output(message) = action {
                tasks.push(win.update(message));
            }
        }
    }
    assert!(!win.items[0].markup_starting && !win.item_has_drawn_markup(0));
    win.notice = None;
    let pressed = win
        .key(&Key::Named(Named::Backspace), Modifiers::LOGO)
        .unwrap();
    assert!(iced_runtime::task::into_stream(pressed).is_none());
    assert_eq!(
        win.notice.as_deref(),
        Some("Close Mark up first, or choose File > Move to Trash.")
    );
}
