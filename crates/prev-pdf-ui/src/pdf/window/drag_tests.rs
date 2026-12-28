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

mod sidebar_move_tests;

const SOURCE_PAGES: usize = 9;
const PDF_DRAG: crate::dnd::DragPayloadInfo = crate::dnd::DragPayloadInfo {
    file_count: 1,
    is_single_image: false,
};
static THUMBNAIL_DRAG: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn open_form(graded_page: usize) -> (tempfile::TempDir, PdfWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Gr\u{2068}ades\u{2069}:.pdf");
    let kids = (0..SOURCE_PAGES)
        .map(|p| format!("{} 0 R", 5 + p * 2))
        .collect::<Vec<_>>()
        .join(" ");
    let field_page = 5 + graded_page * 2;
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv 3 0 R >> >> >> >>".to_vec(),
        format!("<< /Type /Pages /Count {SOURCE_PAGES} /Kids [{kids}] >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (grade) /Rect [72 620 300 644] /DA (/Helv 12 Tf 0 g) /V (Draft) /P {field_page} 0 R /F 4 >>").into_bytes(),
    ];
    for page in 0..SOURCE_PAGES {
        let annots = if page == graded_page {
            format!("/Annots [4 0 R {} 0 R]", 5 + SOURCE_PAGES * 2)
        } else {
            String::new()
        };
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R /Resources << /Font << /Helv 3 0 R >> >> {annots} >>", 6 + page * 2).into_bytes());
        objects.push(fixture::stream_object(
            "",
            format!("BT /Helv 24 Tf 72 700 Td (Source page {}) Tj ET", page + 1).as_bytes(),
        ));
    }
    objects.push(b"<< /Type /Annot /Subtype /Text /Rect [72 550 92 570] /NM (grade-note) /Contents (Draft note) >>".to_vec());
    std::fs::write(&path, fixture::assemble_pdf(&objects)).unwrap();
    let (mut w, open) = PdfWindow::open(path);
    let _ = w.update(test_output(open));
    (dir, w)
}

fn make_sized_pdf(path: &Path, sizes: &[(f32, f32)]) {
    let bmp = Bitmap {
        width: 1,
        height: 1,
        pixels: vec![80, 120, 160, 255],
    };
    let first =
        prev_pdf::image_page_document(&bmp, prev_pdf::geometry::Size::new(sizes[0].0, sizes[0].1))
            .unwrap();
    let mut doc = MupdfEngine.open_bytes(&first).unwrap();
    for (i, &(w, h)) in sizes.iter().enumerate().skip(1) {
        doc.insert_blank_page(i, prev_pdf::geometry::Size::new(w, h))
            .unwrap();
    }
    std::fs::write(path, doc.copy_whole().unwrap()).unwrap();
}

