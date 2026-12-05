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
    assert!(iced_runtime::task::into_stream(window.pages_drag_ready(pages, result)).is_none());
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
    window.thumbnail_drag_moved_in_window(window.sidebar_width.value + 1.);
    assert!(window.dragging_gap().is_none(), "outside the sidebar");
    assert!(iced_runtime::task::into_stream(window.update(Message::ThumbnailsReleased)).is_none());
    assert_eq!(window.edits(), 0);
    assert!(!drag::watching_pointer());
}
