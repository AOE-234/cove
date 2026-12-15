use super::*;
use crate::pdf::test_fixtures as fixture;
use crate::pdf::viewer::editing::{FieldEdit, TextEdit};
use crate::pdf::window::{Sidebar, tests::test_output};
use iced::futures::{StreamExt, executor::block_on};
use iced::keyboard::Modifiers;
use iced::{Point, Task};
use prev_pdf::engine::{Document, Engine, Result as PdfResult};
use prev_pdf::mupdf_engine::MupdfEngine;
use prev_pdf::worker::{DocumentHandle, flatten};
use std::path::Path;

const SOURCE_PAGES: usize = 9;
static THUMBNAIL_DRAG: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn open_form(graded_page: usize) -> (tempfile::TempDir, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Gr\u{2068}ades\u{2069}:.pdf");
    let kids = (0..SOURCE_PAGES)
        .map(|page| format!("{} 0 R", 5 + page * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let field_page = 5 + graded_page * 2;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] \
/DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 3 0 R >> >> >> >>"
            .to_vec(),
        format!("<< /Type /Pages /Count {SOURCE_PAGES} /Kids [{kids}] >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [72 620 300 644] \
/DA (/Helv 12 Tf 0 g) /V (Draft) /P {field_page} 0 R /F 4 >>"
        )
        .into_bytes(),
    ];
    for page in 0..SOURCE_PAGES {
        let content = 6 + page * 2;
        let annots = if page == graded_page {
            format!("/Annots [4 0 R {} 0 R]", 5 + SOURCE_PAGES * 2)
        } else {
            String::new()
        };
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
/Contents {content} 0 R /Resources << /Font << /Helv 3 0 R >> >> {annots} >>"
            )
            .into_bytes(),
        );
        let text = format!("BT /Helv 24 Tf 72 700 Td (Source page {}) Tj ET", page + 1);
        objects.push(fixture::stream_object("", text.as_bytes()));
    }
    objects.push(
        b"<< /Type /Annot /Subtype /Text /Rect [72 550 92 570] /NM (grade-note) /Contents (Draft note) >>"
            .to_vec(),
    );
    std::fs::write(&path, fixture::assemble_pdf(&objects)).unwrap();
    let (mut window, open) = PdfWindow::open(path);
    let _ = window.update(test_output(open));
    (dir, window)
}

fn horizontal_drag(window: &mut PdfWindow, pages: &[usize]) {
    for (index, page) in pages.iter().enumerate() {
        // Select disjoint pages using the same messages as Command-click.
        window.set_modifiers(if index == 0 {
            Modifiers::empty()
        } else {
            Modifiers::LOGO
        });
        let _ = window.update(Message::ThumbnailPressed(*page));
        let _ = window.update(Message::ThumbnailsReleased);
    }
    let hold_command = pages.windows(2).any(|pair| pair[1] != pair[0] + 1);
    window.set_modifiers(if hold_command {
        Modifiers::LOGO
    } else {
        Modifiers::empty()
    });
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(50., 80.)));
    let _ = window.update(Message::ThumbnailsMoved(Point::new(50., 80.)));
    let _ = window.update(Message::ThumbnailPressed(pages[0]));
    assert!(!drag::watching_pointer());
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(30., 80.)));
    let _ = window.update(Message::ThumbnailsMoved(Point::new(30., 80.)));
    assert!(window.is_dragged(pages[0]));
    assert!(drag::watching_pointer());
    assert!(window.dragging_gap().is_none());
}

fn prepared(task: Task<Message>) -> (Vec<usize>, Result<PagesDragFile, String>) {
    let mut stream = iced_runtime::task::into_stream(task).expect("thumbnail drag task");
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(Message::PagesDragReady(pages, result)) = action {
            return (pages, result);
        }
    }
    panic!("missing thumbnail drag result")
}

fn check_with_pdf_tools(path: &Path, pages: &[usize]) {
    if std::env::var_os("COVE_TEST_DRAG_PDF_TOOLS").is_none() {
        return;
    }
    let qpdf = std::process::Command::new("qpdf")
        .arg("--check")
        .arg(path)
        .output()
        .unwrap();
    assert!(qpdf.status.success(), "{qpdf:?}");
    let poppler = std::process::Command::new("pdftotext")
        .arg(path)
        .arg("-")
        .output()
        .unwrap();
    assert!(poppler.status.success(), "{poppler:?}");
    let text = String::from_utf8(poppler.stdout).unwrap();
    let text_pages: Vec<_> = text.split_terminator('\x0c').collect();
    assert_eq!(text_pages.len(), pages.len());
    for (text, page) in text_pages.iter().zip(pages) {
        assert_eq!(
            text.lines().find(|line| line.starts_with("Source page ")),
            Some(format!("Source page {}", page + 1).as_str()),
        );
    }
    assert!(text_pages[0].contains("Final grade"), "{text}");
}

