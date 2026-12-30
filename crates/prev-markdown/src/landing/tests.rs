use super::*;

#[test]
fn every_block_on_the_page_is_found_in_the_source() {
    let text = "---\ntitle: a\n---\n# One\n\nWords ![](a.png) after\n\n- a\n\n- b\n\n***\n\n$$x$$\n\n| a |\n|---|\n| b |\n\n<div>\nhtml\n</div>\n\n```rust\nfn a() {}\n```\n\n    indented\n\n[a]: b.md\n\nLast\n";
    let blocks = iced::widget::markdown::parse(text).count();
    let sources: Vec<_> = (0..blocks)
        .map(|index| &text[block_source(text, index).unwrap()])
        .collect();
    assert_eq!(sources[0].trim(), "# One");
    assert_eq!(sources[blocks - 1].trim(), "Last");
    assert!(sources.is_sorted_by_key(|source| source.as_ptr()));
    assert_eq!(block_source(text, blocks), None);
}

#[test]
fn a_block_between_dividers_is_found_in_the_source() {
    let text = "+++\ntitle = 1\n+++\n# One\n\n+++\nb\n+++\n\n---\nc\n\n---\nLast\n";
    let blocks = iced::widget::markdown::parse(text).count();
    let last = block_source(text, blocks - 1).unwrap();
    assert_eq!(text[last].trim(), "Last");
    assert_eq!(text[block_source(text, 1).unwrap()].trim(), "+++\nb\n+++");
    assert_eq!(block_source(text, blocks), None);
}

/// A window with `text`, whose page still reports of what it showed before.
fn window(text: &str) -> (tempfile::TempDir, MarkdownWindow) {
    let folder = tempfile::tempdir().unwrap();
    let (mut window, _) = MarkdownWindow::open(folder.path().join("a.md"));
    window.source = Arc::new(text.to_owned());
    window
        .edit
        .reset_from_disk(Arc::clone(&window.source), None);
    window.edit.active = true;
    (folder, window)
}

fn measured() -> Geometry {
    Geometry {
        viewport: 600.,
        extent: 900.,
        y: 40.,
        blocks: vec![Some((0., 30.)); 3],
        texts: vec![Text {
            block: 2,
            top: 700.,
            height: 30.,
            words: "Cam".into(),
        }],
    }
}

#[test]
fn a_place_in_a_text_that_became_shorter_since_is_no_place_beyond_it() {
    for text in ["", "Ada", "é", "Ada\n\né"] {
        for offset in [1, 6, 400] {
            let (_folder, mut window) = window(text);
            let mark = Mark {
                offset,
                middle: 20.,
            };
            window.edit.placing = Some(Placing::new(mark, true, false));
            drop(window.page_placed(measured(), mark));
            assert!((0. ..=900.).contains(&window.geometry.y));
            window.show_source(mark);
            window.edit.perform(iced::widget::text_editor::Action::Edit(
                iced::widget::text_editor::Edit::Insert('x'),
            ));
            assert_eq!(window.edit.text().replace('x', ""), text);
        }
    }
}

#[test]
fn a_page_measured_for_a_place_no_longer_wanted_stays_where_it_is() {
    let (_folder, mut window) = window("Ada\n\nBen\n\nCam");
    window.geometry.y = 7.;
    let mark = Mark {
        offset: 10,
        middle: 20.,
    };
    drop(window.page_placed(measured(), mark));
    assert_eq!(window.geometry.y, 7.);
}

#[test]
fn a_place_in_an_open_passage_is_in_what_that_now_holds() {
    let (_folder, mut window) = window("Ada\n\nBen Ben Ben Ben\n\nCam");
    window.edit.open_passage(5..20, 1..2, Some(5));
    window
        .edit
        .perform_in_passage(iced::widget::text_editor::Action::SelectAll);
    window
        .edit
        .perform_in_passage(iced::widget::text_editor::Action::Edit(
            iced::widget::text_editor::Edit::Insert('é'),
        ));
    let passage = window.edit.passage.as_ref().unwrap();
    assert_eq!(passage.range, 5..7);
    for (before, after) in [(0, 0), (5, 5), (6, 5), (12, 7), (20, 7), (22, 9)] {
        assert_eq!(passage.now(window.edit.text(), before), after, "{before}");
    }
}

#[test]
fn page_and_editor_each_get_their_place_whichever_is_ready_first() {
    let mark = Mark {
        offset: 10,
        middle: 20.,
    };
    for page_first in [true, false] {
        let (_folder, mut window) = window("Ada\n\nBen\n\nCam");
        window.edit.pane = edit::EditPane::Source;
        window.edit.placing = Some(Placing::new(mark, true, true));
        let owed = |window: &MarkdownWindow| window.edit.placing.map(|p| (p.page, p.editor));
        if page_first {
            window.page_stands(mark);
            assert_eq!(owed(&window), Some((false, true)));
            drop(window.editor_placed(mark));
        } else {
            drop(window.editor_placed(mark));
            assert_eq!(owed(&window), Some((true, false)));
            window.page_stands(mark);
        }
        assert_eq!(owed(&window), None);
    }
}

/// A passage opened without a sure place for its cursor keeps the buttons
/// off until there is one, and turning the wheel over it gives it none.
#[test]
fn scrolling_a_passage_does_not_place_its_cursor() {
    use iced::widget::text_editor::{Action, Motion};
    let (_folder, mut window) = window("Ada\n\nBen Ben\n\nCam");
    window.edit.open_passage(5..12, 1..2, None);
    window.edit.perform_in_passage(Action::Scroll { lines: 2 });
    assert!(!window.edit.places());
    window
        .edit
        .perform_in_passage(Action::Move(Motion::DocumentEnd));
    assert!(window.edit.places());
}
