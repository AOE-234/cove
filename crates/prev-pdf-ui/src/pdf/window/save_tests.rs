//! A PDF window writing what it holds before it closes, with the real
//! document thread; the file is read again to check.

use super::tests::test_output;
use super::*;
use crate::pdf::viewer::editing::FieldEdit;
use crate::saving::SaveState;

/// Version history and the rest go to a folder of the tests' own.
pub(in crate::pdf) fn isolate_stores() {
    // Test builds already keep these in a folder of their own (see
    // prev_store::paths::ISOLATED_FOR_TESTS); this undoes any test that
    // pointed them somewhere else.
    prev_store::paths::set_locations(
        prev_store::paths::Locations::defaults().expect("test builds have their own folders"),
    );
}

fn name_field(path: &std::path::Path) -> prev_pdf::annotation::Field {
    MupdfEngine
        .open(path)
        .unwrap()
        .fields(0)
        .unwrap()
        .into_iter()
        .find(|field| field.name == "name")
        .unwrap()
}

/// Hands `pdf` what `task` gives, and what that gives, until the window
/// has nothing left to write or a while has passed.
fn settle(pdf: &mut PdfWindow, task: Task<Message>) {
    settle_to(pdf, task, SaveState::Saved);
}

fn settle_to(pdf: &mut PdfWindow, task: Task<Message>, wanted: SaveState) {
    use iced::futures::{FutureExt, StreamExt};
    let started = std::time::Instant::now();
    let mut streams: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    while started.elapsed() < std::time::Duration::from_secs(20) {
        let mut outputs = Vec::new();
        streams.retain_mut(|stream| {
            loop {
                match stream.next().now_or_never() {
                    Some(Some(iced_runtime::Action::Output(message))) => outputs.push(message),
                    Some(Some(_)) => {}
                    Some(None) => return false,
                    None => return true,
                }
            }
        });
        if outputs.is_empty() {
            if pdf.save_state() == wanted {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        }
        for message in outputs {
            streams.extend(iced_runtime::task::into_stream(pdf.update(message)));
        }
    }
    panic!("the window never finished writing");
}

/// A name typed into a form field, the field still open for typing:
/// closing goes in as an edit and is written, so the file has it.
#[test]
fn a_field_still_being_typed_in_is_written_on_closing() {
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("form.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    let field = name_field(&path);
    pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
        page: 0,
        field,
        value: "Mary Jackson".into(),
    });
    // Typing counts as owed, so Share waits and closing writes.
    assert_eq!(pdf.save_state(), SaveState::Owed);
    let task = pdf.save_everything();
    assert!(pdf.viewer().unwrap().edit.field.is_none());
    settle(&mut pdf, task);
    assert_eq!(name_field(&path).value, "Mary Jackson");
}

/// Types a name into `form.pdf` of `dir`, not yet written.
fn typed_into_form(dir: &std::path::Path) -> (std::path::PathBuf, PdfWindow) {
    isolate_stores();
    let path = dir.join("form.pdf");
    std::fs::write(&path, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let (mut pdf, open) = PdfWindow::open(path.clone());
    let _ = pdf.update(test_output(open));
    let field = name_field(&path);
    pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
        page: 0,
        field,
        value: "Mary Jackson".into(),
    });
    (path, pdf)
}

/// Another program holding the file is no failed save: the window says so,
/// asks before closing without the edits, and writes them once it can.
#[test]
fn edits_wait_for_a_file_another_program_holds() {
    let dir = tempfile::tempdir().unwrap();
    let (path, mut pdf) = typed_into_form(dir.path());
    // The save asked for never reached the file.
    drop(pdf.save_everything());
    drop(pdf.update(Message::SaveHeld(true)));
    assert_eq!(pdf.save_state(), SaveState::Failed);
    assert_eq!(
        pdf.shown_notice(),
        Some(crate::fl!("pdf-save-held").as_str())
    );
    assert!(!pdf.save_failed(), "still to be written");
    pdf.ask_unsaved();
    let again = pdf.update(Message::SaveHeldAgain);
    assert_eq!(pdf.save_state(), SaveState::Saving);
    settle(&mut pdf, again);
    assert_eq!(name_field(&path).value, "Mary Jackson");
    assert_eq!(pdf.shown_notice(), None);
    assert!(!pdf.unsaved_prompt, "nothing left to ask about");
    // The reader who closes without them is not written for.
    let (path, mut pdf) = typed_into_form(dir.path());
    drop(pdf.save_everything());
    drop(pdf.update(Message::SaveHeld(true)));
    drop(pdf.update(Message::Unsaved(UnsavedChoice::Discard)));
    drop(pdf.update(Message::SaveHeldAgain));
    assert_eq!(pdf.save_state(), SaveState::Saved);
    assert_eq!(name_field(&path).value, "");
}