fn horizontal_drag(window: &mut PdfWindow, pages: &[usize]) {
    for (i, &page) in pages.iter().enumerate() {
        window.set_modifiers(if i == 0 {
            Modifiers::empty()
        } else {
            Modifiers::LOGO
        });
        let _ = window.update(Message::ThumbnailPressed(page));
        let _ = window.update(Message::ThumbnailsReleased);
    }
    let hold_cmd = pages.windows(2).any(|p| p[1] != p[0] + 1);
    window.set_modifiers(if hold_cmd {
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
    assert!(
        window.is_dragged(pages[0]) && drag::watching_pointer() && window.dragging_gap().is_none()
    );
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

fn deliver_once(window: &mut PdfWindow, task: Task<Message>, required: Option<&str>) {
    let Some(mut stream) = iced_runtime::task::into_stream(task) else {
        if let Some(action) = required {
            panic!("missing {action}");
        }
        return;
    };
    while let Some(action) = block_on(stream.next()) {
        if let iced_runtime::Action::Output(msg) = action {
            let _ = window.update(msg);
        }
    }
}

fn drain_tasks(window: &mut PdfWindow, task: iced::Task<Message>) {
    let mut queue = vec![task];
    while let Some(next) = queue.pop() {
        if let Some(mut stream) = iced_runtime::task::into_stream(next) {
            while let Some(action) = block_on(stream.next()) {
                if let iced_runtime::Action::Output(msg) = action {
                    queue.push(window.update(msg));
                }
            }
        }
    }
}

fn page_widths(w: &PdfWindow) -> Vec<u32> {
    w.viewer()
        .unwrap()
        .info
        .page_sizes
        .iter()
        .map(|s| s.width as u32)
        .collect()
}

fn open_scroll_window(host: std::path::PathBuf) -> PdfWindow {
    let (mut w, open) = PdfWindow::open(host);
    let ready = w.update(test_output(open));
    drain_tasks(&mut w, ready);
    w.sidebar = Some(Sidebar::Thumbnails);
    w.thumbnails_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 92.0,
        width: 240.0,
        height: 608.0,
    });
    w.canvas_bounds.set(iced::Rectangle {
        x: 240.0,
        y: 54.0,
        width: 760.0,
        height: 646.0,
    });
    w
}

#[test]
fn horizontal_page_drags_write_exact_pages_live_grades_and_refuse_unreadable() {
    let _drag = THUMBNAIL_DRAG.lock().unwrap();
    for (pages, name) in [
        (&[0][..], "Grades- page 1.pdf"),
        (&[1, 2, 3], "Grades- pages 2-4.pdf"),
        (&[0, 2, 4], "Grades- pages 1, 3, 5.pdf"),
        (&[0, 2, 4, 6, 8], "Grades- (5 pages).pdf"),
    ] {
        let (_dir, mut w) = open_form(pages[0]);
        let source = MupdfEngine.open(&w.path).unwrap();
        let field = source.fields(pages[0]).unwrap().pop().unwrap();
        let note = source.annotations(pages[0]).unwrap().pop().unwrap();
        assert!(field.value == "Draft" && note.contents == "Draft note");
        let edit = &mut w.viewer_mut().unwrap().edit;
        edit.field = Some(FieldEdit {
            field,
            page: pages[0],
            value: "Final grade".into(),
        });
        edit.text = Some(TextEdit {
            page: pages[0],
            annotation: note,
            content: iced::widget::text_editor::Content::with_text("Graded with feedback"),
            runs: vec![],
            fresh: false,
            title: String::new(),
        });
        horizontal_drag(&mut w, pages);
        let (exported, file) = prepared(w.drag_pages_out());
        assert!(
            !drag::watching_pointer()
                && !w.is_dragged(pages[0])
                && w.viewer().unwrap().edit.field.is_none()
                && w.viewer().unwrap().edit.text.is_none()
                && exported == pages
        );
        let file = file.unwrap();
        assert!(
            file.path.file_name().unwrap() == name
                && std::fs::read(&file.path).unwrap() == file.bytes
        );
        let copy = MupdfEngine.open(&file.path).unwrap();
        assert!(!copy.was_repaired() && copy.page_count().unwrap() == pages.len());
        for (i, &page) in pages.iter().enumerate() {
            assert!(
                !copy
                    .display(i)
                    .unwrap()
                    .search(&format!("Source page {}", page + 1))
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(
            copy.fields(0).unwrap()[0].value == "Final grade"
                && copy.annotations(0).unwrap()[0].contents == "Graded with feedback"
        );
        assert!(
            std::process::Command::new("qpdf")
                .args(["--check"])
                .arg(&file.path)
                .output()
                .unwrap()
                .status
                .success()
        );
        let poppler = std::process::Command::new("pdftotext")
            .arg(&file.path)
            .arg("-")
            .output()
            .unwrap();
        assert!(poppler.status.success());
        let text = String::from_utf8(poppler.stdout).unwrap();
        let tp: Vec<_> = text.split_terminator('\x0c').collect();
        assert!(tp.len() == pages.len() && tp[0].contains("Final grade"));
        for (t, &p) in tp.iter().zip(pages) {
            assert_eq!(
                t.lines().find(|l| l.starts_with("Source page ")),
                Some(format!("Source page {}", p + 1).as_str())
            );
        }
        w.set_outgoing_pages(exported);
        assert!(iced_runtime::task::into_stream(w.drag_ended(Some(Action::Copy))).is_none());
        assert!(
            w.viewer().unwrap().page_count() == SOURCE_PAGES
                && source.page_count().unwrap() == SOURCE_PAGES
        );
        std::fs::remove_dir_all(file.path.parent().unwrap()).unwrap();
    }

    // Unreadable readback refuses to start a drag and posts notice.
    struct DamagedReadback;
    impl Engine for DamagedReadback {
        fn open(&self, path: &Path) -> PdfResult<Box<dyn Document>> {
            MupdfEngine.open(path)
        }
        fn open_bytes(&self, _: &[u8]) -> PdfResult<Box<dyn Document>> {
            MupdfEngine.open_bytes(b"damaged PDF bytes")
        }
    }
    let (_d2, mut w) = open_form(0);
    let (handle, opened) = DocumentHandle::open(Arc::new(DamagedReadback), w.path.clone());
    flatten(block_on(opened)).unwrap();
    w.viewer_mut().unwrap().handle = handle;
    for msg in [
        Message::ThumbnailPressed(0),
        Message::ThumbnailsViewportMoved(Point::new(50., 80.)),
        Message::ThumbnailsMoved(Point::new(50., 80.)),
        Message::ThumbnailsViewportMoved(Point::new(50., 100.)),
        Message::ThumbnailsMoved(Point::new(50., 100.)),
    ] {
        let _ = w.update(msg);
    }
    let (pages, result) = prepared(w.drag_pages_out());
    assert!(
        result.is_err()
            && iced_runtime::task::into_stream(w.pages_drag_ready(
                pages,
                result,
                &iced::Theme::Light
            ))
            .is_none()
    );
    assert!(
        w.notice() == Some("Could not drag the pages: the copy did not come out as it should")
            && !w.take_drag_started()
            && w.outgoing_page_count().is_none()
    );
}

#[test]
fn thumbnail_reorder_intent_escape_and_sidebar_photo_and_overlay_drops() {
    use iced::widget::text_editor::{Action as EditorAction, Edit};
    use prev_pdf::{
        annotation::{Annotation, Kind},
        geometry::Rect,
    };

    // 1. Reorder needs vertical intent, ignores own gap / sidebar exit, and Escape clears cleanly.
    {
        let _guard = THUMBNAIL_DRAG.lock().unwrap();
        let (_dir, mut w) = open_form(0);
        let _ = w.update(Message::ShowSidebar(Some(Sidebar::Thumbnails)));
        let pos = |w: &mut PdfWindow, x, y, ly| {
            let _ = w.update(Message::ThumbnailsViewportMoved(Point::new(x, y)));
            let _ = w.update(Message::ThumbnailsMoved(Point::new(x, ly)));
        };
        pos(&mut w, 40., 40., 40.);
        let _ = w.update(Message::ThumbnailPressed(0));
        pos(&mut w, 40., 57., 600.);
        assert!(!w.reordering_thumbnails());
        pos(&mut w, 64., 64., 600.);
        assert!(!w.reordering_thumbnails());
        pos(&mut w, 40., 58., 600.);
        assert!(w.reordering_thumbnails() && w.dragging_gap().is_some_and(|g| g > 1));
        pos(&mut w, 40., 58., 0.);
        assert!(w.dragging_gap().is_none());
        pos(&mut w, 40., 58., 600.);
        let _ = w.thumbnail_drag_moved_in_window(Point::new(w.sidebar_width.value + 1., 150.));
        assert!(
            w.dragging_gap().is_none()
                && iced_runtime::task::into_stream(w.update(Message::ThumbnailsReleased)).is_none()
        );
        assert!(w.edits() == 0 && !drag::watching_pointer());

        let _ = w.update(Message::ThumbnailsViewportMoved(Point::new(50., 60.)));
        let _ = w.update(Message::ThumbnailPressed(0));
        let _ = w.update(Message::ThumbnailsViewportMoved(Point::new(50., 90.)));
        let _ = w.update(Message::ThumbnailsMoved(Point::new(50., 700.)));
        assert!(w.is_dragged(0) && w.dragging_gap().is_some());
        let started = w.viewer().unwrap().edits_sent();
        assert!(w.shortcut(crate::shortcuts::Action::Escape).is_some());
        assert!(
            !w.wants_release()
                && !drag::watching_pointer()
                && !w.is_dragged(0)
                && w.dragging_gap().is_none()
        );
        let _ = w.update(Message::ThumbnailsReleased);
        assert_eq!(w.viewer().unwrap().edits_sent(), started);
    }

    // 2. Drop on thumbnail sidebar or with Control inserts pages; toolbar drop opens in new tab.
    let (_fixture, source) = open_form(0);
    for (x, control, gap) in [(25.0, false, 0), (410.0, true, 1)] {
        let (_dir, mut w) = crate::pdf::window::tests::open_test_pdf();
        w.sidebar = Some(Sidebar::Thumbnails);
        w.thumbnails_bounds.set(iced::Rectangle {
            x: 0.0,
            y: 70.0,
            width: 145.0,
            height: 400.0,
        });
        let (tb, paths, acc) = w.drop_in_checked(
            25.0,
            20.0,
            Dropped::Files(vec![source.path.clone()]),
            Action::Copy,
            false,
        );
        assert!(
            acc && iced_runtime::task::into_stream(tb).is_none()
                && paths == std::slice::from_ref(&source.path)
        );
        w.drag_over(Some((x, 74.0)));
        if !control {
            assert_eq!(w.dragging_gap(), Some(gap));
        }
        let (task, others, acc) = w.drop_in_checked(
            x,
            74.0,
            Dropped::Files(vec![source.path.clone()]),
            Action::Copy,
            control,
        );
        assert!(acc && others.is_empty() && w.pending_inserts.last().unwrap().gap == Some(gap));
        let read = test_output(task);
        assert!(matches!(read, Message::InsertRead(_, Ok(_))));
        let ins = w.update(read);
        deliver_once(&mut w, ins, Some("insert task"));
        assert_eq!(w.viewer().unwrap().page_count(), 1 + SOURCE_PAGES);
    }

    // 3. Two-card overlay: right opens new tab, left combines multiple files into one undoable insert.
    let (_dir, mut w) = crate::pdf::window::tests::open_test_pdf();
    let extra = tempfile::tempdir().unwrap();
    let (pdf_a, png_b) = (
        extra.path().join("part-a.pdf"),
        extra.path().join("photo-b.png"),
    );
    make_sized_pdf(&pdf_a, &[(612.0, 792.0); 2]);
    ::image::RgbaImage::from_pixel(32, 32, ::image::Rgba([80, 120, 180, 255]))
        .save(&png_b)
        .unwrap();
    w.sidebar = None;
    let canvas = iced::Rectangle::new(Point::ORIGIN, iced::Size::new(900.0, 640.0));
    w.canvas_bounds.set(canvas);
    let (add_card, open_card) = super::drop_card_bounds(canvas);
    w.set_canvas_drop_preview(Some((open_card.center_x(), open_card.center_y())), 2);
    assert_eq!(
        w.canvas_drop_hover,
        Some(CanvasDropHover {
            card: Some(CanvasDropCard::OpenInNewTab),
            file_count: 2,
            page_count: None
        })
    );
    let (_, opened, acc) = w.drop_in_checked(
        open_card.center_x(),
        open_card.center_y(),
        Dropped::Files(vec![pdf_a.clone(), png_b.clone()]),
        Action::Copy,
        false,
    );
    assert!(
        acc && opened == vec![pdf_a.clone(), png_b.clone()]
            && w.viewer().unwrap().page_count() == 1
    );
    w.set_canvas_drop_preview(Some((add_card.center_x(), add_card.center_y())), 2);
    assert_eq!(
        w.canvas_drop_hover,
        Some(CanvasDropHover {
            card: Some(CanvasDropCard::AddToThisPdf),
            file_count: 2,
            page_count: None
        })
    );
    let (task, others, acc) = w.drop_in_checked(
        add_card.center_x(),
        add_card.center_y(),
        Dropped::Files(vec![pdf_a, png_b]),
        Action::Copy,
        false,
    );
    assert!(acc && others.is_empty());
    let read = test_output(task);
    assert!(matches!(read, Message::InsertRead(_, Ok(ref docs)) if docs.len() == 1));
    let ins = w.update(read);
    deliver_once(&mut w, ins, Some("insert task"));
    assert_eq!(w.viewer().unwrap().page_count(), 4);
    let undo = w.shortcut(crate::shortcuts::Action::Undo).unwrap();
    deliver_once(&mut w, undo, Some("undo task"));
    assert_eq!(w.viewer().unwrap().page_count(), 1);

    // 4. Photo/raw-image drop edits only while Markup bar is open; thumbnail drop commits open note first.
    let (dir, mut w) = crate::pdf::window::tests::open_test_pdf();
    let img_path = dir.path().join("photo.png");
    ::image::RgbaImage::from_pixel(5, 5, ::image::Rgba([41, 49, 61, 255]))
        .save(&img_path)
        .unwrap();
    w.sidebar = None;
    w.canvas_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 0.0,
        width: 300.0,
        height: 400.0,
    });
    assert!(w.document_point(90.0, 90.0).is_some());
    for markup in [false, true] {
        w.markup_bar = markup;
        let (task, others, acc) = w.drop_in_checked(
            90.0,
            90.0,
            Dropped::Files(vec![img_path.clone()]),
            Action::Copy,
            false,
        );
        assert!(acc);
        if markup {
            assert!(others.is_empty());
            let decoded = test_output(task);
            assert!(matches!(decoded, Message::DroppedImage(Some(_), _)));
            let edit = w.update(decoded);
            deliver_once(&mut w, edit, None);
            assert!(w.viewer().unwrap().selected_annotation().is_some());
        } else {
            assert!(
                others == std::slice::from_ref(&img_path)
                    && iced_runtime::task::into_stream(task).is_none()
                    && w.viewer().unwrap().selected_annotation().is_none()
            );
        }
    }
    let raw = Bitmap {
        width: 4,
        height: 4,
        pixels: vec![255; 64],
    };
    w.markup_bar = false;
    let (t, o, a) = w.drop_in_checked(90.0, 90.0, Dropped::Image(raw.clone()), Action::Copy, false);
    assert!(!a && o.is_empty() && iced_runtime::task::into_stream(t).is_none());
    w.markup_bar = true;
    let (t, o, a) = w.drop_in_checked(90.0, 90.0, Dropped::Image(raw), Action::Copy, false);
    assert!(a && o.is_empty());
    deliver_once(&mut w, t, None);
    assert!(w.viewer().unwrap().selected_annotation().is_some());

    let (_d3, mut w) = crate::pdf::window::tests::open_test_pdf();
    let mut note = Annotation::new("my-typed-grade", Kind::Note, Rect::new(40., 40., 64., 64.));
    note.contents = "Initial text".into();
    block_on(
        w.viewer()
            .unwrap()
            .handle
            .edit(0, prev_pdf::worker::Edit::Add(note.clone(), None)),
    )
    .unwrap()
    .unwrap();
    assert!(w.viewer_mut().unwrap().open_text(0, &note));
    let _ = w.update(Message::Edit(
        crate::pdf::viewer::editing::EditMessage::TextAction(EditorAction::SelectAll),
    ));
    let _ = w.update(Message::Edit(
        crate::pdf::viewer::editing::EditMessage::TextAction(EditorAction::Edit(Edit::Paste(
            Arc::new("CHECKER GRADE 17/20".into()),
        ))),
    ));
    w.sidebar = Some(Sidebar::Thumbnails);
    w.thumbnails_bounds.set(iced::Rectangle {
        x: 0.0,
        y: 70.0,
        width: 145.0,
        height: 400.0,
    });
    let (task, others, acc) = w.drop_in_checked(
        25.0,
        74.0,
        Dropped::Files(vec![source.path.clone()]),
        Action::Copy,
        false,
    );
    assert!(acc && others.is_empty());
    drain_tasks(&mut w, task);
    assert_eq!(w.viewer().unwrap().page_count(), 1 + SOURCE_PAGES);
    let all = block_on(w.viewer().unwrap().handle.all_annotations())
        .unwrap()
        .unwrap();
    assert_eq!(
        all.iter()
            .flat_map(|(_, a)| a)
            .find(|a| a.id == "my-typed-grade")
            .unwrap()
            .contents,
        "CHECKER GRADE 17/20"
    );

    {
        let (_d4, mut w) = crate::pdf::window::tests::open_test_pdf();
        let _ = w.update(Message::ToggleMarkupBar);
        w.set_fullscreen(true);
        w.set_pointer_inside(true);
        let _ = w.toolbar_at(w.viewer().unwrap(), 2500.0);
        assert!(
            w.expanded_bar_shown.get()
                && w.toolbar_context_available()
                && w.markup_toolbar_context_available()
        );
    }
}

#[test]
fn overlapping_drops_and_insert_from_file_preserve_exact_gaps() {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), || {
        for (insert_file, orders) in [(false, [false, true]), (true, [true, false])] {
            for reverse in orders {
                let (dir, mut w) = crate::pdf::window::tests::open_test_pdf();
                let _ = w.set_live_text_enabled(false);
                let (front_p, back_p) = (dir.path().join("front.pdf"), dir.path().join("back.pdf"));
                make_sized_pdf(&front_p, &[(215.0, 300.0)]);
                make_sized_pdf(&back_p, &[(275.0, 300.0)]);
                w.sidebar = Some(Sidebar::Thumbnails);
                w.thumbnails_bounds.set(iced::Rectangle {
                    x: 0.0,
                    y: 60.0,
                    width: 145.0,
                    height: 460.0,
                });
                w.drag_over(Some((40.0, 65.0)));
                assert_eq!(w.dragging_gap(), Some(0));
                let (front, o, a) = w.drop_in_checked(
                    40.0,
                    65.0,
                    Dropped::Files(vec![front_p]),
                    Action::Copy,
                    false,
                );
                assert!(a && o.is_empty());
                let back = if insert_file {
                    w.update(Message::InsertChosen(Ok(vec![back_p])))
                } else {
                    w.drag_over(Some((40.0, 450.0)));
                    assert_eq!(w.dragging_gap(), Some(1));
                    let (b, o, a) = w.drop_in_checked(
                        40.0,
                        450.0,
                        Dropped::Files(vec![back_p]),
                        Action::Copy,
                        false,
                    );
                    assert!(a && o.is_empty());
                    b
                };
                for task in if reverse {
                    [back, front]
                } else {
                    [front, back]
                } {
                    let read = test_output(task);
                    let next = w.update(read);
                    drain_tasks(&mut w, next);
                }
                let save = w.save_everything();
                drain_tasks(&mut w, save);
                assert_eq!(
                    page_widths(&w),
                    [215, 200, 275],
                    "insert={insert_file} rev={reverse}"
                );
            }
        }

        // Edge-scroll hover + release at same coordinates inserts into displayed gap.
        let dir = tempfile::tempdir().unwrap();
        let (host, donor) = (
            dir.path().join("twelve.pdf"),
            dir.path().join("incoming.pdf"),
        );
        make_sized_pdf(&host, &[(612.0, 792.0); 12]);
        make_sized_pdf(&donor, &[(288.0, 355.0)]);
        let mut w = open_scroll_window(host);
        w.thumbnails_view = (0.0, 608.0);
        let _ = w.drag_over_with_info(Some((132.0, 688.0)), PDF_DRAG);
        let gap = w.dragging_gap().unwrap();
        let target = w.take_drop_target(132.0, 688.0, false);
        assert_eq!(target, DropTarget::PagesGap(gap));
        let (task, o, a) = w.drop_in_with_target(
            132.0,
            688.0,
            Dropped::Files(vec![donor]),
            Action::Copy,
            false,
            target,
        );
        assert!(a && o.is_empty());
        let read = test_output(task);
        let next = w.update(read);
        drain_tasks(&mut w, next);
        let sizes = &w.viewer().unwrap().info.page_sizes;
        assert!(sizes.len() == 13 && sizes[gap].width.round() as u32 == 288);
    });
}

