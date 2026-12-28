//! What is still on its way holds a closing window until it is in the file
//! or was refused with a notice.
use super::arrivals::one_page;
use super::chosen::{export, remove, save_as, settle};
use super::*;
use crate::paste::Clip;
use crate::pdf::export::Format;
use crate::pdf::markup::Shape;
use crate::pdf::viewer::SharedDisplay;
use crate::shortcuts::Action;

pub(super) fn show_display(window: &mut PdfWindow) {
    let viewer = window.viewer_mut().unwrap();
    let display = flatten(block_on(viewer.handle.display(0))).unwrap();
    let _ = viewer.update(PdfMessage::DisplayReady(0, Some(SharedDisplay(display))));
}

fn drag(window: &mut PdfWindow, tool: Tool, from: Point, to: Point) -> Vec<Message> {
    let viewer = window.viewer_mut().unwrap();
    viewer.edit.tool = tool;
    let from = viewer.layout.to_document(0, from).unwrap();
    let (x, y) = viewer.layout.to_document(0, to).unwrap();
    let press = PdfMessage::Press {
        x: from.0,
        y: from.1,
        clicks: 1,
        link: None,
    };
    for message in [press, PdfMessage::Drag { x, y }] {
        let _ = window.update(Message::Viewer(message));
    }
    let release = window.update(Message::Viewer(PdfMessage::Release { x, y }));
    super::super::tests::all_outputs(release)
}

fn magnify(window: &mut PdfWindow) -> Vec<Message> {
    show_display(window);
    let loupe = Tool::Shape(Shape::Loupe);
    drag(window, loupe, Point::new(40., 40.), Point::new(100., 100.))
}

fn answered(task: Task<Message>, clip: Clip) -> Vec<Message> {
    super::super::tests::all_outputs(task)
        .into_iter()
        .map(|message| match message {
            Message::Pasted(place, _) => Message::Pasted(place, Ok(clip.clone())),
            Message::ImageStamp(at, edits, _) => Message::ImageStamp(at, edits, Ok(clip.clone())),
            other => other,
        })
        .collect()
}

fn target(window: &PdfWindow) -> drag_ui::ImageDrop {
    let viewer = window.viewer().unwrap();
    drag_ui::ImageDrop::on(viewer, 0, Point::new(60., 60.))
}

fn give(window: &mut PdfWindow, held: Vec<Message>) {
    for message in held {
        let task = window.update(message);
        settle(window, task);
    }
}

fn marks(path: &Path) -> Vec<usize> {
    let saved = MupdfEngine.open(path).unwrap();
    (0..saved.page_count().unwrap())
        .map(|page| saved.annotations(page).unwrap().len())
        .collect()
}

type Begin = fn(&mut PdfWindow) -> Vec<Message>;

const ROWS: [(&str, Begin); 6] = [
    ("magnifier", magnify),
    ("picture pasted", |w| {
        let task = w.shortcut(Action::Paste).unwrap();
        answered(task, Clip::Image(picture()))
    }),
    ("words pasted", |w| {
        let place = w.paste_place().unwrap();
        vec![Message::PastedText(place, Some("92/100".into()))]
    }),
    ("stamp key", |w| {
        let key = Action::Tool(crate::shortcuts::ToolKey::Stamp);
        let task = w.shortcut(key).unwrap();
        answered(task, Clip::Image(picture()))
    }),
    ("pasted from the page's menu", |w| {
        let edits = w.viewer().unwrap().edits_sent();
        let words = Ok(Clip::Text("92/100".into()));
        vec![Message::PastedOnPage(target(w), edits, words)]
    }),
    ("picture file dropped", |w| {
        vec![Message::DroppedImage(Some(picture()), target(w))]
    }),
];

fn waits(window: &mut PdfWindow, row: &str) {
    assert_eq!(window.save_state(), SaveState::Saving, "{row}");
    assert!(!window.share_status().permits(true), "{row}");
    assert!(!window.is_settled(), "{row}");
    assert!(window.live_reload_deferred_by_operation(), "{row}");
    assert!(window.redact_question_refused(), "{row}");
    window.notice = None;
}

#[test]
fn everything_on_its_way_is_waited_for_and_then_in_the_file() {
    for (row, begin) in ROWS {
        let (_dir, path, mut a) = open(&WIDTHS);
        assert_eq!(a.save_state(), SaveState::Saved);
        let held = begin(&mut a);
        waits(&mut a, row);
        give(&mut a, held);
        assert_eq!(a.notice(), None, "{row}");
        save(&mut a);
        assert_eq!(a.save_state(), SaveState::Saved, "{row}");
        assert_eq!(marks(&path), [1, 0, 0, 0, 0], "{row}");
    }
}

