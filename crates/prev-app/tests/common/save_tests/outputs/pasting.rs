//! Pages copied in one student's PDF, and where ⌘V may put them.
use super::*;
use pdf_window::{Message as P, PageAction};
use prev::paste::Clip;
use prev::pdf::viewer::PdfMessage;

mod files;

const PAGES: usize = 2;

fn essay(d: &mut Driver, dir: &Path, student: &str) -> (window::Id, PathBuf) {
    let path = dir.join(student).join("essay.pdf");
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    blank_packet(&path, PAGES);
    let id = d.open(&path);
    d.edit(id, note(student));
    (id, path)
}

fn copy_page(d: &mut Driver, id: window::Id) {
    d.page_action(d.prev.doc(id), PageAction::Copy);
    let copied = prev::fl!("pages-copied", count = 1);
    assert!(d.run_until(LIMIT, |d| d.pdf(id).unwrap().notice() == Some(&copied)));
}

fn paste(d: &mut Driver, id: window::Id, clip: Clip) {
    let place = d.pdf(id).unwrap().paste_place().unwrap();
    d.send_pdf(d.prev.doc(id), P::Pasted(place, Ok(clip)));
}

fn on_disk(path: &Path) -> Vec<Vec<String>> {
    let file = MupdfEngine.open(path).unwrap();
    (0..file.page_count().unwrap())
        .map(|page| {
            let notes = file.annotations(page).unwrap();
            notes.into_iter().map(|note| note.contents).collect()
        })
        .collect()
}

fn has_pages(d: &mut Driver, id: window::Id, count: usize) -> bool {
    d.run_until(LIMIT, |d| {
        let viewer = d.viewer(id);
        viewer.page_count() == count && !viewer.page_change_pending()
    })
}

/// A test has a clipboard of its own, with nothing on it that Cove can read.
#[test]
fn pages_copied_before_something_else_stay_out_of_another_students_file() {
    for thumbnails in [true, false] {
        let dir = test_folder();
        let mut d = Driver::timed(15);
        let (blue, blue_path) = essay(&mut d, dir.path(), "Blue");
        let (omar, omar_path) = essay(&mut d, dir.path(), "Omar");
        copy_page(&mut d, blue);

        let doc = d.prev.doc(omar);
        if thumbnails {
            let show = d.prev.shortcut(doc, Action::Thumbnails);
            d.add(show);
            d.send_pdf(doc, P::ThumbnailPressed(1));
            d.send_pdf(doc, P::ThumbnailsReleased);
        }
        let task = d.prev.shortcut(doc, Action::Paste);
        d.add(task);
        let nothing = prev::fl!("pdf-nothing-to-paste");
        let answered = d.run_until(LIMIT, |d| {
            d.pdf(omar).unwrap().notice() == Some(&nothing) || d.viewer(omar).page_count() != PAGES
        });
        assert!(answered, "{thumbnails}");
        paste(&mut d, omar, Clip::Text("94".into()));
        d.close_and_wait(omar, LIMIT);
        d.close_and_wait(blue, LIMIT);
        let omars: [&[&str]; PAGES] = if thumbnails {
            [&["Omar"], &["94"]]
        } else {
            [&["Omar", "94"], &[]]
        };
        assert_eq!(on_disk(&omar_path), omars);
        assert_eq!(on_disk(&blue_path), [["Blue"].as_slice(), &[]]);
    }
}

#[test]
fn pages_just_copied_are_pasted_in_any_window_or_tab() {
    for place in ["the same file", "another window", "another tab", "the menu"] {
        let dir = test_folder();
        let mut d = Driver::timed(15);
        let (blue, blue_path) = essay(&mut d, dir.path(), "Blue");
        let (mut into, mut path) = (blue, blue_path.clone());
        if place != "the same file" {
            (into, path) = essay(&mut d, dir.path(), "Omar");
        }
        if place == "another tab" {
            d.close_and_wait(into, LIMIT);
            into = blue;
        }
        copy_page(&mut d, blue);
        if place == "another tab" {
            let open = (d.prev).open_from(vec![path.clone()], OpenFrom::Strip(blue));
            d.add(open);
            assert!(d.run_until(LIMIT, |d| {
                d.tabs(blue).len() == 2
                    && d.pdf(blue)
                        .is_some_and(|p| p.path() == path && p.viewer().is_some())
            }));
        }
        if place == "the menu" {
            paste(&mut d, into, Clip::Nothing);
            d.page_action(d.prev.doc(into), PageAction::Paste);
        } else {
            paste(&mut d, into, Clip::Pages);
        }
        assert!(has_pages(&mut d, into, PAGES + 1), "{place}");
        for (action, count) in [(Action::Undo, PAGES), (Action::Redo, PAGES + 1)] {
            let task = d.prev.shortcut(d.prev.doc(into), action);
            d.add(task);
            assert!(has_pages(&mut d, into, count), "{place}");
        }
        d.close_and_wait(into, LIMIT);
        let first = if path == blue_path { "Blue" } else { "Omar" };
        let first = [first];
        let pages = [first.as_slice(), &["Blue"], &[]];
        assert_eq!(on_disk(&path), pages, "{place}");
        if path != blue_path {
            if into != blue {
                d.close_and_wait(blue, LIMIT);
            }
            assert_eq!(on_disk(&blue_path), [["Blue"].as_slice(), &[]], "{place}");
        }
    }
}

#[test]
fn copied_pages_go_in_where_paste_was_pressed() {
    let dir = test_folder();
    let mut d = Driver::timed(15);
    let (blue, _) = essay(&mut d, dir.path(), "Blue");
    let (omar, omar_path) = essay(&mut d, dir.path(), "Omar");
    copy_page(&mut d, blue);
    let place = d.pdf(omar).unwrap().paste_place().unwrap();
    let doc = d.prev.doc(omar);
    let next = PdfMessage::GoTo {
        page: 1,
        point: None,
    };
    d.send_viewer(doc, next);
    assert_eq!(d.viewer(omar).current, 1);
    d.send_pdf(doc, P::Pasted(place, Ok(Clip::Pages)));
    assert!(has_pages(&mut d, omar, PAGES + 1));
    d.close_and_wait(omar, LIMIT);
    let pages: [&[&str]; PAGES + 1] = [&["Omar"], &["Blue"], &[]];
    assert_eq!(on_disk(&omar_path), pages);
}
