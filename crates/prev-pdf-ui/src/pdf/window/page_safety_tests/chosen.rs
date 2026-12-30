//! What was chosen, pasted or dragged stays with its page while others move.
use super::arrivals::{hold_page_three, move_pointer, one_page};
use super::*;
use crate::paste::Clip;
use crate::pdf::export::Format;
use crate::ui::reading::actions::PageAction;

type Place = PastePlace;

fn pressed(window: &PdfWindow) -> Place {
    window.paste_place().unwrap()
}

fn pasted(place: &Place, clip: Clip) -> Message {
    Message::Pasted(place.clone(), Ok(clip))
}

fn plain_text(place: &Place, text: &str) -> Message {
    Message::PastedText(place.clone(), Some(text.into()))
}

fn on_page(window: &PdfWindow, text: &str) -> Message {
    let viewer = window.viewer().unwrap();
    let at = drag_ui::ImageDrop::on(viewer, 0, Point::new(60., 60.));
    Message::PastedOnPage(at, viewer.edits_sent(), Ok(Clip::Text(text.into())))
}

fn stamped(window: &PdfWindow) -> Message {
    let viewer = window.viewer().unwrap();
    let at = drag_ui::ImageDrop::on(viewer, 0, Point::new(60., 60.));
    Message::ImageStamp(at, viewer.edits_sent(), Ok(Clip::Image(picture())))
}

fn area(window: &PdfWindow) -> Message {
    let area = drag_ui::AreaPicture::pack(&picture()).unwrap();
    Message::AreaDragReady(window.drag_ticket, Ok(area))
}

fn released(window: &mut PdfWindow) {
    window.pointer_released();
}

fn told(window: &PdfWindow, title: &str) -> Message {
    let title = title.into();
    let about = prev_pdf::engine::Metadata {
        title,
        ..Default::default()
    };
    Message::MetadataLoaded(window.viewer_generation, about)
}

pub(super) fn settle(window: &mut PdfWindow, task: Task<Message>) {
    crate::with_autosave_delay(std::time::Duration::from_millis(15), || {
        let mut queue = vec![task];
        while let Some(task) = queue.pop() {
            for message in super::super::tests::all_outputs(task) {
                queue.push(window.update(message));
            }
        }
    });
}

fn choose(window: &mut PdfWindow, pages: &[usize]) {
    window.viewer_mut().unwrap().selected_pages = pages.iter().copied().collect();
}

fn show(window: &mut PdfWindow, page: usize) {
    let go = window.update(Message::Viewer(PdfMessage::GoTo { page, point: None }));
    deliver(window, go);
    assert_eq!(window.viewer().unwrap().current, page);
}

pub(super) fn remove(window: &mut PdfWindow, pages: &[usize]) -> Task<Message> {
    choose(window, pages);
    let removing = window.viewer_mut().unwrap().remove_pages();
    window.viewer_task(removing)
}

pub(super) fn export(window: &mut PdfWindow, format: Format, selected_only: bool) {
    let _ = window.update(Message::PageAction(PageAction::Export));
    for choice in [
        ExportMessage::Format(format),
        ExportMessage::SelectedOnly(selected_only),
    ] {
        let _ = window.update(Message::Export(choice));
    }
    assert!(window.export_dialog.is_some());
}

pub(super) fn save_as(window: &mut PdfWindow, to: &Path) -> Task<Message> {
    let to = ExportMessage::Target(Ok(Some(to.to_owned())));
    window.update(Message::Export(to))
}

fn pictures(folder: &Path) -> Vec<u32> {
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|path| {
            let bytes = std::fs::read(path).unwrap();
            let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
            (width as f32 * 72. / 150. / 10.).round() as u32 * 10
        })
        .collect()
}

pub(super) fn replaced(path: &Path, widths: &[u32]) {
    let (_dir, new, _window) = open(widths);
    let beside = path.with_extension("new");
    std::fs::copy(new, &beside).unwrap();
    std::fs::rename(beside, path).unwrap();
}

fn reload(window: &mut PdfWindow) {
    let task = window.update(Message::FileChangedOnDisk);
    settle(window, task);
}

