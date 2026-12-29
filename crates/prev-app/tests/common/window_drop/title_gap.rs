//! Dragging the title of a file that lacks something its window shows. Cove
//! takes the open document itself, other apps are refused and told why, and
//! nothing ever reads the older file in its place.
use super::tests::surface_drag;
use super::*;
use iced::{Point, widget::text_editor};
use prev::dnd::{DragEvent, TEST_DRAGS, is_cove_only};
use prev::pdf::viewer::editing::EditMessage;
use prev_test_kit::drop_window::*;
use prev_test_kit::save::{FinderLock, click_field, field_on_disk, fill};
use std::time::Duration;

const AWAY: Point = Point::new(9000., 9000.);
const SURFACE: usize = 40601;

/// Gives the document shown in `s.source` work its file cannot hold yet, or
/// that Save alone puts there.
fn unsaved(s: &mut Setup, format: &str) -> Option<FinderLock> {
    let (id, doc) = (s.source, s.source_doc);
    match format {
        "pdf" => {
            let lock = FinderLock::lock(&s.source_path);
            s.driver.edit(id, fill(&s.source_path, "Grade 91"));
            assert!(
                s.driver
                    .run_until_saved(LIMIT, |d| d.pdf(id).unwrap().save_failed())
            );
            s.driver.send_pdf(doc, pdf_window::Message::DismissNotice);
            return Some(lock);
        }
        "md" => {
            assert!(s.driver.run_until(LIMIT, |d| {
                matches!(&d.prev.tab(doc).unwrap().content, Content::Document(shown)
                    if shown.markdown.as_ref().is_some_and(|md| !md.opening()))
            }));
            s.driver.send_markdown(doc, markdown::Message::ToggleEdit);
            let insert = text_editor::Action::Edit(text_editor::Edit::Insert('!'));
            s.driver
                .send_markdown(doc, markdown::Message::EditAction(insert));
        }
        "png" => s.driver.open_photo_markup(id, Some("82"), LIMIT),
        "svg" => s.driver.edit_image(doc, image_window::Edit::RotateRight),
        _ => unreachable!(),
    }
    None
}

/// Drags the title, returning whether only Cove may take the file.
fn drag_title(s: &mut Setup, format: &str) -> bool {
    TEST_DRAGS.set(Some(Vec::new()));
    let doc = s.source_doc;
    match format {
        "pdf" => s
            .driver
            .send_pdf(doc, pdf_window::Message::DragDocumentTitle),
        "md" => s.driver.send_markdown(doc, markdown::Message::DragTitle),
        _ => s.driver.send_image(doc, image_window::Message::DragTitle),
    }
    let drags = TEST_DRAGS.take().unwrap();
    assert_eq!(drags.len(), 1, "{format}: the drag starts");
    assert!(s.driver.prev.drag_whole && s.driver.prev.drag_origin == Some(doc));
    assert_eq!(said(s), None, "{format}");
    drags[0].cove_only
}

fn said(s: &Setup) -> Option<String> {
    s.driver.prev.tab(s.source_doc).unwrap().notice.clone()
}

/// Lets the title go over the target window at `at`, or outside Cove.
fn let_go_at(s: &mut Setup, at: Option<Point>) -> bool {
    let mut takes = false;
    if let Some(at) = at {
        s.driver.prev.windows.get_mut(&s.target).unwrap().surface = Some(SURFACE);
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        let entered = DragEvent::Entered {
            surface: SURFACE,
            accepted: true,
            x,
            y,
        };
        surface_drag(&mut s.driver, SURFACE, entered, 1);
        takes = prev::dnd::surface_takes_drop(SURFACE);
        let dropped = DragEvent::Dropped {
            surface: SURFACE,
            x,
            y,
            mime: prev::dnd::URI_LIST_MIME.into(),
            data: prev::drag::uri_list(&s.source_path),
            action: prev::drag::Action::Copy,
        };
        surface_drag(&mut s.driver, SURFACE, dropped, 1);
    }
    TEST_POINTER.set(Some(at.map_or(AWAY, |at| s.on_target(at))));
    s.driver
        .send(Message::External(External::Drag(DragEvent::SourceEnded {
            action: takes.then_some(prev::drag::Action::Copy),
        })));
    TEST_POINTER.set(None);
    takes
}

