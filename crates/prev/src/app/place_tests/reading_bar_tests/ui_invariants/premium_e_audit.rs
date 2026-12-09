//! Views for Premium pass E's before-and-after pictures, in Cove light and
//! dark. Part of the canonical contact sheet, driven by
//! `tools/ui-visual-audit.zsh`. Written against interfaces that existed
//! before the pass, so the same views render the installed build too.

use super::premium_audit::hover_until_tip;
use super::premium_e::{assistant_close, cove, sidebar_tab_centres, with_assistant};
use super::*;

fn send(app: &mut App, message: P) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

pub(super) fn views(out: &Path) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    for (mode, dark) in [("light", false), ("dark", true)] {
        let theme = cove(dark);

        // E1. A PDF sidebar tab's tooltip, and the Assistant's Close.
        let mut pdf = fixture(1100.);
        send(&mut pdf, P::ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)));
        finish(&mut pdf);
        let tabs = sidebar_tab_centres(&mut pdf);
        hover_until_tip(&mut pdf, tabs[1]);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("97-pe1-sidebar-tab-tip-{mode}.png"));

        let mut assistant = with_assistant(1100.);
        let close = assistant_close(&mut assistant);
        hover_until_tip(&mut assistant, close);
        render_with_theme(
            &mut assistant,
            theme.clone(),
            out,
            &format!("97-pe1-assistant-close-tip-{mode}.png"),
        );

        // E2. The Bookmark Actions menu with the page on screen bookmarked.
        let mut app = super::super::bookmark_fixture();
        send(&mut app, P::ToggleBookmark(0));
        send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
        send(&mut app, P::BookmarkActions(true));
        app.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut app, theme.clone(), out, &format!("97-pe2-bookmark-actions-{mode}.png"));

        // E3. The Assistant panel open beside the page.
        let mut assistant = with_assistant(1100.);
        render_with_theme(&mut assistant, theme, out, &format!("97-pe3-assistant-panel-{mode}.png"));
    }
}
