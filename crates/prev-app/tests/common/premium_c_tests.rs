//! Pass C (reading and Start fixes from the on-screen audit): checks at the
//! level of the app's windows. Picture checks live with the interface
//! invariants in `place_tests/reading_bar_tests/ui_invariants/premium_c.rs`.

use super::*;

fn start_window_at(prev: &mut Prev, size: Size, at: iced::Point) -> window::Id {
    let id = window::Id::unique();
    let tab = prev.new_tab(Content::Start(start::Start::default()));
    let mut window = Window::new(tab, size);
    window.position = Some(at);
    prev.windows.insert(id, window);
    id
}

/// C5: opening a file from a maximised or resized Start keeps the window's
/// frame instead of jumping to a centred 900 by 700 window, and the monitor
/// check that shrinks new windows leaves that frame alone.
#[test]
fn a_file_opened_from_start_keeps_the_start_windows_frame() {
    let dir = crate::app::test_folder();
    let path = dir.path().join("Lab notes.md");
    std::fs::write(&path, "# Lab notes\n\nTide pools.\n").unwrap();
    let mut prev = Prev::with_settings(Settings::default(), None, None);
    let maximised = Size::new(1920.0, 1050.0);
    let corner = iced::Point::new(0.0, 25.0);
    let start = start_window_at(&mut prev, maximised, corner);
    let probing = prev.update(Message::StartOpen(start, path.clone()));
    let _ = tab_open::finish_probes(&mut prev, probing);
    let (opened, window) = prev
        .windows
        .iter()
        .find(|(id, _)| **id != start)
        .expect("a document window");
    assert!(matches!(window.active_tab().content, Content::Document(_)));
    assert_eq!(window.size, maximised, "the document took Start's size");
    assert_eq!(window.position, Some(corner), "and its place");
    assert!(window.kept_frame);
    let opened = *opened;
    let _ = prev.update(Message::MonitorSize(
        opened,
        Some(Size::new(1920.0, 1080.0)),
    ));
    assert_eq!(prev.windows[&opened].size, maximised);
    // The frame is handed over once, to that window only.
    assert!(prev.next_frame.is_none());
}

/// C5: a new Start window opens at 1100 by 760 points (made smaller on a
/// screen where that is more than 80% of it), and a document window opened
/// any other way keeps its own default size.
#[test]
fn start_opens_at_1100_by_760_and_documents_keep_their_default() {
    let start = Content::Start(Default::default());
    assert_eq!(window_sizes(&start, 0).0, Size::new(1100.0, 760.0));
    assert_eq!(window_sizes(&start, 12).0, Size::new(1100.0, 760.0));
    let mut prev = Prev::with_settings(Settings::default(), None, None);
    let document = Content::Document(Document {
        path: PathBuf::from("paper.pdf"),
        kind: Ok(Some(FileKind::Pdf)),
        pdf: None,
        images: None,
        markdown: None,
    });
    let _ = prev.open_window(document);
    let window = prev.windows.values().next().unwrap();
    assert_eq!(window.size, Size::new(900.0, 700.0));
    assert!(!window.kept_frame);
}

fn document_window(prev: &mut Prev, size: Size, at: iced::Point) -> (window::Id, DocId) {
    let id = window::Id::unique();
    let tab = prev.new_tab(Content::Document(Document {
        path: PathBuf::from("/class/Lab notes.md"),
        kind: Ok(Some(FileKind::Markdown)),
        pdf: None,
        images: None,
        markdown: None,
    }));
    let doc = tab.id;
    let mut window = Window::new(tab, size);
    window.position = Some(at);
    prev.windows.insert(id, window);
    (id, doc)
}

/// C9: Start Screen, from a More menu or the menu bar, shows Start in the
/// document window's place and keeps the document's window and tab; from a
/// Start window it does nothing more.
#[test]
fn start_screen_shows_start_in_place_and_keeps_the_document() {
    for from_menu_bar in [false, true] {
        let mut prev = Prev::with_settings(Settings::default(), None, None);
        let frame = Size::new(1360.0, 900.0);
        let at = iced::Point::new(120.0, 60.0);
        let (doc_window, doc) = document_window(&mut prev, frame, at);
        let _ = if from_menu_bar {
            prev.focused = Some(doc_window);
            prev.update(Message::External(External::Menu(Action::StartScreen)))
        } else {
            prev.update(Message::Markdown(doc, markdown::Message::StartScreen))
        };
        assert_eq!(prev.windows.len(), 2, "menu bar: {from_menu_bar}");
        let kept = &prev.windows[&doc_window];
        assert_eq!(kept.tabs.len(), 1);
        assert_eq!(kept.active_tab().id, doc, "the document's tab is kept");
        let (start, window) = prev
            .windows
            .iter()
            .find(|(id, _)| **id != doc_window)
            .unwrap();
        assert!(matches!(window.active_tab().content, Content::Start(_)));
        assert_eq!(window.size, frame);
        assert_eq!(window.position, Some(at));
        assert!(prev.next_frame.is_none());
        // Start Screen from Start itself opens no other window.
        let start = *start;
        let start_doc = prev.windows[&start].active_tab().id;
        let _ = prev.perform(start_doc, Action::StartScreen);
        assert_eq!(prev.windows.len(), 2);
    }
}

/// C9: the menu bar's File menu has Start Screen, enabled with or without a
/// window, and it has no keyboard shortcut.
#[test]
fn file_menu_has_start_screen_without_a_shortcut() {
    assert_eq!(prev::fl!("menu-start-screen"), "Start Screen");
    assert_eq!(prev::shortcuts::label(Action::StartScreen), None);
    let state = prev::menu_macos::MenuState::default();
    assert!(state.enabled_for("start-screen"));
}
