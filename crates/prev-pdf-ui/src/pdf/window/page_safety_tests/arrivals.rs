use super::*;
use crate::shortcuts::Action;

const NOT_MOVED: &str =
    "The pages were not moved, because this PDF’s pages changed during the drag. Try again.";

pub(super) fn one_page(width: u32) -> Vec<u8> {
    let (_dir, path, _window) = open(&[width]);
    std::fs::read(path).unwrap()
}

fn page_arrives(a: &mut PdfWindow, width: u32, gap: usize) {
    let map = a.viewer().unwrap().page_map();
    let id = a.queue_pending_insert(map, Some(gap));
    let task = a.insert_read(id, Ok(vec![one_page(width)]));
    deliver(a, task);
}

pub(super) fn move_pointer(a: &mut PdfWindow, y: f32, in_list: f32) {
    let _ = a.update(Message::ThumbnailsViewportMoved(iced::Point::new(50., y)));
    let _ = a.update(Message::ThumbnailsMoved(iced::Point::new(50., in_list)));
}

pub(super) fn hold_page_three(a: &mut PdfWindow) {
    let _ = a.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    move_pointer(a, 60., 60.);
    let _ = a.update(Message::ThumbnailPressed(2));
}

#[test]
fn files_dropped_quickly_all_go_in_and_each_has_its_own_undo() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let map = a.viewer().unwrap().page_map();
    let drops = [(300, 0), (310, 2), (320, 2), (330, 5)];
    let ids = drops.map(|(_, gap)| a.queue_pending_insert(map, Some(gap)));
    let mut tasks = Vec::new();
    for (id, (width, _)) in ids.into_iter().zip(drops) {
        tasks.push(a.insert_read(id, Ok(vec![one_page(width)])));
    }
    deliver(&mut a, Task::batch(tasks));
    let mut all = vec![300, 200, 210, 310, 320, 220, 230, 240, 330];
    assert_eq!(shown(&a), all);
    assert_eq!(a.notice(), None);
    save(&mut a);
    assert_eq!(on_disk(&path), all);
    for width in [330, 320, 310, 300] {
        let undo = a.shortcut(Action::Undo).unwrap();
        deliver(&mut a, undo);
        all.retain(|page| *page != width);
        assert_eq!(shown(&a), all);
    }
    save(&mut a);
    assert_eq!(on_disk(&path), WIDTHS);
}

#[test]
fn a_page_drag_moves_nothing_once_other_pages_arrived() {
    let after = [300, 200, 210, 220, 230, 240];
    for out in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS);
        hold_page_three(&mut a);
        move_pointer(&mut a, 90., 5000.);
        assert!(a.is_dragged(2));
        page_arrives(&mut a, 300, 0);
        assert!(a.thumbnail_ghost().is_none());
        let task = if out {
            a.drag_pages_out()
        } else {
            a.update(Message::ThumbnailsReleased)
        };
        assert!(iced_runtime::task::into_stream(task).is_none());
        assert_eq!(a.notice(), Some(NOT_MOVED));
        save(&mut a);
        assert_eq!(on_disk(&path), after);
    }
}

#[test]
fn a_page_drag_still_moves_the_page_when_nothing_changed() {
    let (_dir, path, mut a) = open(&WIDTHS);
    hold_page_three(&mut a);
    move_pointer(&mut a, 90., 5000.);
    let moved = a.update(Message::ThumbnailsReleased);
    deliver(&mut a, moved);
    assert_eq!(a.notice(), None);
    save(&mut a);
    assert_eq!(on_disk(&path), [200, 210, 230, 240, 220]);
}

#[test]
fn a_click_finished_after_pages_arrived_chooses_no_other_page() {
    let (_dir, _, mut a) = open(&WIDTHS);
    a.viewer_mut().unwrap().selected_pages = [1, 2].into();
    hold_page_three(&mut a);
    page_arrives(&mut a, 300, 0);
    let chosen = a.viewer().unwrap().selected_pages.clone();
    assert!(!chosen.contains(&2));
    let _ = a.update(Message::ThumbnailsReleased);
    assert_eq!(a.viewer().unwrap().selected_pages, chosen);
    assert_eq!(a.notice(), None);
}