#[test]
fn horizontal_page_drags_write_the_exact_pages_and_live_grade() {
    let _drag = THUMBNAIL_DRAG.lock().unwrap();
    let cases: [(&[usize], &str); 4] = [
        (&[0], "Grades- page 1.pdf"),
        (&[1, 2, 3], "Grades- pages 2-4.pdf"),
        (&[0, 2, 4], "Grades- pages 1, 3, 5.pdf"),
        (&[0, 2, 4, 6, 8], "Grades- (5 pages).pdf"),
    ];
    for (pages, name) in cases {
        let (_source_dir, mut window) = open_form(pages[0]);
        let source = MupdfEngine.open(&window.path).unwrap();
        let field = source.fields(pages[0]).unwrap().pop().unwrap();
        assert_eq!(field.value, "Draft");
        let note = source.annotations(pages[0]).unwrap().pop().unwrap();
        assert_eq!(note.contents, "Draft note");
        let edit = &mut window.viewer_mut().unwrap().edit;
        edit.field = Some(FieldEdit {
            field,
            page: pages[0],
            value: "Final grade".into(),
        });
        edit.text = Some(TextEdit {
            page: pages[0],
            annotation: note,
            content: iced::widget::text_editor::Content::with_text("Graded with feedback"),
            runs: Vec::new(),
            fresh: false,
            title: String::new(),
            unwritten_box: false,
        });
        horizontal_drag(&mut window, pages);
        let (exported_pages, file) = prepared(window.drag_pages_out());
        assert!(!drag::watching_pointer());
        assert!(!window.is_dragged(pages[0]));
        assert!(window.viewer().unwrap().edit.field.is_none());
        assert!(window.viewer().unwrap().edit.text.is_none());
        assert_eq!(exported_pages, pages);
        let file = file.unwrap();
        assert_eq!(file.path.file_name().unwrap(), name);
        assert_eq!(std::fs::read(&file.path).unwrap(), file.bytes);
        let copy = MupdfEngine.open(&file.path).unwrap();
        assert!(!copy.was_repaired());
        assert_eq!(copy.page_count().unwrap(), pages.len());
        for (index, page) in pages.iter().enumerate() {
            let text = format!("Source page {}", page + 1);
            assert!(
                !copy
                    .display(index)
                    .unwrap()
                    .search(&text)
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(copy.fields(0).unwrap()[0].value, "Final grade");
        assert_eq!(
            copy.annotations(0).unwrap()[0].contents,
            "Graded with feedback"
        );
        check_with_pdf_tools(&file.path, pages);

        // AppKit reports a Finder copy as Copy. The source keeps its pages.
        window.outgoing_pages = Some(OutgoingPages {
            pages: exported_pages,
            handled: false,
        });
        assert!(iced_runtime::task::into_stream(window.drag_ended(Some(Action::Copy))).is_none());
        assert_eq!(window.viewer().unwrap().page_count(), SOURCE_PAGES);
        assert_eq!(source.page_count().unwrap(), SOURCE_PAGES);
        std::fs::remove_dir_all(file.path.parent().unwrap()).unwrap();
    }
}

#[test]
fn unreadable_page_drag_shows_a_notice_and_starts_no_drag() {
    let _drag = THUMBNAIL_DRAG.lock().unwrap();
    struct DamagedReadback;

    impl Engine for DamagedReadback {
        fn open(&self, path: &Path) -> PdfResult<Box<dyn Document>> {
            MupdfEngine.open(path)
        }

        fn open_bytes(&self, _: &[u8]) -> PdfResult<Box<dyn Document>> {
            MupdfEngine.open_bytes(b"damaged PDF bytes")
        }
    }

    let (_source_dir, mut window) = open_form(0);
    let (handle, opened) = DocumentHandle::open(Arc::new(DamagedReadback), window.path.clone());
    flatten(block_on(opened)).unwrap();
    window.viewer_mut().unwrap().handle = handle;
    // Begin a vertical drag as before. This test does not depend on the
    // horizontal threshold to reach the export's error path.
    let _ = window.update(Message::ThumbnailPressed(0));
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(50., 80.)));
    let _ = window.update(Message::ThumbnailsMoved(Point::new(50., 80.)));
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(50., 100.)));
    let _ = window.update(Message::ThumbnailsMoved(Point::new(50., 100.)));
    let (pages, result) = prepared(window.drag_pages_out());
    assert!(result.is_err());
    assert!(
        iced_runtime::task::into_stream(window.pages_drag_ready(
            pages,
            result,
            &iced::Theme::Light
        ))
        .is_none()
    );
    assert_eq!(
        window.notice(),
        Some("Could not drag the pages: the copy did not come out as it should")
    );
    assert!(!window.take_drag_started());
    assert!(window.outgoing_pages.is_none());
}

#[test]
fn reorder_requires_vertical_intent_and_ignores_own_gap_and_sidebar_exit() {
    let _guard = THUMBNAIL_DRAG.lock().unwrap();
    let (_dir, mut window) = open_form(0);
    let _ = window.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    let position = |window: &mut PdfWindow, x, y, list_y| {
        let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(x, y)));
        let _ = window.update(Message::ThumbnailsMoved(Point::new(x, list_y)));
    };
    position(&mut window, 40., 40., 40.);
    let _ = window.update(Message::ThumbnailPressed(0));
    position(&mut window, 40., 57., 600.);
    assert!(!window.reordering_thumbnails());
    position(&mut window, 64., 64., 600.);
    assert!(!window.reordering_thumbnails(), "diagonal movement");
    position(&mut window, 40., 58., 600.);
    assert!(window.reordering_thumbnails());
    assert!(window.dragging_gap().is_some_and(|gap| gap > 1));
    position(&mut window, 40., 58., 0.);
    assert!(window.dragging_gap().is_none(), "its own gap");
    position(&mut window, 40., 58., 600.);
    let _ =
        window.thumbnail_drag_moved_in_window(Point::new(window.sidebar_width.value + 1., 150.));
    assert!(window.dragging_gap().is_none(), "outside the sidebar");
    assert!(iced_runtime::task::into_stream(window.update(Message::ThumbnailsReleased)).is_none());
    assert_eq!(window.edits(), 0);
    assert!(!drag::watching_pointer());
}

#[test]
fn escape_clears_the_thumbnail_drag_without_reordering() {
    let _guard = THUMBNAIL_DRAG.lock().unwrap();
    let (_dir, mut window) = open_form(0);
    let _ = window.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(50., 60.)));
    let _ = window.update(Message::ThumbnailPressed(0));
    let _ = window.update(Message::ThumbnailsViewportMoved(Point::new(50., 90.)));
    let _ = window.update(Message::ThumbnailsMoved(Point::new(50., 700.)));
    assert!(window.is_dragged(0));
    assert!(window.dragging_gap().is_some());
    let started = window.viewer().unwrap().edits_sent();
    assert!(window.shortcut(crate::shortcuts::Action::Escape).is_some());
    assert!(!window.wants_release());
    assert!(!drag::watching_pointer());
    assert!(!window.is_dragged(0));
    assert!(window.dragging_gap().is_none());
    let _ = window.update(Message::ThumbnailsReleased);
    assert_eq!(window.viewer().unwrap().edits_sent(), started);
}

#[test]
fn drop_anywhere_thumbnail_sidebar_and_control_still_insert_pages() {
    let (_fixture, source) = open_form(0);
    for (x, control, expected_gap) in [(25.0, false, 0), (410.0, true, 1)] {
        let (_dir, mut window) = crate::pdf::window::tests::open_test_pdf();
        window.sidebar = Some(Sidebar::Thumbnails);
        window.thumbnails_bounds.set(iced::Rectangle {
            x: 0.0,
            y: 70.0,
            width: 145.0,
            height: 400.0,
        });
        let (toolbar, paths, accepted) = window.drop_in_checked(
            25.0,
            20.0,
            Dropped::Files(vec![source.path.clone()]),
            Action::Copy,
            false,
        );
        assert!(accepted && iced_runtime::task::into_stream(toolbar).is_none());
        assert_eq!(paths, std::slice::from_ref(&source.path));
        window.drag_over(Some((x, 74.0)));
        if !control {
            assert_eq!(window.dragging_gap(), Some(expected_gap));
        }
        let (task, others, accepted) = window.drop_in_checked(
            x,
            74.0,
            Dropped::Files(vec![source.path.clone()]),
            Action::Copy,
            control,
        );
        assert!(accepted && others.is_empty());
        assert_eq!(window.insert_at, Some(expected_gap));
        let read = test_output(task);
        assert!(matches!(read, Message::InsertRead(_, Ok(_))));
        let insert = window.update(read);
        let mut stream = iced_runtime::task::into_stream(insert).expect("insert task");
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let _ = window.update(message);
            }
        }
        assert_eq!(window.viewer().unwrap().page_count(), 1 + SOURCE_PAGES);
    }
}