#[test]
fn an_export_holds_the_chosen_pages_while_a_page_arrives() {
    // only: what a PDF is exported as; other files have no pages to choose.
    for format in [Format::Pdf, Format::Png] {
        for (selected_only, expected) in [
            (true, vec![210, 230]),
            (false, vec![300, 200, 210, 220, 230, 240]),
        ] {
            let (_dir, path, mut a) = open(&WIDTHS);
            choose(&mut a, &[1, 3]);
            export(&mut a, format, selected_only);
            let map = a.viewer().unwrap().page_map();
            let id = a.queue_pending_insert(map, Some(0));
            let arriving = a.insert_read(id, Ok(vec![one_page(300)]));
            let folder = tempfile::tempdir().unwrap();
            let copy = folder.path().join(format!("Copy.{}", format.extension()));
            let exporting = save_as(&mut a, &copy);
            assert_eq!(a.save_state(), SaveState::Saving);
            settle(&mut a, Task::batch([arriving, exporting]));
            assert!(!a.has_exports_running());
            let copied = match format {
                Format::Pdf => on_disk(&copy),
                _ => pictures(folder.path()),
            };
            assert_eq!(copied, expected, "{selected_only}");
            save(&mut a);
            assert_eq!(on_disk(&path), [300, 200, 210, 220, 230, 240]);
        }
    }
}

#[test]
fn an_export_waiting_for_a_note_color_holds_the_page_it_was_asked_for() {
    let (dir, _path, mut a) = open(&WIDTHS);
    let mut note = Annotation::new("late", Kind::Note, Rect::new(0., 0., 24., 24.));
    note.contents = "Units".into();
    let add = AgentEdit::Add {
        page: 3,
        annotation: note,
    };
    let add = a.update(Message::Edit(EditMessage::Agent(Box::new(add))));
    deliver(&mut a, add);
    save(&mut a);
    a.viewer_mut().unwrap().markup.remove(&3);
    let color = a.update(Message::SetNoteColor(3, "late".into(), Rgb::BLACK));
    assert_eq!(a.pending_note_colors, 1);
    let _ = a.update(Message::Viewer(PdfMessage::GoTo {
        page: 1,
        point: None,
    }));
    export(&mut a, Format::Pdf, true);
    let copy = dir.path().join("Copy.pdf");
    let exporting = save_as(&mut a, &copy);
    let _ = a.update(Message::Viewer(PdfMessage::GoTo {
        page: 4,
        point: None,
    }));
    assert_eq!(a.viewer().unwrap().current, 4);
    settle(&mut a, Task::batch([color, exporting]));
    assert_eq!(on_disk(&copy), [210]);
}

#[test]
fn an_export_ends_with_a_notice_once_its_pages_are_gone() {
    for saving in [false, true] {
        let (dir, path, mut a) = open(&WIDTHS);
        choose(&mut a, &[1]);
        export(&mut a, Format::Pdf, true);
        let removing = remove(&mut a, &[1]);
        let copy = dir.path().join("Copy.pdf");
        let exporting = if saving {
            save_as(&mut a, &copy)
        } else {
            Task::none()
        };
        settle(&mut a, Task::batch([removing, exporting]));
        assert!(!copy.exists());
        assert!(a.export_dialog.is_none() && !a.has_exports_running());
        let gone = crate::fl!("pages-export-pages-gone");
        assert_eq!(a.notice(), Some(gone.as_str()));
        save(&mut a);
        assert_eq!(on_disk(&path), [200, 220, 230, 240]);
    }
}

#[test]
fn an_export_from_a_second_tab_waits_for_the_first_tabs_page_change() {
    let (dir, _path, mut a) = open(&WIDTHS);
    let (mut b, ready) = a.duplicate_tab().unwrap();
    deliver(&mut b, ready);
    choose(&mut b, &[2]);
    export(&mut b, Format::Pdf, true);
    let removing = remove(&mut a, &[0]);
    sync(&mut a, &mut b);
    let copy = dir.path().join("Copy.pdf");
    let exporting = save_as(&mut b, &copy);
    settle(&mut b, exporting);
    deliver(&mut a, removing);
    let changes: Vec<_> = [a.take_tab_changes(), b.take_tab_changes()]
        .into_iter()
        .flatten()
        .collect();
    let _ = a.sync_tab_changes(&changes);
    let told = b.sync_tab_changes(&changes);
    settle(&mut b, told);
    assert!(!b.has_exports_running());
    assert_eq!(on_disk(&copy), [220]);
}