#[test]
fn left_edge_auto_open_sidebar_scroll_acceleration_and_card_clearing() {
    use std::time::Duration;

    // 1. Left-edge PDF drag auto-opens Pages sidebar, inserts between Page 2 & 3, and undoes cleanly.
    let dir = tempfile::tempdir().unwrap();
    let (host, ins) = (dir.path().join("host.pdf"), dir.path().join("inserted.pdf"));
    make_sized_pdf(
        &host,
        &[(200., 160.), (220., 160.), (240., 160.), (260., 160.)],
    );
    make_sized_pdf(&ins, &[(333., 160.)]);
    let (mut w, open) = PdfWindow::open(host);
    let _ = w.update(test_output(open));
    // These pages have no words, so the Mac's text recognition would start.
    let _ = w.set_live_text_enabled(false);
    w.sidebar = None;
    w.canvas_bounds.set(iced::Rectangle::new(
        Point::new(0.0, 54.0),
        iced::Size::new(960.0, 646.0),
    ));
    w.markup_bar = true;
    let (add_card, _) = super::drop_card_bounds(w.canvas_bounds.get());
    let _ = w.drag_over_with_info(Some((add_card.center_x(), add_card.center_y())), PDF_DRAG);
    assert_eq!(
        w.canvas_drop_hover,
        Some(CanvasDropHover {
            card: Some(CanvasDropCard::AddToThisPdf),
            file_count: 1,
            page_count: None
        })
    );
    let _ = w.drag_over_with_info(Some((24.0, 140.0)), PDF_DRAG);
    assert_eq!(w.sidebar, Some(Sidebar::Thumbnails));
    let _ = w.drag_over_with_info(None, PDF_DRAG);
    assert_eq!(w.sidebar, None);
    let _ = w.drag_over_with_info(Some((24.0, 140.0)), PDF_DRAG);
    let thumbs = w.effective_thumbnails_bounds();
    w.thumbnails_bounds.set(thumbs);
    let tw = w.thumbnail_width();
    let h0 = crate::pdf::window::thumbnail_height(&w.viewer().unwrap().info.page_sizes[0], tw)
        + crate::pdf::window::THUMBNAIL_SPACING;
    let h1 = crate::pdf::window::thumbnail_height(&w.viewer().unwrap().info.page_sizes[1], tw)
        + crate::pdf::window::THUMBNAIL_SPACING;
    let between = thumbs.y + h0 + h1;
    let _ = w.drag_over_with_info(Some((40.0, between)), PDF_DRAG);
    assert_eq!(w.dragging_gap(), Some(2));
    let target = w.take_drop_target(40.0, between, false);
    assert!(target == DropTarget::PagesGap(2) && w.sidebar == Some(Sidebar::Thumbnails));
    let (task, o, a) = w.drop_in_with_target(
        40.0,
        between,
        Dropped::Files(vec![ins]),
        Action::Copy,
        false,
        target,
    );
    assert!(a && o.is_empty());
    let read = test_output(task);
    let next = w.update(read);
    deliver_once(&mut w, next, None);
    assert_eq!(page_widths(&w), [200, 220, 333, 240, 260]);
    let undo = w.shortcut(crate::shortcuts::Action::Undo).unwrap();
    deliver_once(&mut w, undo, None);
    assert_eq!(page_widths(&w), [200, 220, 240, 260]);

    // 2. A 60-page sidebar's edge scroll scales without moving thumbnails_view.0.
    let sixty = dir.path().join("sixty.pdf");
    make_sized_pdf(&sixty, &[(612.0, 792.0); 60]);
    let mut sw = open_scroll_window(sixty);
    sw.thumbnails_view = (200.0, 608.0);
    let _ = sw.drag_over_with_info(Some((120.0, 360.0)), PDF_DRAG);
    assert!(
        sw.dragging_gap().is_some()
            && !sw.wants_thumb_drag_scroll()
            && sw.thumbnails_view.0 == 200.0
    );
    let _ = sw.drag_over_with_info(Some((120.0, 650.0)), PDF_DRAG);
    let gentle = sw.thumb_scroll_target.unwrap() - 200.0;
    assert!(
        sw.wants_thumb_drag_scroll()
            && gentle > 2.0
            && gentle < 6.0
            && sw.thumbnails_view.0 == 200.0
    );
    (sw.thumb_scroll_target, sw.thumb_scroll_hold) = (None, None);
    let _ = sw.drag_over_with_info(Some((120.0, 698.0)), PDF_DRAG);
    let fast_target = sw.thumb_scroll_target.unwrap();
    let fast = fast_target - 200.0;
    assert!(fast > gentle && fast <= 14.1);
    let _ = sw.update(Message::ThumbDragScrollTick);
    assert!(sw.thumb_scroll_target.unwrap() > fast_target);
    let _ = sw.drag_over_with_info(None, PDF_DRAG);
    assert!(!sw.wants_thumb_drag_scroll() && sw.dragging_gap().is_none());

    // 3. Join-card line fitting, live thumbnail halves/gaps, no fading cards over sidebar, card clearing.
    static FONTS: std::sync::Once = std::sync::Once::new();
    FONTS.call_once(|| {
        let mut sys = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for f in crate::ui::font::files().chain(crate::ui::reading::fonts()) {
            sys.load_font(f);
        }
    });
    let owned = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
    for width in [300.0, 360.0, 420.0, 560.0, 756.0, 1100.0, 1512.0] {
        for height in [240.0, 320.0, 560.0, 982.0] {
            let card = DropCard::alone(iced::Rectangle::new(
                Point::ORIGIN,
                iced::Size::new(width, height),
            ));
            let room = card.line_room();
            for (lines, titles) in [(JOIN_LINE, JOIN_TITLE), (JOIN_LINES, JOIN_TITLES)] {
                assert!(
                    line_width(
                        &fitting_line(&owned(&lines), card.line_size, crate::ui::font::TEXT, room),
                        card.line_size,
                        crate::ui::font::TEXT
                    ) <= room
                );
                assert!(
                    line_width(
                        &fitting_line(
                            &owned(&titles),
                            card.title_size,
                            crate::ui::reading::name_font(),
                            room
                        ),
                        card.title_size,
                        crate::ui::reading::name_font()
                    ) <= room
                );
            }
        }
    }

    let (_d2, mut pdf) = open_form(3);
    pdf.sidebar = Some(Sidebar::Thumbnails);
    let area = iced::Rectangle::new(Point::new(0., 96.), iced::Size::new(232., 576.));
    pdf.thumbnails_bounds.set(area);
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
            let _ = pdf.drag_over_with_info(Some((x, y)), PDF_DRAG);
            assert!(
                pdf.dragging_gap() == Some(gap)
                    && pdf.drop_overlay().is_none()
                    && pdf.take_drop_target(x, y, false) == DropTarget::PagesGap(gap)
            );
        }
    }
    let _ = pdf.drag_over_with_info(None, PDF_DRAG);
    assert!(!pdf.drops_on_pages(100., area.y - 14.));

    pdf.canvas_bounds.set(iced::Rectangle::new(
        Point::new(232., 54.),
        iced::Size::new(760., 618.),
    ));
    pdf.thumbnails_view = (360., area.height);
    let _ = pdf.window_drag_over(Some((511., 282.)), WindowCards::BOTH, false, 0.);
    assert!(pdf.drop_overlay().is_some());
    let _ = pdf.window_drag_over(Some((115., 668.)), WindowCards::BOTH, false, 0.);
    assert!(pdf.dragging_gap().is_some() && pdf.drop_overlay().is_none());
    let req = pdf.thumb_scroll_target.unwrap();
    for _ in 0..20 {
        let _ = pdf.window_drag_over(Some((115., 668.)), WindowCards::BOTH, false, 0.);
    }
    assert_eq!(pdf.thumb_scroll_target, Some(req));
    let _ = pdf.window_drag_over(Some((115., 101.)), WindowCards::BOTH, false, 0.);
    assert!(pdf.thumb_scroll_target.is_some_and(|n| n < 360.));
    let _ = pdf.window_drag_over(None, WindowCards::BOTH, false, 0.);
    assert!(!pdf.wants_thumb_drag_scroll() && pdf.dragging_gap().is_none());

    // 4. Held edge acceleration, its resets and limits, noop gaps, and card clearing.
    {
        let _guard = THUMBNAIL_DRAG.lock().unwrap();
        for page in [false, true] {
            let (_d, mut pdf) = open_form(0);
            pdf.sidebar = Some(Sidebar::Thumbnails);
            let a = iced::Rectangle::new(Point::new(0., 100.), iced::Size::new(232., 560.));
            pdf.thumbnails_bounds.set(a);
            pdf.thumbnails_view = (360., a.height);
            if page {
                let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 400.)));
                let _ = pdf.update(Message::ThumbnailPressed(1));
            }
            let hover = |pdf: &mut PdfWindow, y| {
                let _ = if page {
                    pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., y - a.y)))
                } else {
                    pdf.drag_over_with_info(Some((60., y)), PDF_DRAG)
                };
            };
            hover(&mut pdf, 660.);
            assert!(pdf.wants_thumb_drag_scroll());
            let start = pdf.thumb_scroll_hold.as_ref().unwrap().start;
            let initial = pdf.thumb_scroll_target.unwrap() - 360.;
            assert_eq!(initial, 14.);
            let mut prev = initial;
            for ms in [300, 600, 900, 1200, 1800] {
                let now = start + Duration::from_millis(ms);
                let _ = pdf.auto_scroll_thumbnails_for_drag(660., now - Duration::from_millis(16));
                let before = pdf.thumb_scroll_target.unwrap();
                hover(&mut pdf, 660.);
                assert_eq!(pdf.thumb_scroll_target, Some(before));
                let _ = pdf.auto_scroll_thumbnails_for_drag(660., now);
                let step = pdf.thumb_scroll_target.unwrap() - before;
                assert!(
                    step <= 64.01
                        && if ms <= 1200 {
                            step > prev
                        } else {
                            (step - 64.).abs() < 0.01
                        }
                );
                prev = step;
            }
            assert!(pdf.thumb_drag_scroll_delta(610., 2.) < 6. && pdf.thumbnails_view.0 == 360.);
            hover(&mut pdf, 100.);
            assert!(
                pdf.thumb_scroll_target == Some(360. - initial)
                    && pdf.thumb_drag_scroll_delta(100., 2.) == -64.
            );
            hover(&mut pdf, 360.);
            assert!(
                !pdf.wants_thumb_drag_scroll()
                    && pdf.thumb_scroll_hold.is_none()
                    && pdf.thumb_scroll_target.is_none()
            );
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

        let (_d, mut pdf) = open_form(0);
        pdf.sidebar = Some(Sidebar::Thumbnails);
        let a = iced::Rectangle::new(Point::new(0., 100.), iced::Size::new(232., 560.));
        pdf.thumbnails_bounds.set(a);
        pdf.thumbnails_view = (0., a.height);
        let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 400.)));
        let _ = pdf.update(Message::ThumbnailPressed(1));
        let _ = pdf.update(Message::ThumbnailsViewportMoved(Point::new(60., 558.)));
        assert!(pdf.dragging_gap().is_none() && pdf.wants_thumb_drag_scroll());
        let _ = pdf.thumbnail_drag_moved_in_window(Point::new(60., 667.));
        assert!(pdf.wants_thumb_drag_scroll());
        let _ = pdf.shortcut(crate::shortcuts::Action::Escape);
        assert!(
            !pdf.wants_thumb_drag_scroll()
                && pdf.thumb_scroll_target.is_none()
                && !pdf.wants_release()
        );
        for (y, limit) in [(93., 0.), (667., pdf.thumbnail_scroll_limit())] {
            pdf.thumbnails_view.0 = limit;
            let _ = pdf.drag_over_with_info(Some((60., y)), PDF_DRAG);
            assert!(pdf.sidebar_drop_gap().is_some() && !pdf.wants_thumb_drag_scroll());
            let _ = pdf.drag_over_with_info(None, PDF_DRAG);
            pdf.thumbnails_view.0 = 300.;
            let _ = pdf.drag_over_with_info(Some((60., y)), PDF_DRAG);
            assert!(pdf.wants_thumb_drag_scroll());
            let _ = pdf.drag_over_with_info(None, PDF_DRAG);
            assert!(
                !pdf.wants_thumb_drag_scroll()
                    && pdf.sidebar_drop_gap().is_none()
                    && iced_runtime::task::into_stream(pdf.tick_thumb_drag_scroll()).is_none()
            );
        }
        assert!(!pdf.drops_on_pages(233., 667.) && !pdf.drops_on_pages(60., 675.));
    }

    let (_d3, mut pdf) = open_form(0);
    for width in [288., 940.] {
        let canvas = iced::Rectangle::new(Point::new(80., 68.), iced::Size::new(width, 548.));
        pdf.canvas_bounds.set(canvas);
        let (add, open) = drop_card_bounds(canvas);
        for (bounds, card) in [
            (add, CanvasDropCard::AddToThisPdf),
            (open, CanvasDropCard::OpenInNewTab),
        ] {
            let (hit, blank) = (
                (bounds.center_x(), bounds.center_y()),
                (bounds.x - 1., bounds.center_y()),
            );
            let _ = pdf.drag_over_with_info(Some(hit), PDF_DRAG);
            assert_eq!(pdf.canvas_drop_hover.unwrap().card, Some(card));
            let _ = pdf.drag_over_with_info(Some(blank), PDF_DRAG);
            assert!(
                pdf.canvas_drop_hover.unwrap().card.is_none()
                    && pdf.take_drop_target(blank.0, blank.1, false) == DropTarget::Cancel
            );
            let _ = pdf.window_drag_over(Some(hit), WindowCards::BOTH, true, 1.);
            let _ = pdf.window_drag_over(Some(blank), WindowCards::BOTH, false, 0.);
            assert!(
                pdf.canvas_drop_hover.unwrap().card.is_none()
                    && pdf.window_drop_target(blank.0, blank.1).is_none()
            );
            let _ = pdf.drag_over_with_info(Some(hit), PDF_DRAG);
            let _ = pdf.drag_over_with_info(None, PDF_DRAG);
            assert!(pdf.canvas_drop_hover.is_none() && pdf.sidebar_drop_gap().is_none());
        }
    }
}