#[test]
fn an_answer_that_is_lost_or_refused_never_keeps_the_window_open() {
    for (row, begin) in ROWS {
        for refused in [false, true] {
            let (_dir, path, mut a) = open(&WIDTHS);
            let held = begin(&mut a);
            if refused {
                let removing = remove(&mut a, &[4]);
                settle(&mut a, removing);
                assert_eq!(a.save_state(), SaveState::Saving, "{row}");
                give(&mut a, held);
                assert!(a.notice().is_some(), "{row}");
            } else {
                drop(held);
            }
            save(&mut a);
            assert_eq!(a.save_state(), SaveState::Saved, "{row}");
            assert_eq!(marks(&path).iter().sum::<usize>(), 0, "{row}");
        }
    }
}

#[test]
fn a_moved_magnifier_is_where_it_was_left_or_where_the_file_has_it() {
    let [first, second, third] =
        [(70., 70.), (100., 100.), (120., 150.)].map(|(x, y)| Point { x, y });
    let center = |path: &Path| {
        let marks = MupdfEngine.open(path).unwrap().annotations(0).unwrap();
        assert_eq!(marks.len(), 1);
        marks[0].rect.center()
    };
    let near = |a: Point, b: Point| (a.x - b.x).abs() < 2. && (a.y - b.y).abs() < 2.;
    for refused in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let placed = magnify(&mut a);
        give(&mut a, placed);
        save(&mut a);
        assert!(near(center(&path), first));
        show_display(&mut a);
        let older = drag(&mut a, Tool::Select, first, second);
        let newer = drag(&mut a, Tool::Select, second, third);
        waits(&mut a, "moved");
        if refused {
            let removing = remove(&mut a, &[4]);
            settle(&mut a, removing);
        }
        give(&mut a, newer);
        give(&mut a, older);
        save(&mut a);
        assert_eq!(a.save_state(), SaveState::Saved);
        let expected = if refused { first } else { third };
        assert!(near(center(&path), expected), "{:?}", center(&path));
        let viewer = a.viewer_mut().unwrap();
        if let Some(shown) = viewer.markup.get(&0) {
            assert!(near(shown.annotations[0].rect.center(), expected));
        }
        assert_eq!(a.notice().is_some(), refused);
    }
}

#[test]
fn words_marked_on_two_pages_not_read_yet_are_both_marked() {
    for changed in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let mut held = Vec::new();
        for page in [2, 3] {
            let viewer = a.viewer_mut().unwrap();
            viewer.texts.remove(&page);
            viewer.replace_selection(Some(TextSelection {
                anchor: (page, Point::new(30., 90.)),
                focus: (page, Point::new(150., 105.)),
                granularity: Granularity::Line,
            }));
            held.push(a.update(Message::PillHighlight));
        }
        waits(&mut a, "highlights");
        if changed {
            let removing = remove(&mut a, &[4]);
            settle(&mut a, removing);
            assert!(a.notice().is_some());
        }
        settle(&mut a, Task::batch(held));
        save(&mut a);
        assert_eq!(a.save_state(), SaveState::Saved);
        let expected: &[usize] = if changed { &[0; 4] } else { &[0, 0, 1, 1, 0] };
        assert_eq!(marks(&path), expected);
    }
}

/// Runs `task` and what it leads to until `done`, keeping back what would
/// open the Mac's print panel and the clock that asks whether to go on.
fn run_until(
    window: &mut PdfWindow,
    task: Task<Message>,
    done: impl Fn(&PdfWindow, &[Message]) -> bool,
) -> Vec<Message> {
    let mut tasks: Vec<_> = iced_runtime::task::into_stream(task).into_iter().collect();
    let mut kept = Vec::new();
    let started = std::time::Instant::now();
    while !done(window, &kept) {
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
        let mut messages = Vec::new();
        tasks.retain_mut(|task| {
            loop {
                match task.next().now_or_never() {
                    Some(Some(iced_runtime::Action::Output(message))) => messages.push(message),
                    Some(Some(_)) => {}
                    answer => return answer.is_none(),
                }
            }
        });
        if messages.is_empty() {
            // waits: a pause between two looks.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        for message in messages {
            match message {
                Message::PrintReady(..) => kept.push(message),
                Message::ArrivalLate => {}
                message => tasks.extend(iced_runtime::task::into_stream(window.update(message))),
            }
        }
    }
    kept
}