fn save_key(s: &mut Setup) {
    let task = s.driver.prev.shortcut(s.source_doc, Action::Save);
    s.driver.add(task);
}

#[test]
fn a_title_with_unsaved_work_opens_in_split_view_in_every_format() {
    for format in ["pdf", "md", "png", "svg"] {
        for (orientation, first) in EVERY_EDGE {
            let case = format!("{format} {orientation:?} {first}");
            let (name, bytes) = sample(format);
            let mut s = setup(&name, bytes);
            let before = std::fs::read(&s.source_path).unwrap();
            let _lock = unsaved(&mut s, format);
            s.driver.prev.settings.edge_split_delay = settings::EdgeSplitDelay::Instant;
            assert!(drag_title(&mut s, format), "{case}");
            assert!(is_cove_only(), "{case}: no other app takes the old file");
            let at = edge_point(s.canvas, orientation, first);
            assert!(let_go_at(&mut s, Some(at)), "{case}");
            // The very document, with its work, not the file opened again.
            assert_eq!(
                s.driver.prev.windows[&s.target]
                    .pair()
                    .and_then(|pair| pair.other(s.target_doc)),
                Some(s.source_doc),
                "{case}"
            );
            let Content::Document(shown) = &s.driver.prev.tab(s.source_doc).unwrap().content else {
                unreachable!()
            };
            assert!(shown.file_gap().is_some() && said(&s).is_none(), "{case}");
            assert_eq!(std::fs::read(&s.source_path).unwrap(), before, "{case}");
        }
    }
}

#[test]
fn another_app_is_refused_the_older_file_and_save_does_what_the_message_says() {
    // A file that holds everything goes anywhere, as before.
    for format in ["pdf", "md", "png", "svg"] {
        let (name, bytes) = sample(format);
        let mut s = setup(&name, bytes);
        assert!(!drag_title(&mut s, format) && !is_cove_only(), "{format}");
        let_go_at(&mut s, None);
        assert_eq!(said(&s), None, "{format}");
    }
    for (format, says) in [
        (
            "pdf",
            "Cove couldn’t save your latest changes to this file. Press ⌘S to export a copy with them, then drag the copy.",
        ),
        (
            "md",
            "Press ⌘S to save your edits, then drag the file again.",
        ),
        (
            "png",
            "Your marks aren’t in this file. Press ⌘S to save a copy with them, then drag the copy.",
        ),
        (
            "svg",
            "Cove can’t turn the drawing in its own file. Choose File > Export Image… to save a turned copy, then drag the copy.",
        ),
    ] {
        let (name, bytes) = sample(format);
        let mut s = setup(&name, bytes);
        let before = std::fs::read(&s.source_path).unwrap();
        let _lock = unsaved(&mut s, format);
        // Missing every spot inside Cove does nothing at all.
        assert!(drag_title(&mut s, format), "{format}");
        TEST_POINTER.set(Some(s.on_target(Point::new(300., 20.))));
        s.driver
            .send(Message::External(External::Drag(DragEvent::SourceEnded {
                action: None,
            })));
        assert_eq!(said(&s), None, "{format}");
        assert!(drag_title(&mut s, format), "{format}");
        let_go_at(&mut s, None);
        assert_eq!(said(&s).as_deref(), Some(says), "{format}");

        // Save is never a dead end.
        let sheet_up = |s: &Setup| {
            s.driver
                .images(s.source)
                .is_some_and(ImageWindow::blocks_shortcut_input)
        };
        assert!(!sheet_up(&s), "{format}");
        save_key(&mut s);
        let copy = s.source_path.with_file_name("Copy of it");
        match format {
            "pdf" => {
                let target = pdf_window::ExportMessage::Target(Ok(Some(copy.clone())));
                s.driver
                    .send_pdf(s.source_doc, pdf_window::Message::Export(target));
                assert!(s.driver.run_until(LIMIT, |_| copy.exists()));
                assert_eq!(field_on_disk(&copy, "name").value, "Grade 91");
                assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
            }
            "md" => {
                let path = s.source_path.clone();
                assert!(s.driver.run_until(LIMIT, |_| {
                    std::fs::read_to_string(&path).is_ok_and(|text| text.contains('!'))
                }));
                let doc = s.source_doc;
                assert!(
                    s.driver
                        .run_until(LIMIT, |d| { d.prev.save_state(doc) == SaveState::Saved })
                );
                let window = s.driver.prev.windows.get_mut(&s.source).unwrap();
                window.active_tab_mut().notice = None;
                assert!(!drag_title(&mut s, format), "the saved file goes anywhere");
            }
            "png" => assert!(sheet_up(&s), "the Export window opens"),
            _ => {
                // The message sends the reader to File > Export Image….
                let task = s.driver.prev.shortcut(s.source_doc, Action::Export);
                s.driver.add(task);
                assert!(sheet_up(&s), "the Export window opens");
                assert_eq!(std::fs::read(&s.source_path).unwrap(), before);
            }
        }
    }
    TEST_DRAGS.set(None);
}