#[test]
fn two_card_drop_overlay_targets_new_tab_by_default_and_single_undo_adds_multiple_files() {
    let (_dir, mut window) = crate::pdf::window::tests::open_test_pdf();
    let extra_dir = tempfile::tempdir().unwrap();
    let pdf_a = extra_dir.path().join("part-a.pdf");
    let png_b = extra_dir.path().join("photo-b.png");
    let bmp = prev_pdf::engine::Bitmap {
        width: 16,
        height: 16,
        pixels: vec![200; 16 * 16 * 4],
    };
    let one =
        prev_pdf::image_page_document(&bmp, prev_pdf::geometry::Size::new(612.0, 792.0)).unwrap();
    let mut doc = MupdfEngine.open_bytes(&one).unwrap();
    doc.insert_blank_page(1, prev_pdf::geometry::Size::new(612.0, 792.0))
        .unwrap();
    std::fs::write(&pdf_a, doc.copy_whole().unwrap()).unwrap();
    ::image::RgbaImage::from_pixel(32, 32, ::image::Rgba([80, 120, 180, 255]))
        .save(&png_b)
        .unwrap();

    window.sidebar = None;
    let canvas = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(900.0, 640.0));
    window.canvas_bounds.set(canvas);
    // Wish 163: Add to This PDF is the left card, Open in New Tab the right.
    let (add_card, open_card) = super::drop_card_bounds(canvas);

    // 1. Hovering the right card defaults to Open in New Tab.
    window.set_canvas_drop_preview(Some((open_card.center_x(), open_card.center_y())), 2);
    assert_eq!(
        window.canvas_drop_hover,
        Some(super::CanvasDropHover {
            card: Some(super::CanvasDropCard::OpenInNewTab),
            file_count: 2,
            page_count: None,
        })
    );
    let (_task, opened_files, accepted) = window.drop_in_checked(
        open_card.center_x(),
        open_card.center_y(),
        Dropped::Files(vec![pdf_a.clone(), png_b.clone()]),
        Action::Copy,
        false,
    );
    assert!(accepted);
    assert_eq!(opened_files, vec![pdf_a.clone(), png_b.clone()]);
    assert_eq!(window.viewer().unwrap().page_count(), 1);

    // 2. Hovering the left card ("Add to This PDF") combines all dropped files into ONE single-undo edit!
    window.set_canvas_drop_preview(Some((add_card.center_x(), add_card.center_y())), 2);
    assert_eq!(
        window.canvas_drop_hover,
        Some(super::CanvasDropHover {
            card: Some(super::CanvasDropCard::AddToThisPdf),
            file_count: 2,
            page_count: None,
        })
    );
    let (task, others, accepted) = window.drop_in_checked(
        add_card.center_x(),
        add_card.center_y(),
        Dropped::Files(vec![pdf_a, png_b]),
        Action::Copy,
        false,
    );
    assert!(accepted && others.is_empty());
    let read = test_output(task);
    assert!(matches!(read, Message::InsertRead(_, Ok(ref docs)) if docs.len() == 1));
    let insert = window.update(read);
    let mut stream = iced_runtime::task::into_stream(insert).expect("insert task");
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let _ = window.update(message);
        }
    }
    assert_eq!(window.viewer().unwrap().page_count(), 4);

    // ONE single ⌘Z Undo removes all 3 newly added pages (2 PDF + 1 PNG)!
    let undo = window
        .shortcut(crate::shortcuts::Action::Undo)
        .expect("undo");
    let mut stream = iced_runtime::task::into_stream(undo).expect("undo task");
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(message) = action {
            let _ = window.update(message);
        }
    }
    assert_eq!(window.viewer().unwrap().page_count(), 1);
}

#[test]
fn drop_anywhere_photo_is_an_edit_only_with_markup_open() {
    let (dir, mut window) = crate::pdf::window::tests::open_test_pdf();
    let path = dir.path().join("photo.png");
    ::image::RgbaImage::from_pixel(5, 5, ::image::Rgba([41, 49, 61, 255]))
        .save(&path)
        .unwrap();
    window.sidebar = None;
    window.canvas_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 400.0,
    });
    let x = 90.0;
    let y = 90.0;
    assert!(window.document_point(x, y).is_some());
    for markup in [false, true] {
        window.markup_bar = markup;
        let (task, others, accepted) = window.drop_in_checked(
            x,
            y,
            Dropped::Files(vec![path.clone()]),
            Action::Copy,
            false,
        );
        assert!(accepted);
        if markup {
            assert!(others.is_empty());
            let decoded = test_output(task);
            assert!(matches!(decoded, Message::DroppedImage(Some(_), Some(_))));
            let edit = window.update(decoded);
            if let Some(mut stream) = iced_runtime::task::into_stream(edit) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(message) = action {
                        let _ = window.update(message);
                    }
                }
            }
            assert!(window.viewer().unwrap().selected_annotation().is_some());
        } else {
            assert_eq!(others, std::slice::from_ref(&path));
            assert!(iced_runtime::task::into_stream(task).is_none());
            assert!(window.viewer().unwrap().selected_annotation().is_none());
        }
    }
    // Raw pixel image drops also refuse to mutate a PDF while Markup is closed.
    let raw = prev_pdf::engine::Bitmap {
        width: 4,
        height: 4,
        pixels: vec![255; 4 * 4 * 4],
    };
    window.markup_bar = false;
    let (task, others, accepted) =
        window.drop_in_checked(x, y, Dropped::Image(raw.clone()), Action::Copy, false);
    assert!(!accepted && others.is_empty() && iced_runtime::task::into_stream(task).is_none());
    window.markup_bar = true;
    let (task, others, accepted) =
        window.drop_in_checked(x, y, Dropped::Image(raw), Action::Copy, false);
    assert!(accepted && others.is_empty());
    if let Some(mut stream) = iced_runtime::task::into_stream(task) {
        while let Some(action) = block_on(stream.next()) {
            if let iced_runtime::Action::Output(message) = action {
                let _ = window.update(message);
            }
        }
    }
    assert!(window.viewer().unwrap().selected_annotation().is_some());
}