fn marks_in(bytes: &[u8]) -> usize {
    let copy = MupdfEngine.open_bytes(bytes).unwrap();
    assert_eq!(copy.page_count().unwrap(), WIDTHS.len());
    copy.annotations(0).unwrap().len()
}

#[test]
fn what_leaves_the_pdf_holds_everything_that_was_on_its_way() {
    for (row, begin) in ROWS {
        let (dir, path, mut a) = open(&WIDTHS);
        let held = begin(&mut a);
        let copy = dir.path().join("Copy.pdf");
        export(&mut a, Format::Pdf, false);
        let exporting = save_as(&mut a, &copy);
        let printing = a.print();
        let (asking, combined) = a.snapshot_for_combine().unwrap();
        let (sending, sent) = a.export_document();
        assert_eq!(a.leaving.len(), 4, "{row}");
        assert_eq!(a.notice(), Some(crate::fl!("arrival-wait").as_str()));
        let mut tasks = vec![exporting, printing, asking, sending];
        for message in held {
            tasks.push(a.update(message));
        }
        let kept = run_until(&mut a, Task::batch(tasks), |w, kept| {
            copy.exists() && !kept.is_empty() && w.leaving.is_empty()
        });
        let Message::PrintReady(Ok(print), _) = &kept[0] else {
            panic!("{row}: {kept:?}")
        };
        assert_eq!(marks_in(&std::fs::read(&copy).unwrap()), 1, "{row}");
        assert_eq!(marks_in(&std::fs::read(&**print).unwrap()), 1, "{row}");
        assert_eq!(marks_in(&block_on(combined).unwrap()), 1, "{row}");
        assert_eq!(marks_in(&block_on(sent.unwrap()).unwrap()), 1, "{row}");
        save(&mut a);
        assert_eq!(marks(&path), [1, 0, 0, 0, 0], "{row}");
    }
}

#[test]
fn what_leaves_the_pdf_holds_the_pages_that_were_on_their_way() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let map = a.viewer().unwrap().page_map();
    let id = a.queue_pending_insert(map, Some(0));
    waits(&mut a, "pages");
    let printing = a.print();
    let (asking, combined) = a.snapshot_for_combine().unwrap();
    let (sending, sent) = a.export_document();
    assert_eq!(a.leaving.len(), 3);
    let arriving = a.insert_read(id, Ok(vec![one_page(300)]));
    let tasks = Task::batch([printing, asking, sending, arriving]);
    let kept = run_until(&mut a, tasks, |w, kept| {
        !kept.is_empty() && w.leaving.is_empty()
    });
    let Message::PrintReady(Ok(print), _) = &kept[0] else {
        panic!("{kept:?}")
    };
    let expected = [300, 200, 210, 220, 230, 240];
    assert_eq!(on_disk(print), expected);
    for copy in [combined, sent.unwrap()] {
        let copied = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(copied.path(), block_on(copy).unwrap()).unwrap();
        assert_eq!(on_disk(copied.path()), expected);
    }
    save(&mut a);
    assert!(!a.arriving());
    assert_eq!(on_disk(&path), expected);
}

/// Dropped files that come only after the drop was taken, as from a drive
/// that is slow to answer.
#[test]
fn dropped_files_are_read_beside_the_window_and_keep_their_gap() {
    for (with_page, moved) in [(true, false), (true, true), (false, false)] {
        let (dir, path, mut a) = open(&WIDTHS);
        let (page, words) = (dir.path().join("Late.pdf"), dir.path().join("Late.md"));
        let mut files = vec![words.clone()];
        files.extend(with_page.then(|| page.clone()));
        let gap = DropTarget::PagesGap(1);
        let dropped = Dropped::Files(files);
        let (reading, left, taken) = a.drop_in_with_target(5., 5., dropped, Drag::Copy, false, gap);
        assert!(taken && left.is_empty() && a.arriving());
        std::fs::write(&page, one_page(300)).unwrap();
        std::fs::write(&words, "Notes").unwrap();
        if moved {
            let moving = a.viewer_mut().unwrap().move_pages(&[4], 0);
            let moving = a.viewer_task(moving);
            deliver(&mut a, moving);
        }
        let mut opened = Vec::new();
        for answer in super::super::tests::all_outputs(reading) {
            if let Message::OpenDropped(files, _held) = answer {
                opened.extend(files);
            } else {
                let task = a.update(answer);
                deliver(&mut a, task);
            }
        }
        assert_eq!(opened, [words]);
        assert!(!a.arriving());
        let cancelled = crate::fl!("pages-insert-cancelled");
        let expected: &[u32] = match (with_page, moved) {
            (true, false) => &[200, 300, 210, 220, 230, 240],
            (true, true) => &[240, 200, 210, 220, 230],
            _ => &WIDTHS,
        };
        assert_eq!(shown(&a), expected);
        assert_eq!(a.notice(), moved.then_some(cancelled.as_str()));
        save(&mut a);
        assert_eq!(on_disk(&path), expected);
    }
}