fn pending_image_drop() -> (tempfile::TempDir, PdfWindow, Message) {
    dropped_on_page_one("grade.png", |image| {
        ::image::RgbaImage::from_pixel(20, 20, ::image::Rgba([255, 0, 0, 255]))
            .save(image)
            .unwrap();
    })
}

/// The file is written once the drop was taken, so nothing read it before.
fn dropped_on_page_one(
    name: &str,
    write: fn(&std::path::Path),
) -> (tempfile::TempDir, PdfWindow, Message) {
    use crate::pdf::viewer::Zoom;
    let (dir, mut w) = open_form(2);
    let file = dir.path().join(name);
    w.markup_bar = true;
    w.sidebar = None;
    w.canvas_bounds.set(iced::Rectangle::new(
        Point::ORIGIN,
        iced::Size::new(1200., 1200.),
    ));
    let _ = w.update(Message::Viewer(PdfMessage::Zoom(Zoom::To(1.))));
    let viewer = w.viewer().unwrap();
    let (x, y) = viewer
        .layout
        .to_document(0, prev_pdf::geometry::Point::new(200., 600.))
        .unwrap();
    let (decode, others, accepted) = w.drop_in_checked(
        x - viewer.view.x,
        y - viewer.view.y,
        Dropped::Files(vec![file.clone()]),
        Action::Copy,
        false,
    );
    assert!(accepted && others.is_empty() && w.arriving());
    write(&file);
    (dir, w, test_output(decode))
}

