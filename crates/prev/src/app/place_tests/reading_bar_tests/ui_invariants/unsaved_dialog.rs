//! Wish #207: when a save failed and the window is closed, the dialog's
//! three buttons (Export a Copy…, Close Without Saving, Cancel) each sit
//! on one line, evenly sized, wholly inside the window, at every window
//! size, light and dark, in PDF and Photo windows. Side by side in the
//! dialog's width, Export a Copy… broke onto a second line. With room they
//! stack, all three one size; in a window too short for that, Export a
//! Copy… spans the dialog over the other two, which share a row equally.

use super::*;

const LABELS: [&str; 3] = ["Export a Copy…", "Close Without Saving", "Cancel"];

/// Each button's label and the button around it, as laid out.
fn buttons(app: &mut App) -> Vec<(&'static str, Rectangle, Rectangle)> {
    let geo = inspect_geometry(app);
    LABELS
        .iter()
        .map(|label| {
            let (_, text, ancestors) = geo
                .text_ancestors
                .iter()
                .find(|(content, _, _)| content == label)
                .unwrap_or_else(|| panic!("no {label:?} in the dialog"));
            (*label, *text, *ancestors.last().unwrap())
        })
        .collect()
}

fn check(app: &mut App, scene: &str, out: Option<&Path>) {
    let found = buttons(app);
    let line = found
        .iter()
        .map(|(_, text, _)| text.height)
        .fold(f32::INFINITY, f32::min);
    let (_, _, first) = found[0];
    let (_, _, discard) = found[1];
    let (_, _, cancel) = found[2];
    let stacked = discard.y > first.y && cancel.y > discard.y;
    if !stacked {
        assert!(
            (cancel.y - discard.y).abs() <= 0.5
                && cancel.x + cancel.width <= discard.x
                && (cancel.width - discard.width).abs() <= 0.5
                && cancel.y > first.y,
            "{scene}: neither stacked nor Export a Copy… over two equal buttons: {found:?}"
        );
    }
    for (label, text, button) in &found {
        assert!(
            text.height <= line + 0.5,
            "{scene}: {label:?} takes {} pt, more than one line ({line} pt); all: {found:?}",
            text.height
        );
        assert!(
            (button.height - first.height).abs() <= 0.5
                && (!stacked || (button.width - first.width).abs() <= 0.5),
            "{scene}: {label:?} is {button:?}, not the size of Export a Copy… {first:?}"
        );
        assert!(
            text.x >= button.x - 0.5
                && text.x + text.width <= button.x + button.width + 0.5
                && text.y >= button.y - 0.5
                && text.y + text.height <= button.y + button.height + 0.5,
            "{scene}: {label:?} at {text:?} spills out of its button {button:?}"
        );
        assert!(
            button.x >= 12.0
                && button.y >= 0.0
                && button.x + button.width <= app.size.width - 12.0
                && button.y + button.height <= app.size.height - 8.0,
            "{scene}: {label:?} at {button:?} has no clean margin inside {}×{}",
            app.size.width,
            app.size.height
        );
    }
    let geo = inspect_geometry(app);
    let (_, title, _) = geo
        .text_ancestors
        .iter()
        .find(|(content, _, _)| content == "Close without saving your changes?")
        .expect("the dialog's title");
    let min_title_y = if cfg!(target_os = "macos") { 62.0 } else { 12.0 };
    assert!(
        title.y >= min_title_y && title.height > 0.0,
        "{scene}: the dialog's title at {title:?} overlaps or slices the 54 pt top bar (need y >= {min_title_y})"
    );
    // Drawn in light and dark; kept as pictures when asked for.
    for dark in [false, true] {
        let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
        let name = format!("{scene} {}.png", if dark { "dark" } else { "light" });
        match out {
            Some(out) => render_with_theme(app, theme, out, &name),
            None => drop(render_app_rgba(app, theme)),
        }
    }
}

#[test]
fn ui_invariant_unsaved_dialog_buttons_each_fit_one_line_evenly_at_every_size() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let out = std::env::var_os("COVE_DIALOG_EVIDENCE").map(PathBuf::from);
    for (width, height) in [
        (pdf_window::MIN_WINDOW.width, pdf_window::MIN_WINDOW.height),
        (600., 459.),
        (600., 460.),
        (600., 500.),
        (1000., 800.),
        (1512., 982.),
    ] {
        let mut pdf = fixture(width);
        let doc = pdf.doc();
        pdf.frame(TITLE_BAR, Size::new(width, height), false);
        pdf.prev.pdf_mut(doc).unwrap().ask_unsaved();
        pdf.settle(vec![]);
        check(&mut pdf, &format!("PDF {width}x{height}"), out.as_deref());

        let mut photo = photo_app(width);
        let doc = photo.doc();
        photo.frame(TITLE_BAR, Size::new(width, height), false);
        photo.prev.images_mut(doc).unwrap().ask_unsaved();
        photo.settle(vec![]);
        check(
            &mut photo,
            &format!("Photo {width}x{height}"),
            out.as_deref(),
        );
    }
}