#[test]
fn a_long_wait_asks_and_either_goes_on_or_stops() {
    for go_on in [true, false] {
        let (dir, path, mut a) = open(&WIDTHS);
        let held = magnify(&mut a);
        let copy = dir.path().join("Copy.pdf");
        export(&mut a, Format::Pdf, false);
        let _ = save_as(&mut a, &copy);
        let (_, combined) = a.snapshot_for_combine().unwrap();
        let _ = a.update(Message::ArrivalLate);
        assert!(a.sheet_open());
        assert_eq!(
            block_on(combined).unwrap_err(),
            crate::fl!("pages-redact-wait")
        );
        let _ = a.update(Message::AnswerLate(true));
        assert!(a.sheet_open() && a.leaving.len() == 1);
        // waits: until the question can be answered.
        std::thread::sleep(crate::ui::component::STANDS);
        let answered = a.update(Message::AnswerLate(go_on));
        assert!(!a.sheet_open() && a.leaving.is_empty());
        if go_on {
            run_until(&mut a, answered, |w, _| !w.has_exports_running());
            assert_eq!(marks_in(&std::fs::read(&copy).unwrap()), 0);
        }
        assert_eq!(copy.exists(), go_on);
        assert_eq!(a.save_state(), SaveState::Saving);
        give(&mut a, held);
        save(&mut a);
        assert_eq!(copy.exists(), go_on);
        assert_eq!(marks(&path), [1, 0, 0, 0, 0]);
    }
}

#[test]
fn a_question_goes_away_when_the_answer_arrives() {
    let (dir, _path, mut a) = open(&WIDTHS);
    let held = magnify(&mut a);
    let copy = dir.path().join("Copy.pdf");
    export(&mut a, Format::Pdf, false);
    let _ = save_as(&mut a, &copy);
    let _ = a.update(Message::ArrivalLate);
    assert!(a.sheet_open());
    give(&mut a, held);
    assert!(!a.sheet_open());
    assert_eq!(marks_in(&std::fs::read(&copy).unwrap()), 1);
}

#[test]
fn closing_without_what_never_came_still_writes_everything_else() {
    for comes in [false, true] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let held = magnify(&mut a);
        let mut annotation = Annotation::new("grade", Kind::Note, Rect::new(0., 0., 24., 24.));
        annotation.contents = "92/100".into();
        let add = AgentEdit::Add {
            page: 2,
            annotation,
        };
        let add = a.update(Message::Edit(EditMessage::Agent(Box::new(add))));
        deliver(&mut a, add);
        assert!(a.ask_late_close() && a.sheet_open());
        let closing = if comes {
            let mut closing = Vec::new();
            for message in held {
                let task = a.update(message);
                closing.extend(crate::with_autosave_delay(
                    std::time::Duration::from_millis(15),
                    || super::super::tests::all_outputs(task),
                ));
            }
            closing
        } else {
            // waits: until the question can be answered.
            std::thread::sleep(crate::ui::component::STANDS);
            let answered = a.update(Message::AnswerLate(true));
            let closing = super::super::tests::all_outputs(answered);
            assert_eq!(a.save_state(), SaveState::Owed);
            closing
        };
        assert!(!a.sheet_open());
        let closes = |message: &Message| matches!(message, Message::CloseWindow);
        assert!(closing.iter().any(closes));
        let rest = closing.into_iter().filter(|message| !closes(message));
        give(&mut a, rest.collect());
        save(&mut a);
        assert_eq!(a.save_state(), SaveState::Saved);
        assert_eq!(marks(&path), [usize::from(comes), 0, 1, 0, 0]);
    }
}

#[test]
fn quick_print_pressed_twice_opens_one_panel() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    let held = magnify(&mut a);
    let mut tasks = vec![a.print(), a.print()];
    assert_eq!(a.leaving.len(), 1, "while something arrives");
    for message in held {
        tasks.push(a.update(message));
    }
    assert!(a.leaving.is_empty() && a.printing.any());
    assert_eq!(a.print().units(), 0, "while its copy is made");
    let kept = run_until(&mut a, Task::batch(tasks), |_, kept| !kept.is_empty());
    assert_eq!(kept.len(), 1);
    drop(kept);
    assert!(a.print().units() > 0, "a later press prints again");
}