#[test]
fn a_changed_file_waits_until_the_pointer_lets_go() {
    use prev_store::settings::EraserMode;
    for hold in ["page", "stroke", "object eraser", "circle eraser"] {
        let (_dir, path, mut a) = open(&WIDTHS);
        let v = a.viewer_mut().unwrap();
        let at = v.layout.to_document(0, Point::new(65., 75.)).unwrap();
        match hold {
            "page" => hold_page_three(&mut a),
            _ => {
                v.edit.tool = Tool::Eraser;
                match hold {
                    "stroke" => v.edit.tool = Tool::Draw,
                    "circle eraser" => v.edit.tools.eraser_mode = EraserMode::Circle,
                    _ => v.edit.tools.eraser_mode = EraserMode::Object,
                }
                let _ = a.update(Message::Viewer(PdfMessage::Press {
                    x: at.0,
                    y: at.1,
                    clicks: 1,
                    link: None,
                }));
            }
        }
        replaced(&path, &[300, 310]);
        reload(&mut a);
        assert_eq!(shown(&a), WIDTHS, "{hold}");
        if hold == "stroke" {
            continue;
        }
        let let_go = match hold {
            "page" => a.update(Message::ThumbnailsReleased),
            _ => a.update(Message::Viewer(PdfMessage::Release { x: at.0, y: at.1 })),
        };
        settle(&mut a, let_go);
        reload(&mut a);
        assert_eq!(shown(&a), [300, 310], "{hold}");
    }
}

#[test]
fn a_slow_paste_lands_where_it_was_pressed_or_nowhere() {
    type Late = fn(&Place) -> Message;
    let kinds: [(&str, Late); 3] = [
        ("picture", |place| pasted(place, Clip::Image(picture()))),
        ("text", |place| pasted(place, Clip::Text("92/100".into()))),
        ("plain text", |place| plain_text(place, "92/100")),
    ];
    for (kind, late) in kinds {
        for mode in [ViewMode::Continuous, ViewMode::SinglePage] {
            for removed in [false, true] {
                let (_dir, path, mut a) = open(&WIDTHS);
                let set = a.update(Message::Viewer(PdfMessage::SetMode(mode)));
                deliver(&mut a, set);
                show(&mut a, 1);
                let place = pressed(&a);
                show(&mut a, 3);
                if removed {
                    let removing = remove(&mut a, &[0]);
                    deliver(&mut a, removing);
                }
                let late = a.update(late(&place));
                deliver(&mut a, late);
                save(&mut a);
                let saved = MupdfEngine.open(&path).unwrap();
                let marks: Vec<_> = (0..saved.page_count().unwrap())
                    .map(|page| saved.annotations(page).unwrap().len())
                    .collect();
                if removed {
                    assert_eq!(marks, [0; 4], "{kind}");
                    let refused = crate::fl!("pdf-paste-refused");
                    assert_eq!(a.notice(), Some(refused.as_str()), "{kind}");
                } else {
                    assert_eq!(marks, [0, 1, 0, 0, 0], "{kind}");
                    assert_eq!(a.notice(), None, "{kind}");
                }
            }
        }
    }
}

#[test]
fn a_drag_out_that_is_ready_late_does_not_start() {
    for what in ["pages", "area"] {
        for (let_go, again, drags) in [(false, false, 1), (true, false, 0), (true, true, 0)] {
            let (_dir, _path, mut a) = open(&WIDTHS);
            let ready = if what == "pages" {
                hold_page_three(&mut a);
                move_pointer(&mut a, 90., 5000.);
                let preparing = a.drag_pages_out();
                super::super::tests::test_output(preparing)
            } else {
                area(&a)
            };
            if let_go {
                let up = a.update(Message::ThumbnailsReleased);
                deliver(&mut a, up);
                released(&mut a);
            }
            if again {
                hold_page_three(&mut a);
            }
            crate::dnd::TEST_DRAGS.set(Some(Vec::new()));
            let _ = a.update(ready);
            let started = crate::dnd::TEST_DRAGS.take().unwrap();
            assert_eq!(started.len(), drags, "{what} {let_go} {again}");
            assert_eq!(a.notice(), None);
        }
    }
}

