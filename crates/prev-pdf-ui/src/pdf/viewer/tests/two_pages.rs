use super::*;
use crate::pdf::viewer::editing::{AgentEdit, EditMessage};
use prev_pdf::annotation::{Annotation, Kind};

fn at_page(page: usize) -> (tempfile::TempDir, PdfViewer) {
    let (dir, mut viewer) = picture_pdf("twelve.pdf", 12);
    let _ = viewer.update(PdfMessage::ViewChanged(EDIT_VIEW));
    let _ = viewer.update(PdfMessage::SetMode(ViewMode::TwoPages));
    let _ = viewer.update(PdfMessage::GoTo {
        page,
        point: Some(Point::new(0., 150.)),
    });
    assert!(viewer.current == page && viewer.selected_pages.is_empty());
    assert_eq!(top_page(&viewer), 8);
    (dir, viewer)
}

fn top_page(viewer: &PdfViewer) -> usize {
    let view = viewer.view;
    viewer.layout.hit_nearest(view.x, view.y).unwrap().0
}

fn finish(viewer: &mut PdfViewer, task: Task<PdfMessage>) {
    let mut stream = iced_runtime::task::into_stream(task).unwrap();
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let _ = viewer.update(message);
        }
    }
}

#[test]
fn a_page_change_keeps_the_place_in_two_pages() {
    for change in ["delete", "redact"] {
        let (_dir, mut viewer) = at_page(if change == "delete" { 9 } else { 8 });
        let before = viewer.view.y;
        let task = match change {
            "delete" => viewer.remove_pages(),
            _ => {
                let area = Rect::new(40., 40., 90., 60.);
                let add = AgentEdit::Add {
                    page: 8,
                    annotation: Annotation::new("covered", Kind::Redact, area),
                };
                let add = EditMessage::Agent(Box::new(add));
                let add = viewer.update(PdfMessage::Editing(add));
                finish(&mut viewer, add);
                viewer.apply_redactions()
            }
        };
        finish(&mut viewer, task);
        assert_eq!(
            viewer.page_count(),
            if change == "delete" { 11 } else { 12 }
        );
        assert_eq!(top_page(&viewer), 8, "{change}");
        assert!((viewer.view.y - before).abs() < 20., "{change}");
    }
}

#[test]
fn deleting_the_pages_in_view_ends_inside_the_shorter_pdf_in_two_pages() {
    let (_dir, mut viewer) = at_page(8);
    viewer.pick_page(8, Pick::Only);
    viewer.pick_page(11, Pick::Extend);
    let task = viewer.remove_pages();
    finish(&mut viewer, task);
    assert_eq!(viewer.page_count(), 8);
    let last = viewer.layout.content.height - viewer.view.height;
    assert!((viewer.view.y - last).abs() < 1.);
    assert!(top_page(&viewer) >= 4);
}

#[test]
fn shift_click_in_the_pages_list_starts_from_the_page_last_clicked() {
    let (_dir, mut viewer) = picture_pdf("twelve.pdf", 12);
    let chosen = |viewer: &PdfViewer| viewer.target_pages();
    // The page being read is the first one all along.
    viewer.pick_page(1, Pick::Only);
    viewer.pick_page(7, Pick::Toggle);
    viewer.pick_page(9, Pick::Extend);
    assert_eq!(chosen(&viewer), [1, 7, 8, 9]);
    viewer.pick_page(6, Pick::Extend);
    assert_eq!(chosen(&viewer), [1, 6, 7, 8, 9]);

    // It moves with its page.
    viewer.pick_page(4, Pick::Only);
    let without_the_first: Vec<_> = (1..12).map(Some).collect();
    viewer.remap(&without_the_first, &HashSet::new());
    viewer.pick_page(5, Pick::Extend);
    assert_eq!(chosen(&viewer), [3, 4, 5]);

    // Once nothing is chosen, the page in view is where it starts.
    viewer.clear_page_selection();
    viewer.pick_page(2, Pick::Extend);
    assert_eq!(chosen(&viewer), [0, 1, 2]);
}