#[test]
fn thumbnail_pdf_drop_commits_open_note_before_inserting_pages() {
    use iced::widget::text_editor::{Action as EditorAction, Edit};
    use prev_pdf::annotation::{Annotation, Kind};
    use prev_pdf::geometry::Rect;

    let (_fixture, source) = open_form(0);
    let (_dir, mut window) = crate::pdf::window::tests::open_test_pdf();
    let mut note = Annotation::new("my-typed-grade", Kind::Note, Rect::new(40., 40., 64., 64.));
    note.contents = "Initial text".into();
    block_on(
        window
            .viewer()
            .unwrap()
            .handle
            .edit(0, prev_pdf::worker::Edit::Add(note.clone(), None)),
    )
    .unwrap()
    .unwrap();
    assert!(window.viewer_mut().unwrap().open_text(0, &note));
    let _ = window.update(Message::Edit(
        crate::pdf::viewer::editing::EditMessage::TextAction(EditorAction::SelectAll),
    ));
    let _ = window.update(Message::Edit(
        crate::pdf::viewer::editing::EditMessage::TextAction(EditorAction::Edit(Edit::Paste(
            std::sync::Arc::new("CHECKER GRADE 17/20".to_owned()),
        ))),
    ));
    window.sidebar = Some(Sidebar::Thumbnails);
    window.thumbnails_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 70.0,
        width: 145.0,
        height: 400.0,
    });
    let (task, others, accepted) = window.drop_in_checked(
        25.0,
        74.0,
        Dropped::Files(vec![source.path.clone()]),
        Action::Copy,
        false,
    );
    assert!(accepted && others.is_empty());
    let mut queue = vec![task];
    while let Some(next) = queue.pop() {
        if let Some(mut stream) = iced_runtime::task::into_stream(next) {
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    queue.push(window.update(message));
                }
            }
        }
    }
    let viewer = window.viewer().unwrap();
    assert_eq!(viewer.page_count(), 1 + SOURCE_PAGES);
    let all = block_on(viewer.handle.all_annotations()).unwrap().unwrap();
    let found = all
        .iter()
        .flat_map(|(_, annots)| annots)
        .find(|a| a.id == "my-typed-grade")
        .expect("grade note survives page insertion");
    assert_eq!(found.contents, "CHECKER GRADE 17/20");
}

#[test]
fn overlapping_pdf_drops_preserve_their_gaps_in_both_completion_orders() {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), check_drop_order);
}

fn check_drop_order() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::geometry::Size;

    fn drain(window: &mut PdfWindow, task: iced::Task<Message>) {
        let mut queue = vec![task];
        while let Some(next) = queue.pop() {
            if let Some(mut stream) = iced_runtime::task::into_stream(next) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(message) = action {
                        queue.push(window.update(message));
                    }
                }
            }
        }
    }

    for reverse in [false, true] {
        let (dir, mut window) = crate::pdf::window::tests::open_test_pdf();
        let make = |name: &str, width: f32| {
            let path = dir.path().join(name);
            let bitmap = Bitmap {
                width: 1,
                height: 1,
                pixels: vec![0, 90, 170, 255],
            };
            std::fs::write(
                &path,
                prev_pdf::image_page_document(&bitmap, Size::new(width, 300.0)).unwrap(),
            )
            .unwrap();
            path
        };
        let front_path = make("front.pdf", 215.0);
        let back_path = make("back.pdf", 275.0);
        window.sidebar = Some(Sidebar::Thumbnails);
        window.thumbnails_bounds.set(iced::Rectangle {
            x: 0.0,
            y: 60.0,
            width: 145.0,
            height: 460.0,
        });
        window.drag_over(Some((40.0, 65.0)));
        assert_eq!(window.dragging_gap(), Some(0));
        let (front, other, accepted) = window.drop_in_checked(
            40.0,
            65.0,
            Dropped::Files(vec![front_path]),
            Action::Copy,
            false,
        );
        assert!(accepted && other.is_empty());

        window.drag_over(Some((40.0, 450.0)));
        assert_eq!(window.dragging_gap(), Some(1));
        let (back, other, accepted) = window.drop_in_checked(
            40.0,
            450.0,
            Dropped::Files(vec![back_path]),
            Action::Copy,
            false,
        );
        assert!(accepted && other.is_empty());

        let ordered = if reverse {
            [back, front]
        } else {
            [front, back]
        };
        for task in ordered {
            let read = test_output(task);
            let next = window.update(read);
            drain(&mut window, next);
        }
        let save = window.save_everything();
        drain(&mut window, save);

        let widths: Vec<u32> = window
            .viewer()
            .unwrap()
            .info
            .page_sizes
            .iter()
            .map(|size| size.width as u32)
            .collect();
        assert_eq!(
            widths,
            [215, 200, 275],
            "reverse={reverse}: both drops must land at their own markers"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn expanded_fullscreen_allows_toolbar_context_menus() {
    let (_dir, mut window) = crate::pdf::window::tests::open_test_pdf();
    let _ = window.update(Message::ToggleMarkupBar);
    window.set_fullscreen(true);
    window.set_pointer_inside(true);
    let _row = window.toolbar_at(window.viewer().unwrap(), 2500.0);
    assert!(window.expanded_bar_shown.get());
    assert!(window.toolbar_context_available());
    assert!(window.markup_toolbar_context_available());
}

#[test]
fn slow_thumbnail_drop_overlapping_insert_from_file_preserves_f_o_b_order() {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), check_insert_order);
}

