use super::*;
use crate::output::picture_renderer;
use iced::Size;
use iced::advanced::renderer::{Headless as _, Style};
use iced_runtime::user_interface::{Cache, UserInterface};

const WINDOW: Size = Size::new(1200., 700.);

/// `text` in Split, the editor beside its page.
fn split(text: &str) -> (tempfile::TempDir, MarkdownWindow) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("long.md");
    std::fs::write(&path, text).unwrap();
    let (mut window, _) = MarkdownWindow::open(path.clone());
    let _ = window.update(Message::Loaded(Ok(crate::read_revision(&path).unwrap())));
    window.split_orientation = prev_store::settings::SplitOrientation::Vertical;
    let _ = window.update(Message::ToggleEdit);
    let _ = window.update(Message::SetEditPane(edit::EditPane::Split));
    drop(window.edit_body(&Theme::Light, WINDOW.width));
    (dir, window)
}

/// Lays the window out, runs `task` and hands the window what it answers.
fn run(window: &mut MarkdownWindow, renderer: &mut iced::Renderer, task: Task<Message>) {
    use iced::futures::{StreamExt, executor::block_on};
    let mut answers = Vec::new();
    {
        let body = window.edit_body(&Theme::Light, WINDOW.width);
        let mut ui = UserInterface::build(body, WINDOW, Cache::default(), renderer);
        let mut stream = iced_runtime::task::into_stream(task).unwrap();
        while let Some(action) = block_on(stream.next()) {
            match action {
                iced_runtime::Action::Widget(mut op) => {
                    ui.operate(renderer, op.as_mut());
                    let _ = op.finish();
                }
                iced_runtime::Action::Output(answer) => answers.push(answer),
                _ => {}
            }
        }
    }
    for answer in answers {
        if let Message::RevealBeside(generation, Some(y)) = &answer {
            assert_eq!(*generation, window.results.generation);
            window.scrolled_to(*y);
        }
        let _ = window.update(answer);
    }
}

/// Only the page, as its rows of pixels.
fn page(window: &mut MarkdownWindow, renderer: &mut iced::Renderer) -> Vec<Vec<u8>> {
    window.focused_at = None;
    let body = window.edit_body(&Theme::Light, WINDOW.width);
    let mut ui = UserInterface::build(body, WINDOW, Cache::default(), renderer);
    let text_color = iced::Color::BLACK;
    let cursor = iced::mouse::Cursor::Unavailable;
    ui.draw(renderer, &Theme::Light, &Style { text_color }, cursor);
    let pixels = renderer.screenshot(Size::new(1200, 700), 1., iced::Color::WHITE);
    let rows = pixels.chunks(4 * 1200);
    rows.map(|row| row[4 * 610..].to_vec()).collect()
}

fn differing(one: &[Vec<u8>], other: &[Vec<u8>]) -> Vec<usize> {
    (0..one.len()).filter(|&y| one[y] != other[y]).collect()
}

#[test]
fn the_page_beside_the_editor_follows_find_and_colors_what_it_found() {
    let mut text = String::new();
    for n in 0..150 {
        text += match n {
            40 | 110 => "The **insulin** dose is on this line.\n\n",
            _ => "Some words about something else, long enough to stand on a line.\n\n",
        };
    }
    let (_dir, mut window) = split(&text);
    let mut renderer = picture_renderer().unwrap();
    let mut places = Vec::new();
    for step in [
        Message::SearchChanged("insulin dose".into()),
        Message::SearchChanged("insulin".into()),
        Message::NextMatch,
        Message::PreviousMatch,
    ] {
        let task = window.update(step);
        run(&mut window, &mut renderer, task);
        places.push(window.geometry.y);
        if window.current.is_none() {
            // The marks around the word are in the way in the source.
            continue;
        }
        let shown = page(&mut window, &mut renderer);
        let beside = window.results.beside.take();
        let plain = page(&mut window, &mut renderer);
        let query = std::mem::take(&mut window.query);
        let bare = page(&mut window, &mut renderer);
        window.query = query;
        window.results.beside = beside;
        let marked = differing(&plain, &bare);
        assert!(!marked.is_empty(), "the found word has its color");
        let current = differing(&shown, &plain);
        assert!(!current.is_empty(), "and the current one its own");
        assert!(
            current.iter().all(|y| (150..400).contains(y)),
            "{current:?}"
        );
        // In view now, so the page stays where it is.
        let again = window.step_match(0);
        let before = window.geometry.y;
        run(&mut window, &mut renderer, again);
        assert_eq!(window.geometry.y, before);
    }
    assert_eq!(places[0], 0.);
    assert!(
        places[1] > 500. && places[2] > places[1] + 1000.,
        "{places:?}"
    );
    assert_eq!(places[3], places[1]);

    // Typed just now, before the page was drawn anew.
    use iced::widget::text_editor::{Action, Edit};
    window.edit.refreshed = Some((Instant::now(), Duration::from_secs(60)));
    window
        .edit
        .point(iced::widget::text_editor::Position { line: 0, column: 0 });
    let new = Arc::new("New insulin.\n\n".to_owned());
    let _ = window.update(Message::EditAction(Action::Edit(Edit::Paste(new))));
    assert_eq!(window.results.beside, None);
    assert_ne!(window.source, *window.edit.text());
    let _ = window.choose_result(2);
    assert_eq!(window.source, *window.edit.text());
    let at = window.results.beside.clone().unwrap();
    assert_eq!((at.blocks, at.nth), (111..112, Some(0)));
}

