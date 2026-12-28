use super::*;
use prev::markdown::Message as M;

fn two_notes() -> (App, DocId, DocId) {
    let mut app = markdown_app(1240.);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    let first = app.doc();
    let path = app._dir.path().join("Second.md");
    std::fs::write(&path, SAMPLE_MD).unwrap();
    let kind = Ok(Some(FileKind::Markdown));
    let (second, open) = app.prev.open_file_in(path, kind, Some(app.id));
    app.absorb(open);
    finish(&mut app);
    app.send(Message::Markdown(first, M::ContextTextSize(20)));
    app.send(Message::Markdown(second, M::ContextTextSize(16)));
    app.send(Message::Strip(app.id, tabs::StripMessage::Select(second)));
    finish(&mut app);
    app.shortcut(Action::ToggleSplitView);
    let ticket = app.window().choosing().unwrap().ticket;
    app.send(Message::Choose(ticket, paired::Choice::Tab(first)));
    finish(&mut app);
    assert!(app.window().pair().is_some());
    let owner = app.doc();
    let peer = if owner == first { second } else { first };
    for (doc, size) in [(owner, 16), (peer, 20)] {
        app.send(Message::Markdown(doc, M::ContextTextSize(size)));
    }
    finish(&mut app);
    (app, owner, peer)
}

fn sizes(app: &mut App, owner: DocId, peer: DocId) -> (u8, u8, u8) {
    let mut size = |doc| app.prev.markdown_mut(doc).unwrap().reading_preferences().0;
    let (owner, peer) = (size(owner), size(peer));
    (owner, peer, app.prev.settings.markdown_text_size)
}

#[test]
fn a_typed_size_goes_to_the_note_its_box_was_opened_for() {
    for typed in [None, Some("24")] {
        for clicks_away in [false, true] {
            let (mut app, owner, peer) = two_notes();
            let before = sizes(&mut app, owner, peer);
            let active = usize::from(app.prev.menu_state().reading.pane.other() as usize == 0);
            let pages = panes(&mut app);
            point(&mut app, pages[1 - active].0.center());
            finish(&mut app);
            app.send(Message::Markdown(owner, M::TextSizeBegin));
            finish(&mut app);
            if let Some(typed) = typed {
                app.send(Message::Markdown(owner, M::TextSizeInput(typed.into())));
            }
            if clicks_away {
                let at = pages[active].0.center();
                press_at(&mut app, at.x, at.y);
            } else {
                app.send(Message::Markdown(owner, M::TextSizeCommit));
            }
            finish(&mut app);
            let expected = match typed {
                None => before,
                Some(_) => (16, 24, 24),
            };
            let scene = format!("typed {typed:?}, clicked away {clicks_away}");
            assert_eq!(sizes(&mut app, owner, peer), expected, "{scene}");
        }
    }
}