#[test]
fn a_file_let_go_on_a_page_that_is_no_picture_is_left_to_open() {
    let (dir, w, read) =
        dropped_on_page_one("Notes.md", |file| std::fs::write(file, "Notes").unwrap());
    let Message::OpenDropped(files, held) = read else {
        panic!("the app opens it");
    };
    assert_eq!(files, [dir.path().join("Notes.md")]);
    assert!(w.arriving());
    drop(held);
    assert!(!w.arriving());
}

#[test]
fn decoded_image_keeps_its_page_and_position_across_zoom() {
    use crate::pdf::viewer::Zoom;
    let (_dir, mut w, decoded) = pending_image_drop();
    let _ = w.update(Message::Viewer(PdfMessage::Zoom(Zoom::To(0.5))));
    let edit = w.update(decoded);
    deliver_once(&mut w, edit, Some("stamp"));
    let save = w.save_everything();
    deliver_once(&mut w, save, Some("save"));
    let doc = MupdfEngine.open(w.path()).unwrap();
    assert!(
        doc.annotations(1).unwrap().is_empty(),
        "stamp landed on page two"
    );
    let marks = doc.annotations(0).unwrap();
    assert_eq!(marks.len(), 1);
    let center = marks[0].rect.center();
    assert!(
        (center.x - 200.).abs() < 0.001 && (center.y - 600.).abs() < 0.001,
        "{center:?}"
    );
}