/// Each "tea" has a number of its own, in the source and on the page.
#[test]
fn the_match_on_the_page_is_the_one_chosen_in_the_source() {
    let text = "---\ntitle: tea0\n---\n# tea1\n\nA [link tea2](tea3.md) and *te*a4, `tea5`.\n\n\
        Line tea6\nbreaks tea7 &amp; ![tea8](tea9.png) then **tea10** \\* tea11\n\n\
        - one tea12\n- two\n\n  tea13\n\n[ref]: tea14.md\n\n| tea15 | b |\n|---|---|\n| c | tea16 |\n\n\
        ```text\ntea17 tea18\n\ntea19\n```\n\n> quoted tea20\n\nLast tea21\n";
    for open in [false, true] {
        let (_dir, mut window) = split(text);
        if window.front.open != open {
            let _ = window.update(Message::ToggleFront);
        }
        let _ = window.update(Message::SearchChanged("tea".into()));
        let number = |hit: &find::Match| {
            let after = hit.snippet().suffix;
            let digits = after.split(|c: char| !c.is_ascii_digit()).next();
            digits.unwrap().parse::<usize>().unwrap()
        };
        let source: Vec<_> = window.results.lines.borrow().iter().map(number).collect();
        assert_eq!(source.len(), 21);

        // What the page shows, in the order its matches are numbered in.
        let lines = RefCell::new(Vec::new());
        let mut on_page = Vec::new();
        let mut renderer = picture_renderer().unwrap();
        for (i, wanted) in source.iter().enumerate() {
            let _ = window.choose_result(i);
            let at = window.results.beside.clone().expect("a place on the page");
            let body = window.edit_body(&Theme::Light, WINDOW.width);
            let mut ui = UserInterface::build(body, WINDOW, Cache::default(), &mut renderer);
            let mut follow = Follow {
                pane: window.scroll_id.clone(),
                blocks: window.blocks[at.blocks.clone()].to_vec(),
                next: window.blocks.get(at.blocks.end).cloned(),
                nth: at.nth,
                scroll: None,
                inside: false,
                first: None,
                block: None,
                hit: None,
            };
            ui.operate(
                &renderer,
                &mut iced::advanced::widget::operation::black_box(&mut follow),
            );
            assert!(follow.block.is_some());
            assert_eq!(follow.hit.is_some(), at.nth.is_some(), "tea{wanted}");
            if let (Some(first), Some(nth)) = (follow.first, at.nth) {
                on_page.push((*wanted, first + nth));
            }
        }
        // Drawn as a page alone, which records the words around each match.
        let _ = window.update(Message::SetEditPane(edit::EditPane::Preview));
        window.results.open = true;
        drop(window.document(&Theme::Light, 600.));
        lines.swap(&window.results.lines);
        let shown: Vec<_> = lines.borrow().iter().map(number).collect();
        for (wanted, at) in &on_page {
            assert_eq!(shown[*at], *wanted);
        }
        let hidden = [3, 8, 9, 14];
        let mut expected: Vec<_> = source
            .iter()
            .copied()
            .filter(|n| !hidden.contains(n))
            .collect();
        expected.retain(|n| open || *n != 0);
        let found: Vec<_> = on_page.iter().map(|(wanted, _)| *wanted).collect();
        assert_eq!(found, expected);
    }
}