#[test]
fn an_area_dragged_out_is_packed_before_the_window_hears_of_it() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    let showing = a.update(Message::Viewer(PdfMessage::ViewChanged(Area {
        x: 0.,
        y: 0.,
        width: 800.,
        height: 600.,
    })));
    settle(&mut a, showing);
    super::arriving::show_display(&mut a);
    let viewer = a.viewer().unwrap();
    let rect = Rect::new(30., 80., 130., 120.);
    let drawn = block_on(viewer.render_area(0, rect).unwrap()).unwrap();
    let out = a.drag_out(crate::pdf::viewer::editing::Outgoing::Area(0, rect));
    let Message::AreaDragReady(_, Ok(area)) = super::super::tests::test_output(out) else {
        panic!("the area is ready to drag");
    };
    let packed = ::image::load_from_memory(&area.png).unwrap().to_rgba8();
    assert_eq!(packed.dimensions(), (drawn.width, drawn.height));
    assert!(packed.into_raw() == drawn.pixels && area.icon.is_some());
}

#[test]
fn note_cards_follow_their_pages_before_the_list_is_read_again() {
    let (_dir, _path, mut a) = open(&WIDTHS);
    let opened = a.update(Message::ShowSidebar(Some(Sidebar::Notes)));
    deliver(&mut a, opened);
    for page in [1, 3] {
        let mut annotation = Annotation::new("same", Kind::Note, Rect::new(0., 0., 24., 24.));
        annotation.contents = format!("Page {page}");
        let add = AgentEdit::Add { page, annotation };
        let add = a.update(Message::Edit(EditMessage::Agent(Box::new(add))));
        settle(&mut a, add);
    }
    a.expanded_notes.insert((3, "same".into()));
    let cards = |a: &PdfWindow| -> Vec<(usize, String)> {
        a.notes
            .iter()
            .map(|(page, notes)| (*page, notes[0].contents.clone()))
            .collect()
    };
    assert_eq!(cards(&a), [(1, "Page 1".into()), (3, "Page 3".into())]);
    let moving = a.viewer_mut().unwrap().move_pages(&[3], 0);
    let moving = a.viewer_task(moving);
    for message in super::super::tests::all_outputs(moving) {
        let _ = a.update(message);
    }
    assert_eq!(shown(&a), [230, 200, 210, 220, 240]);
    assert_eq!(cards(&a), [(0, "Page 3".into()), (2, "Page 1".into())]);
    assert!(a.expanded_notes.contains(&(0, "same".into())) && a.expanded_notes.len() == 1);
    let removing = remove(&mut a, &[0]);
    for message in super::super::tests::all_outputs(removing) {
        let _ = a.update(message);
    }
    assert_eq!(cards(&a), [(1, "Page 1".into())]);
    assert!(a.expanded_notes.is_empty());
}

#[test]
fn an_answer_for_the_file_before_a_reload_changes_nothing() {
    let (_dir, path, mut a) = open(&WIDTHS);
    let _ = a.update(Message::ToggleInspector);
    let _ = a.update(told(&a, "Before"));
    let late = told(&a, "Before");
    replaced(&path, &[300, 310]);
    for held in [on_page(&a, "92/100"), stamped(&a)] {
        reload(&mut a);
        assert_eq!(shown(&a), WIDTHS);
        drop(held);
    }
    reload(&mut a);
    assert_eq!(shown(&a), [300, 310]);
    let title = |a: &PdfWindow| a.inspector.clone().unwrap().map(|about| about.title);
    assert_eq!(title(&a), Some(String::new()));
    let _ = a.update(late);
    assert_eq!(title(&a), Some(String::new()));
    let now = on_page(&a, "92/100");
    let task = a.update(now);
    deliver(&mut a, task);
    save(&mut a);
    assert_eq!(notes_on_disk(&path), ["92/100"]);
}