#[test]
fn decoded_image_rejects_reordered_pages_and_other_viewers() {
    for reorder in [true, false] {
        let (_dir, mut w, decoded) = pending_image_drop();
        let (_other, mut other) = open_form(2);
        let receiver = if reorder {
            let change = w.viewer_mut().unwrap().move_pages(&[0], 2);
            deliver_once(&mut w, change.map(Message::Viewer), Some("page move"));
            &mut w
        } else {
            &mut other
        };
        let edit = receiver.update(decoded);
        deliver_once(receiver, edit, None);
        assert!(receiver.viewer().unwrap().selected_annotation().is_none());
        assert_eq!(
            receiver.shown_notice(),
            Some(crate::fl!("pages-insert-cancelled").as_str())
        );
    }
}

#[test]
fn direct_card_release_keeps_an_exit_overlay() {
    let (_dir, mut w) = open_form(0);
    let canvas = iced::Rectangle::new(Point::new(80., 68.), iced::Size::new(940., 548.));
    w.canvas_bounds.set(canvas);
    let (_, open) = drop_card_bounds(canvas);
    let at = (open.center_x(), open.center_y());
    let _ = w.window_drag_over(Some(at), WindowCards::BOTH, true, 1.);
    assert_eq!(
        w.window_drop_target(at.0, at.1),
        Some(DropTarget::OpenInNewTab)
    );
    assert!(!w.has_canvas_drop_overlay());
    assert!(w.drop_overlay().is_some());
}