/// The same with a program that really has the file open and lets nobody
/// replace it, as Word and Acrobat do.
#[test]
fn a_held_file_is_saved_once_the_other_program_closes_it() {
    use std::os::windows::fs::OpenOptionsExt;
    const READ_AND_WRITE: u32 = 3;
    let dir = tempfile::tempdir().unwrap();
    let (path, mut pdf) = typed_into_form(dir.path());
    let before = std::fs::read(&path).unwrap();
    let other = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(READ_AND_WRITE)
        .open(&path)
        .unwrap();
    let task = pdf.save_everything();
    settle_to(&mut pdf, task, SaveState::Failed);
    let again = pdf.update(Message::SaveHeldAgain);
    settle_to(&mut pdf, again, SaveState::Failed);
    assert_eq!(
        pdf.shown_notice(),
        Some(crate::fl!("pdf-save-held").as_str())
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    drop(other);
    let again = pdf.update(Message::SaveHeldAgain);
    settle(&mut pdf, again);
    assert_eq!(name_field(&path).value, "Mary Jackson");
    assert_eq!(pdf.shown_notice(), None);
}

/// A save that fails inside the PDF library shows plain words,
/// not the library's own ("An FFI function call returned a null ptr");
/// every other reason is named as before.
#[test]
fn a_save_failing_inside_the_pdf_library_is_told_in_plain_words() {
    use prev_pdf::engine::Error;
    let path = Path::new(r"C:\Users\someone\Homework 4.pdf");
    let raw = "An FFI function call returned a null ptr";
    let shown = save_failed_notice(path, &Error::Engine(raw.into()));
    assert_eq!(
        shown,
        "Could not save this file because of an internal problem with the PDF. \
         Your changes are still in this window — export a copy to keep them."
    );
    assert!(!shown.contains("FFI") && !shown.contains("null ptr"));
    // A write the system refused still names the reason.
    assert_eq!(
        save_failed_notice(path, &Error::Write("No space left on device".into())),
        "Could not save: No space left on device"
    );
}

/// A release immediately followed by Close must write the selected words to
/// page two of the right file, even with a second Report.pdf still open.
#[test]
fn highlighter_close_reopens_with_the_same_words_and_quads_as_01411() {
    use crate::pdf::markup::Tool;
    use crate::pdf::test_fixtures::{form_fixture, navigation_fixture};
    use iced::futures::executor::block_on;
    use iced::mouse::{Button, Event};
    use mupdf::pdf::{PdfAnnotationType, PdfDocument};
    use prev_pdf::annotation::TextMarkup;
    use prev_pdf::geometry::Point;

    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let report = |folder: &str, bytes: &[u8]| {
        let folder = dir.path().join(folder);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Report.pdf");
        std::fs::write(&path, bytes).unwrap();
        let (mut pdf, open) = PdfWindow::open(path.clone());
        let _ = pdf.update(test_output(open));
        (path, pdf)
    };
    let (path, mut pdf) = report("one", &navigation_fixture());
    let other_bytes = form_fixture();
    let (other_path, other) = report("two", &other_bytes);
    let page = 1;
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo { page, point: None }));
    let tool = Tool::Highlight(TextMarkup::Highlight);
    let _ = pdf.update(Message::Viewer(PdfMessage::Editing(EditMessage::SetTool(
        tool,
    ))));
    let viewer = pdf.viewer_mut().unwrap();
    viewer.edit.tools.highlight_color = [85, 204, 153];
    let display = flatten(block_on(viewer.handle.display(page))).unwrap();
    viewer.texts.insert(page, Arc::new(display.text().unwrap()));
    assert!(viewer.layout.visible_pages(&viewer.view).contains(&page));
    let at = |x| {
        let (x, y) = viewer.layout.to_document(page, Point::new(x, 89.)).unwrap();
        let view = viewer.view.drawn();
        assert!(view.contains(x, y));
        iced::Point::new(x - view.x, y - view.y)
    };
    let (start, end) = (at(135.), at(217.));
    let mut canvas = super::highlight_replay_tests::Canvas::scrolled(viewer);
    let press = canvas
        .pointer(viewer, Event::ButtonPressed(Button::Left), start)
        .unwrap();
    let _ = pdf.update(Message::Viewer(press));
    if let Some(moved) = canvas.pointer(
        pdf.viewer().unwrap(),
        Event::CursorMoved { position: end },
        end,
    ) {
        let _ = pdf.update(Message::Viewer(moved));
    }
    assert_eq!(
        pdf.viewer().unwrap().selected_text().as_deref(),
        Some("two text")
    );
    let release = canvas
        .pointer(
            pdf.viewer().unwrap(),
            Event::ButtonReleased(Button::Left),
            end,
        )
        .unwrap();
    let edit = pdf.update(Message::Viewer(release));
    assert_ne!(pdf.save_state(), SaveState::Saved);
    let close = pdf.save_everything();
    settle(&mut pdf, Task::batch([edit, close]));
    assert_eq!(pdf.save_state(), SaveState::Saved);

    // Open new handles on disk and read the PDF dictionaries directly.
    // These coordinates are in the file's bottom-left coordinate system,
    // independent of the viewer's own selection and conversion functions.
    let check = |marked: bool| {
        let saved = PdfDocument::open(path.to_str().unwrap()).unwrap();
        assert_eq!(saved.page_count().unwrap(), 3);
        for i in 0..3 {
            let sheet = saved.load_pdf_page(i).unwrap();
            let highlights: Vec<_> = sheet
                .annotations()
                .filter(|a| a.r#type().unwrap() == PdfAnnotationType::Highlight)
                .collect();
            assert_eq!(
                highlights.len(),
                usize::from(marked && i == 1),
                "page {}",
                i + 1
            );
            if let [highlight] = &highlights[..] {
                assert_eq!(highlight.contents().unwrap(), Some("two text"));
                assert_eq!(highlight.opacity().unwrap(), 1.);
                let numbers = |key: &str| {
                    highlight
                        .object()
                        .get_dict(key)
                        .unwrap()
                        .unwrap()
                        .array_iter()
                        .unwrap()
                        .map(|value| value.unwrap().as_float().unwrap())
                        .collect::<Vec<_>>()
                };
                let quads = numbers("QuadPoints");
                let color = numbers("C");
                // Raw /QuadPoints from the 0.14.11 worker (39cb5be3).
                let expected = [
                    134.664, 518.48047, 217.27199, 518.48047, 134.664, 494.48047, 217.27199,
                    494.48047,
                ];
                assert_eq!(quads.len(), expected.len());
                // Arial stands in for Helvetica there: as wide, a little taller.
                for (n, (actual, want)) in quads.iter().zip(expected).enumerate() {
                    let room = if n % 2 == 0 { 0.1 } else { 4. };
                    assert!((actual - want).abs() < room, "{quads:?}");
                }
                assert_eq!(color.len(), 3);
                for (actual, want) in color.iter().zip([85., 204., 153.]) {
                    assert!((actual * 255. - want).abs() < 0.001, "{color:?}");
                }
            }
        }
        assert_eq!(other.save_state(), SaveState::Saved);
        assert_eq!(std::fs::read(&other_path).unwrap(), other_bytes);
        let second = PdfDocument::open(other_path.to_str().unwrap()).unwrap();
        assert_eq!(second.page_count().unwrap(), 1);
        assert!(
            second
                .load_pdf_page(0)
                .unwrap()
                .annotations()
                .all(|a| a.r#type().unwrap() != PdfAnnotationType::Highlight)
        );
    };
    check(true);
    for (action, marked) in [(EditMessage::Undo, false), (EditMessage::Redo, true)] {
        let edit = pdf.update(Message::Viewer(PdfMessage::Editing(action)));
        let save = pdf.save_everything();
        settle(&mut pdf, Task::batch([edit, save]));
        check(marked);
    }
}

#[test]
fn markup_undo_redo_and_immediate_close_only_change_the_visible_report() {
    use crate::pdf::test_fixtures::navigation_fixture;
    use crate::pdf::viewer::editing::AgentEdit;
    use mupdf::pdf::PdfDocument;
    /// The named marks on `page`, after checking each one's subtype and text.
    fn ids(doc: &PdfDocument, page: i32) -> Vec<String> {
        let page = doc.load_pdf_page(page).unwrap();
        let named = page.annotations().filter_map(|a| {
            let id = a.object().get_dict("NM").unwrap()?.as_string().unwrap();
            let subtype = a.object().get_dict("Subtype").unwrap().unwrap();
            let want = match id.as_str() {
                "pen" => "Ink",
                "underline" => "Underline",
                "strike" => "StrikeOut",
                "note" => "Text",
                "grade" => "FreeText",
                "signature" => "Stamp",
                "rectangle" => "Square",
                "redact" => "Redact",
                "highlight" => "Highlight",
                _ => panic!("unexpected mark {id}"),
            };
            assert_eq!(subtype.as_name().unwrap(), want.as_bytes());
            if id == "grade" || id == "note" {
                assert_eq!(a.contents().unwrap(), Some("Score 97"));
            }
            Some(id)
        });
        named.collect()
    }
    isolate_stores();
    let dir = tempfile::tempdir().unwrap();
    let bytes = navigation_fixture();
    let open = |name: &str| {
        let folder = dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Report.pdf");
        std::fs::write(&path, &bytes).unwrap();
        let (mut pdf, task) = PdfWindow::open(path.clone());
        let _ = pdf.update(test_output(task));
        (path, pdf)
    };
    let (neighbor, other) = open("untouched");
    let (path, mut pdf) = open("marked");
    let _ = pdf.update(Message::Viewer(PdfMessage::GoTo {
        page: 1,
        point: None,
    }));
    // Send `edit` to visible page 2, close at once, then reopen both files.
    let close_after = |pdf: &mut PdfWindow, edit: EditMessage, wanted: &[String]| {
        let v = pdf.viewer().unwrap();
        assert!(v.layout.visible_pages(&v.view).contains(&1));
        let pending = pdf.update(Message::Viewer(PdfMessage::Editing(edit)));
        let close = pdf.save_everything();
        crate::with_autosave_delay(std::time::Duration::from_millis(15), || {
            settle(pdf, Task::batch([pending, close]));
        });
        assert_eq!(pdf.save_state(), SaveState::Saved);
        let saved = PdfDocument::open(path.to_str().unwrap()).unwrap();
        let untouched = PdfDocument::open(neighbor.to_str().unwrap()).unwrap();
        for i in 0..3 {
            assert_eq!(ids(&saved, i), if i == 1 { wanted } else { &[] });
            assert!(ids(&untouched, i).is_empty());
        }
        assert_eq!(std::fs::read(&neighbor).unwrap(), bytes);
        assert_eq!(other.save_state(), SaveState::Saved);
        saved
    };
    let mut expected = Vec::new();
    for add in super::highlight_replay_tests::edits::marks(1) {
        let EditMessage::Agent(action) = &add else {
            panic!()
        };
        let (AgentEdit::Add { annotation, .. } | AgentEdit::AddStamp { annotation, .. }) =
            &**action
        else {
            panic!()
        };
        let id = annotation.id.clone();
        expected.push(id.clone());
        for edit in [add, EditMessage::Undo, EditMessage::Redo] {
            let undone = usize::from(matches!(edit, EditMessage::Undo));
            close_after(&mut pdf, edit, &expected[..expected.len() - undone]);
        }
        if id == "pen" {
            let before = pdf.viewer().unwrap().annotation(1, &id).unwrap().clone();
            let mut blue = before.clone();
            blue.style.color = Some(prev_pdf::annotation::Rgb::new(0., 0., 1.));
            let change = EditMessage::Agent(Box::new(AgentEdit::Change {
                page: 1,
                before: Box::new(before),
                after: Box::new(blue.clone()),
            }));
            let erase = EditMessage::Agent(Box::new(AgentEdit::Remove {
                page: 1,
                annotation: blue,
            }));
            for (action, present) in [
                (change, true),
                (erase, false),
                (EditMessage::Undo, true),
                (EditMessage::Redo, false),
            ] {
                let saved = close_after(&mut pdf, action, &expected[..usize::from(present)]);
                let page = saved.load_pdf_page(1).unwrap();
                let marks = page.annotations().collect::<Vec<_>>();
                assert_eq!(marks.len(), usize::from(present));
                if present {
                    let color = marks[0].object().get_dict("C").unwrap().unwrap();
                    assert_eq!(color.get_array(2).unwrap().unwrap().as_float().unwrap(), 1.);
                }
            }
            expected.clear();
        }
    }
}

mod signatures;

#[test]
fn flattened_copy_includes_open_field_without_writing_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("form.pdf");
    let copy = dir.path().join("flat.pdf");
    let original = crate::pdf::test_fixtures::form_fixture();
    std::fs::write(&source, &original).unwrap();
    let (mut pdf, open) = PdfWindow::open(source.clone());
    let _ = pdf.update(test_output(open));
    pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
        page: 0,
        field: name_field(&source),
        value: "Ada".into(),
    });
    let _ = pdf
        .shortcut(crate::shortcuts::Action::Page(PageAction::ExportFlattened))
        .unwrap();
    let target = ExportMessage::Target(Ok(Some(copy.clone())));
    let _ = super::tests::all_outputs(pdf.update(Message::Export(target)));
    let output = MupdfEngine.open(&copy).unwrap();
    assert!(output.fields(0).unwrap().is_empty());
    let text = std::process::Command::new("pdftotext")
        .arg(&copy)
        .arg("-")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&text.stdout).contains("Ada"));
    assert!(
        std::fs::read(&source).unwrap() == original,
        "export changed source"
    );
}

