use super::*;

#[test]
fn wide_bar_commands_reach_the_same_document_as_the_menu() {
    let _file = bookmark_file_lock();
    use pdf_window::{Message as P, ModeChoice, PageAction};
    for full in [true, false] {
        let mut app = reading_pointer_app(five_pages);
        app.frame(
            if full { 0. } else { TITLE_BAR },
            Size::new(1512., 700.),
            full,
        );
        finish(&mut app);
        let runs = wide_toolbar_runs(&mut app);
        let mid = |i: usize| (runs[i].0 + runs[i].1) / 2.;
        macro_rules! check {
            ($x:expr, $pattern:pat) => {{
                let msgs = click_at(&mut app, $x, 27.);
                assert!(matches!(msgs.as_slice(), [$pattern]), "at {}: {msgs:?}", $x);
            }};
        }
        check!(mid(3), P::ModeSelected(ModeChoice(ViewMode::Continuous)));
        check!(mid(4), P::ModeSelected(ModeChoice(ViewMode::TwoPages)));
        check!(
            mid(5),
            P::Edit(prev::pdf::viewer::editing::EditMessage::SetTool(
                prev::pdf::markup::Tool::Select
            ))
        );
        check!(mid(6), P::ChooseReadingHand);
        check!(mid(9), P::ReadingShortcut(Action::ToggleBookmark));
        app.shortcut(Action::ToggleBookmark);
        check!(mid(9), P::ReadingShortcut(Action::ToggleBookmark));
        check!(mid(10), P::ReadingAddNoteButton);
        app.send_pdf(P::ReadingAddNoteButton);
        assert_eq!(app.viewer().edit.tool, prev::pdf::markup::Tool::Note);
        check!(mid(10), P::ReadingAddNoteButton);
        app.send_pdf(P::StopReadingNote);
        assert!(
            click_at(&mut app, mid(11), 27.).is_empty()
                && click_at(&mut app, mid(12), 27.).is_empty()
        );
        app.page_action(PageAction::RotateRight);
        check!(mid(11), P::ReadingShortcut(Action::Undo));
        let release =
            prev_test_kit::save::hold_worker(app.pdf(), std::time::Duration::from_secs(30));
        app.shortcut(Action::Undo);
        assert!(app.viewer().page_change_pending());
        assert!(!app.prev.menu_state().enabled_for("redo"));
        assert!(click_at(&mut app, mid(12), 27.).is_empty());
        release();
        finish(&mut app);
        check!(mid(12), P::ReadingShortcut(Action::Redo));
        check!(mid(runs.len() - 6), P::PageAction(PageAction::RotateLeft));
        check!(mid(runs.len() - 5), P::PageAction(PageAction::RotateRight));
        check!(
            mid(runs.len() - 1),
            P::Overflow(Some(pdf_window::Bar::Main))
        );
    }
}
