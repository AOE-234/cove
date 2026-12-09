//! Views for Premium pass D's before-and-after pictures: each follow-up
//! shown in Cove light and dark. Part of the canonical contact sheet, driven
//! by `tools/ui-visual-audit.zsh`. Written against interfaces that existed
//! before the pass (messages are matched by name where they are new), so
//! the same views render the installed build too; the one exception, the
//! slow-preparing step of view 98, is marked where it is.

use super::*;
use prev::pdf::viewer::{PdfMessage, Zoom};

fn cove_themes() -> [(&'static str, Theme); 2] {
    [
        (
            "light",
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, false, true),
        ),
        (
            "dark",
            ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, true, true),
        ),
    ]
}

fn send(app: &mut App, message: P) {
    app.deliver(vec![Message::Pdf(app.doc(), message)]);
    app.settle(vec![]);
}

pub(super) fn views(out: &Path) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let themes = cove_themes();

    // D2. The Bookmarks sidebar with two bookmarks, then its "…" menu where
    //     the build has one (older builds show "Clear All…" in the row).
    for (mode, theme) in &themes {
        let mut app = super::super::bookmark_fixture();
        send(&mut app, P::ToggleBookmark(0));
        send(&mut app, P::ToggleBookmark(1));
        send(&mut app, P::ShowSidebar(Some(pdf_window::Sidebar::Bookmarks)));
        app.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut app, theme.clone(), out, &format!("91-pd2-bookmarks-sidebar-{mode}.png"));
        let row = label_bounds(&mut app, "2 bookmarks").map(|r| r.center_y());
        let opened = row.and_then(|y| {
            (0..400).rev().step_by(2).find_map(|x| {
                let sent = click_at(&mut app, x as f32, y);
                sent.iter()
                    .any(|m| format!("{m:?}") == "BookmarkActions(true)")
                    .then_some(sent)
            })
        });
        if let Some(sent) = opened {
            let doc = app.doc();
            app.deliver(sent.into_iter().map(|m| Message::Pdf(doc, m)).collect());
            app.settle(vec![]);
            app.pointer = mouse::Cursor::Unavailable;
            render_with_theme(&mut app, theme.clone(), out, &format!("91-pd2-bookmark-actions-{mode}.png"));
        }
    }

    // D3. A reading-bar tooltip (the Sidebar button's), light and dark.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1040.);
        let away = iced::Point::new(500., 400.);
        pdf.pointer = mouse::Cursor::Available(away);
        let left = pdf.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: away })]);
        pdf.deliver(left);
        let sidebar = (82..300).step_by(2).find(|&x| {
            click_at(&mut pdf, x as f32, 27.)
                .iter()
                .any(|m| format!("{m:?}").starts_with("ShowSidebar"))
        });
        let at = iced::Point::new(sidebar.unwrap_or(100) as f32 + 6., 27.);
        pdf.pointer = mouse::Cursor::Available(away);
        let left = pdf.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: away })]);
        pdf.deliver(left);
        super::premium_audit::hover_until_tip(&mut pdf, at);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("92-pd3-tooltip-{mode}.png"));
    }

    // D4. The Markdown contents list with its scroll bar widened beside the
    //     selected row.
    for (mode, theme) in &themes {
        let mut md = App::open_with(
            "Long contents.md",
            |path| {
                let text = (1..=80)
                    .map(|n| format!("## Heading {n}\n\nA short paragraph.\n\n"))
                    .collect::<String>();
                std::fs::write(path, text).unwrap()
            },
            held,
        );
        md.frame(TITLE_BAR, Size::new(1100., 700.), false);
        finish(&mut md);
        md.deliver(vec![Message::Markdown(md.doc(), M::Outline)]);
        md.settle(vec![]);
        finish(&mut md);
        md.pointer = mouse::Cursor::Available(iced::Point::new(202., 300.));
        let _ = render_app_rgba(&mut md, theme.clone());
        render_with_theme(&mut md, theme.clone(), out, &format!("93-pd4-contents-widened-{mode}.png"));
    }

    // D5. A white page zoomed under the widened page scroll bar.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1100.);
        pdf.tell_pdf(PdfMessage::Zoom(Zoom::To(2.5)));
        finish(&mut pdf);
        let y = pdf.scroller().0.y + 18.;
        pdf.pointer = mouse::Cursor::Available(iced::Point::new(1094., y));
        let _ = render_app_rgba(&mut pdf, theme.clone());
        render_with_theme(&mut pdf, theme.clone(), out, &format!("94-pd5-thumb-widened-{mode}.png"));
    }

    // D6. The PDF Inspector open.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1100.);
        send(&mut pdf, P::ToggleInspector);
        finish(&mut pdf);
        pdf.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut pdf, theme.clone(), out, &format!("95-pd6-inspector-{mode}.png"));
    }

    // D8. Photo's and SVG's More menus, with the Assistant row.
    for (mode, theme) in &themes {
        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
        photo.settle(vec![]);
        photo.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut photo, theme.clone(), out, &format!("96-pd8-photo-more-{mode}.png"));
        let mut svg = svg_app(1040.);
        svg.deliver(vec![Message::Image(svg.doc(), I::ToggleOverflow)]);
        svg.settle(vec![]);
        svg.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut svg, theme.clone(), out, &format!("96-pd8-svg-more-{mode}.png"));
    }

    // D9. Markup turned on for a photo that is still being prepared, after
    //     the 150 ms in which a quick photo would already be ready.
    for (mode, theme) in &themes {
        let mut photo = photo_app(1040.);
        let doc = photo.doc();
        photo.deliver(vec![Message::Image(doc, I::ToggleMarkup)]);
        photo.settle(vec![]);
        // After the pass only (the installed build has no such step):
        photo.deliver(vec![Message::Image(doc, I::MarkupSlow(0))]);
        photo.settle(vec![]);
        photo.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut photo, theme.clone(), out, &format!("98-pd9-photo-preparing-{mode}.png"));
    }

    // D10. Start in Grid with a one-line name, and in List with the row
    //      selected.
    for (mode, theme) in &themes {
        let mut start = start_app(960., false);
        let photo = start._dir.path().join("Bench.png");
        ::image::RgbaImage::from_pixel(8, 8, ::image::Rgba([200, 120, 90, 255]))
            .save(&photo)
            .unwrap();
        let notes = start._dir.path().join("Lab notes.md");
        std::fs::write(&notes, "# Lab notes\n").unwrap();
        start.recent(&[photo, notes]);
        start.deliver(vec![Message::StartView(start.id, prev_store::settings::StartView::Grid)]);
        start.settle(vec![]);
        start.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut start, theme.clone(), out, &format!("99-pd10-start-grid-{mode}.png"));
        start.deliver(vec![Message::StartView(start.id, prev_store::settings::StartView::List)]);
        start.settle(vec![]);
        start.deliver(vec![Message::StartMove(start.id, start::Move::Down)]);
        start.settle(vec![]);
        render_with_theme(&mut start, theme.clone(), out, &format!("99-pd10-start-list-{mode}.png"));
    }
}
