//! Actual application dispatch, only generated files, no native windows.
use super::*;
use crate::app::save_tests::{Driver, field_on_disk, fill, form_in_folder, form_pdf};
use std::{fs, time::Duration};

const LIMIT: Duration = Duration::from_secs(8);

pub(super) fn three_tabs() -> (tempfile::TempDir, Driver, window::Id, [PathBuf; 3]) {
    let (dir, a) = form_in_folder();
    let b = a.with_file_name("middle.pdf");
    let c = a.with_file_name("last.pdf");
    for path in [&b, &c] {
        fs::write(path, form_pdf()).unwrap();
    }
    let (mut d, window) = Driver::new().with_file(&a);
    d.send(Message::WindowFocused(window));
    d.send(Message::External(External::OpenPaths(vec![
        b.clone(),
        c.clone(),
    ])));
    assert!(d.run_until(LIMIT, |d| {
        d.prev.open_batches.is_empty() && d.prev.windows[&window].tabs.iter().all(|tab| {
            matches!(&tab.content, Content::Document(doc) if doc.pdf.as_ref().is_some_and(|pdf| pdf.viewer().is_some()))
        })
    }));
    assert_eq!(d.prev.title(window), "middle.pdf");
    (dir, d, window, [a, b, c])
}

pub(super) fn reopen(window: window::Id) -> Message {
    Message::Key(
        window,
        Key::Character("T".into()),
        Modifiers::COMMAND | Modifiers::SHIFT,
    )
}

pub(super) fn paths(d: &Driver, window: window::Id) -> Vec<PathBuf> {
    d.prev.windows[&window]
        .tabs
        .iter()
        .filter_map(|tab| match &tab.content {
            Content::Document(doc) => Some(doc.shown_path().to_owned()),
            Content::Start(_) => None,
        })
        .collect()
}

#[test]
fn command_shift_t_reopens_a_saved_tab_in_its_slot_without_replaying_the_grade() {
    let (_dir, mut d, window, files) = three_tabs();
    let old = d.prev.doc(window);
    d.edit(window, fill(&files[1], "Private test grade"));
    d.send(Message::Perform(window, Action::CloseWindow));
    assert!(d.prev.tab(old).is_some(), "still waiting for the save");
    d.send(reopen(window));
    assert!(d.run_until(LIMIT, |d| d.prev.tab(old).is_none()));
    assert_eq!(field_on_disk(&files[1], "name").value, "Private test grade");
    let saved = fs::read(&files[1]).unwrap();
    d.send(reopen(window));
    assert!(
        d.run_until(Duration::from_secs(3), |d| {
            paths(d, window) == files
                && d.prev.title(window) == "middle.pdf"
                && d.pdf(window).and_then(PdfWindow::viewer).is_some()
        }),
        "the successfully closed document did not reopen in its former slot"
    );
    assert_ne!(d.prev.doc(window), old);
    assert_eq!(d.prev.save_state(d.prev.doc(window)), SaveState::Saved);
    assert_eq!(fs::read(&files[1]).unwrap(), saved);
    assert_eq!(field_on_disk(&files[0], "name").value, "");
    assert_eq!(field_on_disk(&files[2], "name").value, "");
}

/// Compares the last tab opened with another, and gives the three as the row
/// shows them: the two pages at its ends and the waiting tab between them.
fn compare(d: &mut Driver, window: window::Id) -> [DocId; 3] {
    let last = d.tabs(window)[2];
    d.send(Message::Strip(window, tabs::StripMessage::Select(last)));
    d.send(Message::Perform(window, Action::CompareTabs));
    let w = &d.prev.windows[&window];
    assert!(w.pair().is_some());
    let row = w.row_order().into_iter().map(|at| w.tabs[at].id);
    row.collect::<Vec<_>>().try_into().unwrap()
}

#[test]
fn a_tab_closed_between_two_pages_side_by_side_reopens_in_its_place() {
    let (_dir, mut d, window, files) = three_tabs();
    let waiting = compare(&mut d, window)[1];
    assert_ne!(
        d.tabs(window)[2],
        waiting,
        "it must have a place to return to"
    );
    d.send(Message::Strip(window, tabs::StripMessage::Close(waiting)));
    assert!(d.run_until(LIMIT, |d| d.prev.tab(waiting).is_none()));
    assert!(d.prev.windows[&window].pair().is_some());
    d.send(reopen(window));
    assert!(d.run_until(LIMIT, |d| paths(d, window).len() == 3));
    assert_eq!(paths(&d, window), files);
}