fn check_insert_order() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::geometry::Size;

    fn drain(window: &mut PdfWindow, task: iced::Task<Message>) {
        let mut queue = vec![task];
        while let Some(next) = queue.pop() {
            if let Some(mut stream) = iced_runtime::task::into_stream(next) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(message) = action {
                        queue.push(window.update(message));
                    }
                }
            }
        }
    }

    for reverse in [true, false] {
        let (dir, mut window) = crate::pdf::window::tests::open_test_pdf();
        let make = |name: &str, width: f32| {
            let path = dir.path().join(name);
            let bitmap = Bitmap {
                width: 1,
                height: 1,
                pixels: vec![0, 90, 170, 255],
            };
            std::fs::write(
                &path,
                prev_pdf::image_page_document(&bitmap, Size::new(width, 300.0)).unwrap(),
            )
            .unwrap();
            path
        };
        let front_path = make("front.pdf", 215.0);
        let back_path = make("back.pdf", 275.0);
        window.sidebar = Some(Sidebar::Thumbnails);
        window.thumbnails_bounds.set(iced::Rectangle {
            x: 0.0,
            y: 60.0,
            width: 145.0,
            height: 460.0,
        });
        window.drag_over(Some((40.0, 65.0)));
        assert_eq!(window.dragging_gap(), Some(0));
        let (front_drop, other, accepted) = window.drop_in_checked(
            40.0,
            65.0,
            Dropped::Files(vec![front_path]),
            Action::Copy,
            false,
        );
        assert!(accepted && other.is_empty());

        // While the front thumbnail drop is still reading, choose Insert from File…
        // (selected page O is still page 0, so its insertion point is 1, after O).
        let chooser_insert = window.update(Message::InsertChosen(Ok(vec![back_path])));

        let ordered = if reverse {
            [chooser_insert, front_drop]
        } else {
            [front_drop, chooser_insert]
        };
        for task in ordered {
            let read = test_output(task);
            let next = window.update(read);
            drain(&mut window, next);
        }
        let save = window.save_everything();
        drain(&mut window, save);

        let widths: Vec<u32> = window
            .viewer()
            .unwrap()
            .info
            .page_sizes
            .iter()
            .map(|size| size.width as u32)
            .collect();
        assert_eq!(
            widths,
            [215, 200, 275],
            "reverse={reverse}: Insert from File must stay after O while drop lands before O"
        );
    }
}

#[test]
fn left_edge_drag_auto_opens_pages_sidebar_inserts_between_specific_pages_and_markup_allows_pdf_overlay()
 {
    let dir = tempfile::tempdir().unwrap();
    let make_pdf = |name: &str, widths: &[f32]| {
        let path = dir.path().join(name);
        let bmp = prev_pdf::engine::Bitmap {
            width: 4,
            height: 4,
            pixels: vec![180; 64],
        };
        let first =
            prev_pdf::image_page_document(&bmp, prev_pdf::geometry::Size::new(widths[0], 160.0))
                .unwrap();
        let mut doc = MupdfEngine.open_bytes(&first).unwrap();
        for (i, &w) in widths.iter().enumerate().skip(1) {
            doc.insert_blank_page(i, prev_pdf::geometry::Size::new(w, 160.0))
                .unwrap();
        }
        std::fs::write(&path, doc.copy_whole().unwrap()).unwrap();
        path
    };
    let drain = |window: &mut PdfWindow, task: Task<Message>| {
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(message) = action {
                    let _ = window.update(message);
                }
            }
        }
    };

    // Host PDF has 4 distinct page widths: [200, 220, 240, 260].
    let host_path = make_pdf("host.pdf", &[200.0, 220.0, 240.0, 260.0]);
    let insert_path = make_pdf("inserted.pdf", &[333.0]);
    let (mut window, open) = PdfWindow::open(host_path);
    let _ = window.update(test_output(open));
    window.sidebar = None;
    window.canvas_bounds.set(iced::Rectangle::new(
        iced::Point::new(0.0, 54.0),
        iced::Size::new(960.0, 646.0),
    ));

    let pdf_drag = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };

    // 1. Even with Markup bar open, a dragged PDF shows the Two-Card Drop Overlay!
    window.markup_bar = true;
    let (add_card, _) = super::drop_card_bounds(window.canvas_bounds.get());
    let _ = window.drag_over_with_info(Some((add_card.center_x(), add_card.center_y())), pdf_drag);
    assert_eq!(
        window.canvas_drop_hover,
        Some(super::CanvasDropHover {
            card: Some(super::CanvasDropCard::AddToThisPdf),
            file_count: 1,
            page_count: None,
        }),
        "PDF drag must show the Two-Card Drop Overlay even when Markup bar is open"
    );

    // 2. Dragging near the left edge auto-opens the Pages thumbnail sidebar; leaving restores it!
    let _ = window.drag_over_with_info(Some((24.0, 140.0)), pdf_drag);
    assert_eq!(
        window.sidebar,
        Some(Sidebar::Thumbnails),
        "dragging a PDF onto the left edge must auto-reveal the Pages thumbnail sidebar"
    );
    let _ = window.drag_over_with_info(None, pdf_drag);
    assert_eq!(
        window.sidebar, None,
        "cancelling/leaving a drag after auto-opening the sidebar must restore the closed sidebar"
    );

    // 3. Re-enter left edge, position cursor between Page 2 and Page 3, snapshot target, and drop!
    let _ = window.drag_over_with_info(Some((24.0, 140.0)), pdf_drag);
    assert_eq!(window.sidebar, Some(Sidebar::Thumbnails));
    let thumbs = window.effective_thumbnails_bounds();
    window.thumbnails_bounds.set(thumbs);
    let w = window.thumbnail_width();
    let p0_h =
        crate::pdf::window::thumbnail_height(&window.viewer().unwrap().info.page_sizes[0], w)
            + crate::pdf::window::THUMBNAIL_SPACING;
    let p1_h =
        crate::pdf::window::thumbnail_height(&window.viewer().unwrap().info.page_sizes[1], w)
            + crate::pdf::window::THUMBNAIL_SPACING;
    let between_p2_and_p3_y = thumbs.y + p0_h + p1_h;
    let _ = window.drag_over_with_info(Some((40.0, between_p2_and_p3_y)), pdf_drag);
    assert_eq!(
        window.dragging_gap(),
        Some(2),
        "hovering between Page 2 and Page 3 must target gap 2"
    );
    let target = window.take_drop_target(40.0, between_p2_and_p3_y, false);
    assert_eq!(target, super::DropTarget::PagesGap(2));
    assert_eq!(
        window.sidebar,
        Some(Sidebar::Thumbnails),
        "dropping into a gap must keep the Pages sidebar visible so the inserted page is shown"
    );
    let (task, others, accepted) = window.drop_in_with_target(
        40.0,
        between_p2_and_p3_y,
        Dropped::Files(vec![insert_path]),
        Action::Copy,
        false,
        target,
    );
    assert!(accepted && others.is_empty());
    let read = test_output(task);
    let next = window.update(read);
    drain(&mut window, next);

    let widths: Vec<u32> = window
        .viewer()
        .unwrap()
        .info
        .page_sizes
        .iter()
        .map(|s| s.width as u32)
        .collect();
    assert_eq!(
        widths,
        [200, 220, 333, 240, 260],
        "dropped PDF must land directly between Page 2 and Page 3"
    );

    // Single ⌘Z Undo removes the inserted page cleanly.
    let undo = window
        .shortcut(crate::shortcuts::Action::Undo)
        .expect("undo");
    drain(&mut window, undo);
    let restored: Vec<u32> = window
        .viewer()
        .unwrap()
        .info
        .page_sizes
        .iter()
        .map(|s| s.width as u32)
        .collect();
    assert_eq!(restored, [200, 220, 240, 260]);
}