#[test]
fn copy_pages_includes_the_open_field() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("form.pdf");
    std::fs::write(&source, crate::pdf::test_fixtures::form_fixture()).unwrap();
    let (mut pdf, open) = PdfWindow::open(source.clone());
    let _ = pdf.update(test_output(open));
    pdf.viewer_mut().unwrap().edit.field = Some(FieldEdit {
        page: 0,
        field: name_field(&source),
        value: "Ada".into(),
    });
    let task = pdf.update(Message::PageAction(PageAction::Copy));
    let bytes = super::tests::all_outputs(task)
        .into_iter()
        .find_map(|m| match m {
            Message::PagesCopied(1, Ok(bytes)) => Some(bytes),
            _ => None,
        })
        .unwrap();
    let copy = dir.path().join("copy.pdf");
    std::fs::write(&copy, &*bytes).unwrap();
    assert_eq!(name_field(&copy).value, "Ada");

    // Paste gives those pages only while they are the latest thing copied.
    use crate::paste::Clip;
    let pages = pdf.viewer().unwrap().page_count();
    for clip in [Clip::Nothing, Clip::Pages] {
        let paste = matches!(clip, Clip::Pages);
        let mut tasks = vec![pdf.update(Message::Pasted(Ok(clip)))];
        while let Some(task) = tasks.pop() {
            for message in super::tests::all_outputs(task) {
                tasks.push(pdf.update(message));
            }
        }
        assert_eq!(
            pdf.viewer().unwrap().page_count(),
            pages + usize::from(paste)
        );
    }
}