#[test]
fn work_still_being_typed_is_saved_while_its_title_is_dragged() {
    let mut s = setup("Student A.pdf", None);
    click_field(&mut s.driver, s.source, "name");
    s.driver
        .send_edit(s.source_doc, EditMessage::FieldInput("Grade 77".into()));
    assert!(drag_title(&mut s, "pdf") && is_cove_only());
    // The save the drag asked for lets other apps take the file.
    assert!(s.driver.run_until(LIMIT, |_| !is_cove_only()));
    assert_eq!(field_on_disk(&s.source_path, "name").value, "Grade 77");
    let_go_at(&mut s, None);
    assert_eq!(
        said(&s).as_deref(),
        Some("This file is saved now. Drag it again.")
    );
}

#[test]
fn a_title_with_unsaved_work_never_adds_the_older_file_to_a_pdf() {
    // A PDF's pages go in with the grade its file could not take.
    let mut s = setup("Student A.pdf", None);
    let before = std::fs::read(&s.source_path).unwrap();
    let pages = s.pages(s.target);
    let lock = unsaved(&mut s, "pdf");
    assert!(drag_title(&mut s, "pdf"));
    let add = pdf_window::drop_card_bounds(s.canvas).0.center();
    assert!(let_go_at(&mut s, Some(add)));
    let target = s.target;
    let wanted = pages + page_count_on_disk(&s.source_path);
    assert!(s.driver.run_until(LIMIT, |d| {
        d.pdf(target)
            .and_then(PdfWindow::viewer)
            .is_some_and(|v| v.page_count() == wanted && !v.page_change_pending())
    }));
    s.save_target();
    let added = fields_on_disk(&s.target_path, pages);
    assert!(added.iter().any(|(_, v)| v == "Grade 91"), "{added:?}");
    assert!(
        fields_on_disk(&s.target_path, 0)
            .iter()
            .all(|(_, v)| v.is_empty())
    );
    drop(lock);
    assert_eq!(std::fs::read(&s.source_path).unwrap(), before);

    // A marked photo stays out: its file has none of the marks.
    let (name, bytes) = sample("png");
    let mut s = setup(&name, bytes);
    let before = std::fs::read(&s.target_path).unwrap();
    unsaved(&mut s, "png");
    assert!(drag_title(&mut s, "png"));
    assert!(!let_go_at(&mut s, Some(add)));
    s.driver.run_for(Duration::from_millis(100));
    assert_eq!(s.pages(s.target), pages);
    assert_eq!(std::fs::read(&s.target_path).unwrap(), before);

    // Markdown has no pages to add: it opens as its own tab, and the PDF is
    // not left waiting for pages.
    let (name, bytes) = sample("md");
    let mut notes = setup(&name, bytes);
    unsaved(&mut notes, "md");
    assert!(drag_title(&mut notes, "md"));
    let_go_at(&mut notes, Some(add));
    let (target, doc) = (notes.target_doc, notes.source_doc);
    assert!(notes.driver.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty()
            && d.prev.save_state(target) == SaveState::Saved
            && tabs_showing(d, &notes.source_path) == 2
    }));
    let pdf = notes.driver.prev.pdf_mut(target).unwrap();
    assert_eq!(pdf.viewer().unwrap().page_count(), pages);
    assert!(notes.driver.prev.markdown_mut(doc).unwrap().is_editing());

    // Nor into Combine Files, which reads a photo from its file.
    s.driver.prev.combine_dialog = Some(combine_ui::CombineDialog {
        window: Some(s.target),
        ..Default::default()
    });
    assert!(drag_title(&mut s, "png"));
    let_go_at(&mut s, Some(add));
    let dialog = s.driver.prev.combine_dialog.as_ref().unwrap();
    assert!(dialog.entries.is_empty());
    assert!(
        dialog
            .error
            .as_ref()
            .is_some_and(|why| why.starts_with("Your marks aren’t in this file."))
    );
}