#[test]
fn edge_scroll_hover_and_release_at_same_point_inserts_into_displayed_gap() {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), check_edge_scroll_gap);
}

fn check_edge_scroll_gap() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::geometry::Size;

    fn drain(window: &mut PdfWindow, task: iced::Task<Message>) {
        let mut queue = vec![task];
        while let Some(next) = queue.pop() {
            if let Some(mut stream) = iced_runtime::task::into_stream(next) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(message) = action {
                        queue.push(window.update(message));
                    }
                }
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("twelve.pdf");
    let donor = dir.path().join("incoming.pdf");
    let make_pdf = |path: &std::path::Path, sizes: &[(f32, f32)]| {
        let bitmap = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![80, 120, 160, 255],
        };
        let first =
            prev_pdf::image_page_document(&bitmap, Size::new(sizes[0].0, sizes[0].1)).unwrap();
        let mut doc = MupdfEngine.open_bytes(&first).unwrap();
        for (i, &(w, h)) in sizes.iter().enumerate().skip(1) {
            doc.insert_blank_page(i, Size::new(w, h)).unwrap();
        }
        std::fs::write(path, doc.copy_whole().unwrap()).unwrap();
    };
    make_pdf(&host, &[(612.0, 792.0); 12]);
    make_pdf(&donor, &[(288.0, 355.0)]);

    let (mut window, open_task) = PdfWindow::open(host);
    let opened = test_output(open_task);
    let ready = window.update(opened);
    drain(&mut window, ready);

    window.sidebar = Some(Sidebar::Thumbnails);
    window.thumbnails_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 92.0,
        width: 240.0,
        height: 608.0,
    });
    window.canvas_bounds.set(iced::Rectangle {
        x: 240.0,
        y: 54.0,
        width: 760.0,
        height: 646.0,
    });
    window.thumbnails_view = (0.0, 608.0);

    let pdf_drag = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    // Hover inside the bottom edge-scroll band (y = 688 pt, within 44 pt of bottom 700 pt).
    let scroll_task = window.drag_over_with_info(Some((132.0, 688.0)), pdf_drag);
    let displayed_gap = window
        .dragging_gap()
        .expect("hovering over thumbnails must display an insertion gap");
    // Even though an edge-scroll task was queued, `thumbnails_view.0` has not
    // jumped ahead of the rendered scrollable, and releasing at the same point
    // MUST insert into the exact displayed gap.
    let _ = scroll_task;
    let target = window.take_drop_target(132.0, 688.0, false);
    assert_eq!(
        target,
        super::DropTarget::PagesGap(displayed_gap),
        "releasing at the same edge-scroll coordinates must match the displayed gap"
    );

    let (task, others, accepted) = window.drop_in_with_target(
        132.0,
        688.0,
        Dropped::Files(vec![donor]),
        Action::Copy,
        false,
        target,
    );
    assert!(accepted && others.is_empty());
    let read = test_output(task);
    let next = window.update(read);
    drain(&mut window, next);

    let sizes = &window.viewer().unwrap().info.page_sizes;
    assert_eq!(sizes.len(), 13);
    assert_eq!(
        sizes[displayed_gap].width.round() as u32,
        288,
        "incoming page must land at displayed gap {displayed_gap}"
    );
}

#[test]
fn sidebar_file_drag_edge_scroll_scales_smoothly_and_never_jumps_offset() {
    use iced::futures::{StreamExt, executor::block_on};
    use prev_pdf::geometry::Size;

    fn drain(window: &mut PdfWindow, task: iced::Task<Message>) {
        let mut queue = vec![task];
        while let Some(next) = queue.pop() {
            if let Some(mut stream) = iced_runtime::task::into_stream(next) {
                while let Some(action) = block_on(stream.next()) {
                    if let iced_runtime::Action::Output(message) = action {
                        queue.push(window.update(message));
                    }
                }
            }
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("sixty.pdf");
    let bitmap = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![120, 140, 160, 255],
    };
    let first = prev_pdf::image_page_document(&bitmap, Size::new(612.0, 792.0)).unwrap();
    let mut doc = MupdfEngine.open_bytes(&first).unwrap();
    for i in 1..60 {
        doc.insert_blank_page(i, Size::new(612.0, 792.0)).unwrap();
    }
    std::fs::write(&host, doc.copy_whole().unwrap()).unwrap();

    let (mut window, open_task) = PdfWindow::open(host);
    let opened = test_output(open_task);
    let ready = window.update(opened);
    drain(&mut window, ready);

    window.sidebar = Some(Sidebar::Thumbnails);
    window.thumbnails_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 92.0,
        width: 240.0,
        height: 608.0,
    });
    window.canvas_bounds.set(iced::Rectangle {
        x: 240.0,
        y: 54.0,
        width: 760.0,
        height: 646.0,
    });
    window.thumbnails_view = (200.0, 608.0);

    let pdf_drag = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };

    // Middle of sidebar: hovering shows an exact gap, does NOT trigger edge scroll,
    // and NEVER mutates thumbnails_view.0.
    let _ = window.drag_over_with_info(Some((120.0, 360.0)), pdf_drag);
    assert!(window.dragging_gap().is_some());
    assert!(!window.wants_thumb_drag_scroll());
    assert_eq!(window.thumbnails_view.0, 200.0);

    // Just inside the bottom 56 pt edge zone (y = 650, bottom = 700, depth = 6/56):
    // gentle slow precision step (< 6 pt), NOT a harsh 22 pt jump.
    let _ = window.drag_over_with_info(Some((120.0, 650.0)), pdf_drag);
    assert!(window.wants_thumb_drag_scroll());
    let gentle_target = window
        .thumb_scroll_target
        .expect("edge hover must schedule a smooth scroll target");
    let gentle_step = gentle_target - 200.0;
    assert!(
        gentle_step > 2.0 && gentle_step < 6.0,
        "inner edge scroll step should be gentle, got {gentle_step}"
    );
    assert_eq!(
        window.thumbnails_view.0, 200.0,
        "auto-scroll must never mutate thumbnails_view ahead of ThumbnailsScrolled"
    );

    // Deeper near bottom edge (y = 698): faster smooth cruise step (> gentle_step, <= 14 pt).
    window.thumb_scroll_target = None;
    window.thumb_scroll_hold = None;
    let _ = window.drag_over_with_info(Some((120.0, 698.0)), pdf_drag);
    let fast_target = window.thumb_scroll_target.unwrap();
    let fast_step = fast_target - 200.0;
    assert!(
        fast_step > gentle_step && fast_step <= 14.1,
        "outer edge step ({fast_step}) must exceed inner step ({gentle_step}) and stay bounded"
    );

    // Continuous 60 Hz tick advances smoothly even while cursor stays stationary.
    let _ = window.update(Message::ThumbDragScrollTick);
    let ticked_target = window.thumb_scroll_target.unwrap();
    assert!(ticked_target > fast_target);

    // Leaving sidebar clears all drag state cleanly.
    let _ = window.drag_over_with_info(None, pdf_drag);
    assert!(!window.wants_thumb_drag_scroll());
    assert!(window.dragging_gap().is_none());
}

