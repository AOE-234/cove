use super::*;

const NOTE: &str = "---\ntitle: Beans\ntags:\n  - Rice\n---\n# Tea\n\n```mermaid\npie\n```\n";

pub(crate) fn open(source: &str) -> (tempfile::TempDir, MarkdownWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, source).unwrap();
    let (mut window, _) = MarkdownWindow::open(path.clone());
    *window.theme.borrow_mut() = Some(Theme::Light);
    let loaded = (source.to_owned(), file_signature(&path).unwrap());
    let _ = window.update(Message::Loaded(Ok(loaded)));
    (dir, window)
}

fn found(window: &mut MarkdownWindow, query: &str) -> usize {
    let _ = window.update(Message::SearchChanged(query.into()));
    let _ = window.document(&Theme::Light, 800.);
    window.found.get()
}

#[test]
fn hidden_information_is_part_of_the_page_once_it_is_opened() {
    let (_dir, mut window) = open(NOTE);
    let _ = window.update(Message::ToggleMermaidSource(0));
    let closed = window.draw_picture(1.).unwrap().pixels.to_vec();
    assert!(window.front.present && window.front.blocks() == 0);
    assert_eq!(
        (found(&mut window, "Beans"), found(&mut window, "Tea")),
        (0, 1)
    );

    let _ = window.update(Message::ToggleFront);
    assert_eq!(window.blocks.len(), 3);
    for query in ["title: Beans", "- Rice", "Tea"] {
        assert_eq!(found(&mut window, query), 1, "{query}");
    }
    assert!(window.rich_show_source.contains(&1) && window.rich_show_source.len() == 1);
    let opened = window.draw_picture(1.).unwrap().pixels.to_vec();
    assert!(opened.len() > closed.len());
    assert!(window.printout().is_ok());

    let _ = window.update(Message::ToggleFront);
    assert!(window.rich_show_source.contains(&0) && window.blocks.len() == 2);
    assert!(window.draw_picture(1.).unwrap().pixels.to_vec() == closed);
    assert_eq!(std::fs::read_to_string(&window.path).unwrap(), NOTE);

    let _ = window.update(Message::ToggleFront);
    let next = window.path.with_file_name("next.md");
    let _ = window.switch_file(next, ReadingPlace::Link(None));
    assert!(!window.front.open && !window.front.present);
}

#[test]
fn only_hidden_information_gets_the_line_above_the_page() {
    for (source, present) in [
        (NOTE, true),
        ("+++\na = 1\n+++\nb", true),
        ("---\n\n---\nb", false),
        ("---\nI was ill this week\n---\nb", false),
        ("# a\n\n---\nb: c\n---\n", false),
    ] {
        let (_dir, window) = open(source);
        assert_eq!(window.front.present, present, "{source:?}");
    }
}