/// What is typed in the Inspector goes into the photo with Save, as its
/// message says.
#[test]
fn save_writes_the_photo_details_a_title_drag_asks_for() {
    use image_window::Message as I;
    let mut bytes = std::io::Cursor::new(Vec::new());
    ::image::RgbImage::new(20, 20)
        .write_to(&mut bytes, ::image::ImageFormat::Jpeg)
        .unwrap();
    let mut s = setup("Lab photo.jpg", Some(bytes.into_inner()));
    let doc = s.source_doc;
    let loaded = I::InspectorLoaded(0, Default::default(), true, vec![]);
    s.driver.send_image(doc, loaded);
    s.driver
        .send_image(doc, I::DescriptionChanged("Grade 88".into()));
    assert!(drag_title(&mut s, "jpg"));
    let_go_at(&mut s, None);
    assert_eq!(
        said(&s).as_deref(),
        Some("Press ⌘S to save the Inspector changes, then drag this photo again.")
    );
    save_key(&mut s);
    assert!(
        s.driver
            .run_until(LIMIT, |d| { d.prev.save_state(doc) == SaveState::Saved })
    );
    let saved = prev_image::metadata::read(&std::fs::read(&s.source_path).unwrap());
    assert_eq!(saved.description.as_deref(), Some("Grade 88"));
    let window = s.driver.prev.windows.get_mut(&s.source).unwrap();
    window.active_tab_mut().notice = None;
    assert!(!drag_title(&mut s, "jpg"), "the saved photo goes anywhere");
}

/// The same PDF in both windows. The words belong to the window they are typed
/// in, and the other one waits for them, as Share does.
#[test]
fn a_title_waits_for_words_being_typed_in_another_window() {
    let mut s = setup("Student A.pdf", None);
    let again = (s.driver.prev).open_from(
        vec![s.source_path.clone()],
        tab_open::OpenFrom::Strip(s.target),
    );
    s.driver.add(again);
    let (source, target) = (s.source_doc, s.target);
    assert!(s.driver.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty() && d.pdf(target).unwrap().has_sibling_tabs()
    }));
    let typing = s.driver.prev.doc(target);
    assert_ne!(typing, source);
    click_field(&mut s.driver, target, "name");
    s.driver
        .send_edit(typing, EditMessage::FieldInput("Grade 78".into()));
    assert!(s.driver.pdf(s.source).unwrap().has_sibling_draft());
    // The save this drag asks for knows nothing of those words.
    assert!(drag_title(&mut s, "pdf") && is_cove_only());
    assert!(
        s.driver
            .run_until(LIMIT, |d| d.prev.save_state(source) == SaveState::Saved)
    );
    assert_eq!(field_on_disk(&s.source_path, "name").value, "");
    assert!(is_cove_only(), "no other app gets the file without them");
    let_go_at(&mut s, None);
    assert_eq!(said(&s), Some(prev::fl!("drag-editing-elsewhere")));

    s.driver.send_edit(typing, EditMessage::Deselect);
    assert!(s.driver.run_until(LIMIT, |d| {
        d.prev.save_state(typing) == SaveState::Saved
            && d.prev.save_state(source) == SaveState::Saved
            && !d.pdf(s.source).unwrap().has_sibling_draft()
    }));
    s.driver
        .prev
        .windows
        .get_mut(&s.source)
        .unwrap()
        .active_tab_mut()
        .notice = None;
    assert!(!drag_title(&mut s, "pdf"), "now the file goes anywhere");
    assert_eq!(field_on_disk(&s.source_path, "name").value, "Grade 78");
    TEST_DRAGS.set(None);
}