/// Wish 186, Neon's wording: the join card's second line ("Moves it to
/// this window", "Moves all tabs to this window", or "This window" when
/// narrow) fits on one line inside the card at every window size, as its
/// title does.
#[test]
fn the_join_cards_lines_fit_it_at_every_size() {
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for file in crate::ui::font::files().chain(crate::ui::reading::fonts()) {
            system.load_font(file);
        }
    });
    let owned = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    for width in [300.0, 360.0, 420.0, 560.0, 756.0, 1100.0, 1512.0] {
        for height in [240.0, 320.0, 560.0, 982.0] {
            let card = DropCard::alone(iced::Rectangle::new(
                iced::Point::ORIGIN,
                iced::Size::new(width, height),
            ));
            let room = card.line_room();
            for (lines, titles) in [(JOIN_LINE, JOIN_TITLE), (JOIN_LINES, JOIN_TITLES)] {
                let line =
                    fitting_line(&owned(&lines), card.line_size, crate::ui::font::TEXT, room);
                assert!(
                    line_width(&line, card.line_size, crate::ui::font::TEXT) <= room,
                    "{width} × {height}: \"{line}\" is wider than the card's {room}"
                );
                let title = fitting_line(
                    &owned(&titles),
                    card.title_size,
                    crate::ui::reading::name_font(),
                    room,
                );
                assert!(
                    line_width(&title, card.title_size, crate::ui::reading::name_font()) <= room,
                    "{width} × {height}: \"{title}\" is wider than the card's {room}"
                );
            }
        }
    }
}

#[test]
fn pages_sidebar_every_thumbnail_half_and_gap_is_live_even_at_a_scrolled_edge() {
    let (_dir, mut pdf) = open_form(3);
    pdf.sidebar = Some(Sidebar::Thumbnails);
    let area = iced::Rectangle::new(Point::new(0., 96.), iced::Size::new(232., 576.));
    pdf.thumbnails_bounds.set(area);
    let info = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    let height = crate::pdf::window::thumbnail_height(
        &pdf.viewer().unwrap().info.page_sizes[0],
        pdf.thumbnail_width(),
    );
    let row = height + crate::pdf::window::THUMBNAIL_SPACING;
    for (offset, here, gap) in [
        (0., 1., 0),
        (0., 7. + 0.5 * height - 8., 0),
        (0., 7. + 0.5 * height + 8., 1),
        (0., row - 13., 1),
        (0., row + 9., 1),
        (3. * row - 56., 56., 3),
        (4. * row + 3., height - 7., 5),
        (
            row * SOURCE_PAGES as f32 - area.height,
            area.height - 1.,
            SOURCE_PAGES,
        ),
    ] {
        pdf.thumbnails_view = (offset, area.height);
        for x in [0.5, 14., 116., 226., 231.5] {
            let y = area.y + here;
            let _ = pdf.drag_over_with_info(Some((x, y)), info);
            assert_eq!(pdf.dragging_gap(), Some(gap), "offset {offset}, ({x},{y})");
            assert!(pdf.drop_overlay().is_none());
            assert_eq!(pdf.take_drop_target(x, y, false), DropTarget::PagesGap(gap));
        }
    }
    let _ = pdf.drag_over_with_info(None, info);
    assert!(
        !pdf.drops_on_pages(100., area.y - 14.),
        "keep the toolbar separate"
    );
}

#[test]
fn pages_sidebar_has_no_fading_cards_or_repeat_scroll_steps_from_mouse_updates() {
    let (_dir, mut pdf) = open_form(3);
    pdf.sidebar = Some(Sidebar::Thumbnails);
    let area = iced::Rectangle::new(Point::new(0., 96.), iced::Size::new(232., 576.));
    pdf.thumbnails_bounds.set(area);
    pdf.canvas_bounds.set(iced::Rectangle::new(
        Point::new(232., 54.),
        iced::Size::new(760., 618.),
    ));
    pdf.thumbnails_view = (360., area.height);
    let _ = pdf.window_drag_over(Some((511., 282.)), WindowCards::BOTH, false, 0.);
    assert!(pdf.drop_overlay().is_some());
    let _ = pdf.window_drag_over(Some((115., 668.)), WindowCards::BOTH, false, 0.);
    assert!(
        pdf.dragging_gap().is_some(),
        "show a line without any dwell"
    );
    assert!(
        pdf.drop_overlay().is_none(),
        "cards cannot fade over the insertion line"
    );
    let requested = pdf.thumb_scroll_target.unwrap();
    for _ in 0..20 {
        let _ = pdf.window_drag_over(Some((115., 668.)), WindowCards::BOTH, false, 0.);
    }
    assert_eq!(pdf.thumb_scroll_target, Some(requested));
    let _ = pdf.window_drag_over(Some((115., 101.)), WindowCards::BOTH, false, 0.);
    assert!(
        pdf.thumb_scroll_target.is_some_and(|n| n < 360.),
        "a direction reversal starts at the rendered position"
    );
    let _ = pdf.window_drag_over(None, WindowCards::BOTH, false, 0.);
    assert!(!pdf.wants_thumb_drag_scroll());
    assert!(pdf.dragging_gap().is_none());
}