/// Wish #210: choosing Export a Copy… from the save-failure dialog opens
/// Export options, which at Cove's minimum 420×320 window used to place its
/// "Export" title under the macOS traffic lights and squash the "Export…"
/// button to ~15 pt tall, clipping its label. At every window size, light
/// and dark, including with extra options expanded, the title clears the
/// traffic lights and Cancel / Export… stay full-height, single-line and
/// wholly enclosed inside the window.
#[test]
fn ui_invariant_wish_210_export_dialog_clears_traffic_lights_and_keeps_buttons_whole() {
    load_ui_fonts();
    ui::motion::set_reduced(true);
    let out = std::env::var_os("COVE_EXPORT_DIALOG_EVIDENCE").map(PathBuf::from);

    for (width, height, expanded) in [
        (pdf_window::MIN_WINDOW.width, pdf_window::MIN_WINDOW.height, false),
        (pdf_window::MIN_WINDOW.width, pdf_window::MIN_WINDOW.height, true),
        (600., 440., false),
        (1000., 800., false),
    ] {
        let mut pdf = fixture(width);
        let doc = pdf.doc();
        pdf.frame(TITLE_BAR, Size::new(width, height), false);
        pdf.prev.pdf_mut(doc).unwrap().ask_unsaved();
        pdf.deliver(vec![Message::Pdf(
            doc,
            pdf_window::Message::Unsaved(pdf_window::UnsavedChoice::Export),
        )]);
        if expanded {
            pdf.deliver(vec![
                Message::Pdf(
                    doc,
                    pdf_window::Message::Export(pdf_window::ExportMessage::Flatten(true)),
                ),
                Message::Pdf(
                    doc,
                    pdf_window::Message::Export(pdf_window::ExportMessage::Encrypt(true)),
                ),
            ]);
        }
        pdf.settle(vec![]);

        let scene = format!(
            "Export {width}x{height}{}",
            if expanded { " expanded" } else { "" }
        );
        // Save pictures before asserting so before/after runs always capture visuals.
        for dark in [false, true] {
            let theme = ui::scheme::theme("Cove".into(), ui::scheme::COVE_SEED, dark, true);
            let name = format!("{scene} {}.png", if dark { "dark" } else { "light" });
            match out.as_deref() {
                Some(dir) => render_with_theme(&mut pdf, theme, dir, &name),
                None => drop(render_app_rgba(&mut pdf, theme)),
            }
        }

        let geo = inspect_geometry(&mut pdf);
        let (_, title, _) = geo
            .text_ancestors
            .iter()
            .find(|(content, _, _)| content == "Export")
            .unwrap_or_else(|| panic!("{scene}: missing Export title"));
        // On macOS, keep the card cleanly below the entire 54 pt top bar so
        // neither the bar nor the traffic lights are sliced.
        let min_title_y = if cfg!(target_os = "macos") { 62.0 } else { 12.0 };
        assert!(
            title.y >= min_title_y,
            "{scene}: Export title at y={:.1} overlaps or slices the 54 pt top bar (need >= {min_title_y})",
            title.y
        );

        let mut action_buttons = Vec::new();
        for label in ["Cancel", "Export…"] {
            let (_, text, ancestors) = geo
                .text_ancestors
                .iter()
                .find(|(content, _, _)| content == label)
                .unwrap_or_else(|| panic!("{scene}: missing {label:?} button"));
            let button = *ancestors.last().unwrap();
            assert!(
                button.height >= 32.0,
                "{scene}: {label:?} button is squeezed to {:.1} pt high ({button:?})",
                button.height
            );
            assert!(
                text.x >= button.x - 0.5
                    && text.x + text.width <= button.x + button.width + 0.5
                    && text.y >= button.y - 0.5
                    && text.y + text.height <= button.y + button.height + 0.5,
                "{scene}: {label:?} label at {text:?} spills out of its button {button:?}"
            );
            assert!(
                button.x >= 0.0
                    && button.y >= 0.0
                    && button.x + button.width <= pdf.size.width + 0.5
                    && button.y + button.height <= pdf.size.height + 0.5,
                "{scene}: {label:?} button {button:?} spills outside {}×{}",
                pdf.size.width,
                pdf.size.height
            );
            action_buttons.push((label, button));
        }
        let (_, cancel_btn) = action_buttons[0];
        let (_, export_btn) = action_buttons[1];
        assert!(
            (cancel_btn.height - export_btn.height).abs() <= 1.0,
            "{scene}: Cancel ({cancel_btn:?}) and Export… ({export_btn:?}) heights differ"
        );
    }
}
