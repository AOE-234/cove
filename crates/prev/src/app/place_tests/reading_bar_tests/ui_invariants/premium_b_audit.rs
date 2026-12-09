//! Views for Premium pass B's before-and-after pictures: each item shown in
//! Cove light and dark. Part of the canonical contact sheet, driven by
//! `tools/ui-visual-audit.zsh`; written against interfaces that existed
//! before the pass, so the same views render the old build too.

use super::*;
use prev::pdf::viewer::PdfMessage;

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

pub(super) fn views(out: &Path) {
    ui::motion::set_reduced(true);
    load_ui_fonts();
    let themes = cove_themes();

    // 1. Find: a search with no matches, and one with matches.
    for (mode, theme) in &themes {
        for (query, name) in [("zzzzzzz", "none"), ("1", "found")] {
            let mut pdf = fixture(1000.);
            pdf.deliver(vec![Message::Pdf(
                pdf.doc(),
                P::Viewer(PdfMessage::SearchChanged(query.into())),
            )]);
            finish(&mut pdf);
            pdf.pointer = mouse::Cursor::Unavailable;
            render_with_theme(&mut pdf, theme.clone(), out, &format!("61-pb1-find-{name}-{mode}.png"));
        }
    }

    // 2. Rename in PDF, Photo and Markdown, as it opens (name unchanged).
    for (mode, theme) in &themes {
        let mut pdf = fixture(1040.);
        pdf.deliver(vec![Message::Pdf(pdf.doc(), P::ToggleNamePopover)]);
        finish(&mut pdf);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("62-pb2-rename-pdf-{mode}.png"));
        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::Named(true))]);
        finish(&mut photo);
        render_with_theme(&mut photo, theme.clone(), out, &format!("62-pb2-rename-photo-{mode}.png"));
        let mut md = markdown_app(1040.);
        md.deliver(vec![Message::Markdown(md.doc(), M::Name(true))]);
        finish(&mut md);
        render_with_theme(&mut md, theme.clone(), out, &format!("62-pb2-rename-markdown-{mode}.png"));
    }

    // 3. Eraser Options: the Circle Eraser chosen (with sizes), then the
    //    Stroke Eraser chosen.
    for (mode, theme) in &themes {
        for (eraser, name) in [
            (prev_store::settings::EraserMode::Circle, "circle"),
            (prev_store::settings::EraserMode::Object, "stroke"),
        ] {
            let mut pdf = fixture(1040.);
            let doc = pdf.doc();
            pdf.deliver(vec![
                Message::Pdf(doc, P::ToggleMarkupBar),
                Message::Pdf(
                    doc,
                    P::MarkupOption(
                        prev_store::settings::MarkupItem::Eraser,
                        pdf_window::Menu::EraserOptions,
                        false,
                    ),
                ),
            ]);
            pdf.settle(vec![]);
            let label = match eraser {
                prev_store::settings::EraserMode::Circle => prev::fl!("markup-eraser-circle"),
                prev_store::settings::EraserMode::Object => prev::fl!("markup-eraser-object"),
            };
            let at = label_bounds(&mut pdf, &label).expect("eraser choice").center();
            toolbar_click(&mut pdf, at);
            pdf.settle(vec![]);
            pdf.pointer = mouse::Cursor::Unavailable;
            render_with_theme(&mut pdf, theme.clone(), out, &format!("63-pb3-eraser-{name}-{mode}.png"));
        }
    }

    // 4. The Notes sidebar with two notes, then its "…" menu where the
    //    build has one (older builds show their header row twice instead).
    for (mode, theme) in &themes {
        let mut notes = super::super::cove_05_pkg_a::notes();
        notes.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut notes, theme.clone(), out, &format!("64-pb4-notes-sidebar-{mode}.png"));
        // Open the "…" menu where there is one, by clicking along the
        // filter's row (matched by name so older builds compile).
        let row = laid_out_labels(&mut notes)
            .into_iter()
            .find(|(t, _)| t.starts_with("All"))
            .map(|(_, r)| r.center_y());
        let opened = row.and_then(|y| {
            (0..400).rev().step_by(2).find_map(|x| {
                let sent = click_at(&mut notes, x as f32, y);
                sent.iter()
                    .any(|m| format!("{m:?}") == "NoteActions(true)")
                    .then_some(sent)
            })
        });
        if let Some(sent) = opened {
            let doc = notes.doc();
            notes.deliver(sent.into_iter().map(|m| Message::Pdf(doc, m)).collect());
            notes.settle(vec![]);
            notes.pointer = mouse::Cursor::Unavailable;
            render_with_theme(&mut notes, theme.clone(), out, &format!("64-pb4-notes-actions-{mode}.png"));
        }
    }

    // 5. Picture backgrounds: Photo's More menu, and SVG's bar with the
    //    pixel-grid button's hover help open.
    for (mode, theme) in &themes {
        let mut photo = photo_app(1040.);
        photo.deliver(vec![Message::Image(photo.doc(), I::ToggleOverflow)]);
        photo.settle(vec![]);
        photo.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut photo, theme.clone(), out, &format!("65-pb5-photo-background-{mode}.png"));
        let mut svg = svg_app(1040.);
        let grid = (500..1040).step_by(3).find(|&x| {
            let at = iced::Point::new(x as f32, 27.);
            svg.pointer = mouse::Cursor::Available(at);
            svg.pass(&[
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ])
            .iter()
            .any(|m| format!("{m:?}").contains("TogglePixelGrid"))
        });
        if let Some(x) = grid {
            // Leave the button after the probing clicks, then rest on it.
            let away = iced::Point::new(20., 400.);
            svg.pointer = mouse::Cursor::Available(away);
            let left = svg.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: away })]);
            svg.deliver(left);
            super::premium_audit::hover_until_tip(&mut svg, iced::Point::new(x as f32 + 4., 27.));
        }
        render_with_theme(&mut svg, theme.clone(), out, &format!("65-pb5-svg-background-{mode}.png"));
    }

    // 6. The active Pen's hover help.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1040.);
        let doc = pdf.doc();
        pdf.deliver(vec![Message::Pdf(doc, P::ToggleMarkupBar)]);
        pdf.settle(vec![]);
        let pen = label_bounds(&mut pdf, &prev::fl!("reading-pen")).expect("Pen");
        toolbar_click(&mut pdf, pen.center());
        let away = iced::Point::new(500., 400.);
        pdf.pointer = mouse::Cursor::Available(away);
        let left = pdf.pass(&[Event::Mouse(mouse::Event::CursorMoved { position: away })]);
        pdf.deliver(left);
        super::premium_audit::hover_until_tip(&mut pdf, pen.center());
        render_with_theme(&mut pdf, theme.clone(), out, &format!("66-pb6-pen-help-{mode}.png"));
    }

    // 7a. Start at rest, its filter focused by the window coming forward.
    for (mode, theme) in &themes {
        let mut start = start_app(960., true);
        let id = start.id;
        let auto = start.prev.focus_start(id, false);
        start.absorb(auto);
        start.settle(vec![]);
        start.pointer = mouse::Cursor::Unavailable;
        render_with_theme(&mut start, theme.clone(), out, &format!("67-pb7-start-at-rest-{mode}.png"));
    }

    // 7b. Share settings with a web app (and a missing app) added.
    for (mode, theme) in &themes {
        let mut pdf = fixture(1000.);
        pdf.prev.focused = Some(pdf.id);
        pdf.deliver(vec![Message::External(crate::External::Share(
            prev::share_macos::Event::Customize,
        ))]);
        pdf.settle(vec![]);
        for (label, kind, present) in [
            ("Gradebook", prev::share_macos::AppKind::Web, true),
            ("Old Scanner", prev::share_macos::AppKind::Missing, false),
        ] {
            pdf.prev.share_customizer_entries.push(prev::share_macos::ShareEntry {
                id: label.into(),
                label: label.into(),
                sf_symbol: None,
                app_path: None,
                kind: Some(kind),
                present,
            });
        }
        pdf.settle(vec![]);
        render_with_theme(&mut pdf, theme.clone(), out, &format!("68-pb7-share-rows-{mode}.png"));
    }
}