#[test]
fn held_sidebar_edges_accelerate_for_files_and_pages_and_reset_at_the_middle_or_reversal() {
    use std::time::Duration;
    let _guard = THUMBNAIL_DRAG.lock().unwrap();
    for page in [false, true] {
        let (_dir, mut pdf) = open_form(0);
        pdf.sidebar = Some(Sidebar::Thumbnails);
        let area = iced::Rectangle::new(Point::new(0., 100.), iced::Size::new(232., 560.));
        pdf.thumbnails_bounds.set(area);
        pdf.thumbnails_view = (360., area.height);
        if page {
            let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 400.)));
            let _ = pdf.update(Message::ThumbnailPressed(1));
        }
        let hover = |pdf: &mut PdfWindow, y| {
            let _ = if page {
                pdf.update(Message::ThumbnailsViewportMoved(Point::new(
                    60.,
                    y - area.y,
                )))
            } else {
                pdf.drag_over_with_info(
                    Some((60., y)),
                    crate::dnd::DragPayloadInfo {
                        file_count: 1,
                        is_single_image: false,
                    },
                )
            };
        };
        hover(&mut pdf, 660.);
        assert!(pdf.wants_thumb_drag_scroll());
        let start = pdf.thumb_scroll_hold.as_ref().unwrap().start;
        let initial = pdf.thumb_scroll_target.unwrap() - 360.;
        assert_eq!(initial, 14.);
        // Use a simulated clock. Each pair ends in a 16 ms frame, even
        // after a late callback, so the distances are comparable.
        let mut previous = initial;
        for ms in [300, 600, 900, 1200, 1800] {
            let now = start + Duration::from_millis(ms);
            let _ = pdf.auto_scroll_thumbnails_for_drag(660., now - Duration::from_millis(16));
            let before = pdf.thumb_scroll_target.unwrap();
            hover(&mut pdf, 660.);
            assert_eq!(pdf.thumb_scroll_target, Some(before));
            let _ = pdf.auto_scroll_thumbnails_for_drag(660., now);
            let step = pdf.thumb_scroll_target.unwrap() - before;
            assert!(step <= 64.01);
            if ms <= 1200 {
                assert!(step > previous, "{ms} ms: {step} after {previous}");
            } else {
                assert!((step - 64.).abs() < 0.01);
            }
            previous = step;
        }
        assert!(pdf.thumb_drag_scroll_delta(610., 2.) < 6.);
        assert_eq!(pdf.thumbnails_view.0, 360.);
        hover(&mut pdf, 100.);
        assert_eq!(pdf.thumb_scroll_target, Some(360. - initial));
        assert_eq!(pdf.thumb_drag_scroll_delta(100., 2.), -64.);
        hover(&mut pdf, 360.);
        assert!(!pdf.wants_thumb_drag_scroll());
        assert!(pdf.thumb_scroll_hold.is_none() && pdf.thumb_scroll_target.is_none());
        hover(&mut pdf, 660.);
        assert_eq!(pdf.thumb_scroll_target, Some(360. + initial));
        if page {
            let _ = pdf.shortcut(crate::shortcuts::Action::Escape);
        } else {
            hover(&mut pdf, 360.);
            let gap = pdf.dragging_gap().unwrap();
            assert_eq!(
                pdf.take_drop_target(60., 360., false),
                DropTarget::PagesGap(gap)
            );
        }
        assert!(pdf.thumb_scroll_hold.is_none());
    }
}

#[test]
fn thumbnail_edges_ignore_noop_gaps_for_scrolling_and_stop_on_cancel_or_limits() {
    let _guard = THUMBNAIL_DRAG.lock().unwrap();
    let (_dir, mut pdf) = open_form(0);
    pdf.sidebar = Some(Sidebar::Thumbnails);
    let area = iced::Rectangle::new(Point::new(0., 100.), iced::Size::new(232., 560.));
    pdf.thumbnails_bounds.set(area);
    pdf.thumbnails_view = (0., area.height);
    let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 400.)));
    let _ = pdf.update(Message::ThumbnailPressed(1));
    let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 558.)));
    assert_eq!(
        pdf.dragging_gap(),
        None,
        "cannot drop directly after itself"
    );
    assert!(pdf.wants_thumb_drag_scroll());
    let _ = pdf.thumbnail_drag_moved_in_window(Point::new(60., 667.));
    assert!(pdf.wants_thumb_drag_scroll());
    let _ = pdf.shortcut(crate::shortcuts::Action::Escape);
    assert!(!pdf.wants_thumb_drag_scroll());
    assert!(pdf.thumb_scroll_target.is_none());
    assert!(!pdf.wants_release());
    let info = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    for (y, limit) in [(93., 0.), (667., pdf.thumbnail_scroll_limit())] {
        pdf.thumbnails_view.0 = limit;
        let _ = pdf.drag_over_with_info(Some((60., y)), info);
        assert!(pdf.sidebar_drop_gap().is_some());
        assert!(!pdf.wants_thumb_drag_scroll());
        let _ = pdf.drag_over_with_info(None, info);
        pdf.thumbnails_view.0 = 300.;
        let _ = pdf.drag_over_with_info(Some((60., y)), info);
        assert!(pdf.wants_thumb_drag_scroll());
        let _ = pdf.drag_over_with_info(None, info);
        assert!(!pdf.wants_thumb_drag_scroll());
        assert!(pdf.sidebar_drop_gap().is_none());
        assert!(iced_runtime::task::into_stream(pdf.tick_thumb_drag_scroll()).is_none());
    }
    assert!(!pdf.drops_on_pages(233., 667.));
    assert!(!pdf.drops_on_pages(60., 675.));
}

#[test]
fn leaving_either_card_clears_the_choice_in_both_layouts() {
    let (_dir, mut pdf) = open_form(0);
    let info = crate::dnd::DragPayloadInfo {
        file_count: 1,
        is_single_image: false,
    };
    for width in [288., 940.] {
        let canvas = iced::Rectangle::new(Point::new(80., 68.), iced::Size::new(width, 548.));
        pdf.canvas_bounds.set(canvas);
        let (add, open) = drop_card_bounds(canvas);
        for (bounds, card) in [
            (add, CanvasDropCard::AddToThisPdf),
            (open, CanvasDropCard::OpenInNewTab),
        ] {
            let hit = (bounds.center_x(), bounds.center_y());
            let blank = (bounds.x - 1., bounds.center_y());
            let _ = pdf.drag_over_with_info(Some(hit), info);
            assert_eq!(pdf.canvas_drop_hover.unwrap().card, Some(card));
            let _ = pdf.drag_over_with_info(Some(blank), info);
            assert_eq!(pdf.canvas_drop_hover.unwrap().card, None);
            assert_eq!(
                pdf.take_drop_target(blank.0, blank.1, false),
                DropTarget::Cancel
            );
            let _ = pdf.window_drag_over(Some(hit), WindowCards::BOTH, true, 1.);
            let _ = pdf.window_drag_over(Some(blank), WindowCards::BOTH, false, 0.);
            assert_eq!(pdf.canvas_drop_hover.unwrap().card, None);
            assert_eq!(pdf.window_drop_target(blank.0, blank.1), None);
            let _ = pdf.drag_over_with_info(Some(hit), info);
            let _ = pdf.drag_over_with_info(None, info);
            assert!(pdf.canvas_drop_hover.is_none() && pdf.sidebar_drop_gap().is_none());
        }
    }
}
