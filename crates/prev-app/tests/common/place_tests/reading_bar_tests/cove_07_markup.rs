use super::*;
use pdf_window::{Bar, Message as P};
use prev::pdf::markup::Tool;
use prev_store::settings::{MarkupBar, MarkupItem as Item};

fn click(app: &mut App, name: &str) {
    let messages = click_label(app, name);
    assert!(!messages.is_empty(), "no action for {name}");
    app.send_pdf_batch(messages);
}

fn app_with_settings(width: f32) -> App {
    let mut app = fixture(width);
    app.prev.settings_path = Some(app._dir.path().join("settings.toml"));
    app
}

#[test]
fn markup_active_click_opens_closes_and_remembers_setting() {
    let mut app = app_with_settings(950.0);
    app.send_pdf(P::ToggleMarkupBar);
    let (pen, eraser, thick) = (
        prev::fl!("reading-pen"),
        prev::fl!("markup-tool-eraser"),
        prev::fl!("markup-section-thickness"),
    );
    let first_frame = label_bounds(&mut app, &eraser).unwrap();
    click(&mut app, &pen);
    assert_eq!(app.viewer().edit.tool, Tool::Draw);
    assert!(label_bounds(&mut app, &thick).is_none());
    click(&mut app, &pen);
    assert!(label_bounds(&mut app, &thick).is_some());
    click(&mut app, &prev::fl!("markup-pen-bold"));
    finish(&mut app);
    assert_eq!(app.viewer().edit.tools.pen_width, 4.0);
    assert_eq!(app.viewer().edit.style.line_width, 2.0);
    assert!(label_bounds(&mut app, &thick).is_some());
    click(&mut app, &pen);
    assert!(label_bounds(&mut app, &thick).is_none());
    click(&mut app, &eraser);
    assert_eq!(first_frame, label_bounds(&mut app, &eraser).unwrap());
    let saved = std::fs::read_to_string(app.prev.settings_path.as_ref().unwrap()).unwrap();
    assert!(saved.contains("pen-width = 4.0"));
}

#[test]
fn markup_tray_click_pins_and_hidden_tools_keep_their_names() {
    let mut app = app_with_settings(950.0);
    app.send_pdf_batch(vec![P::ToggleMarkupBar, P::Overflow(Some(Bar::Markup))]);
    assert!(label_bounds(&mut app, "Customize Markup Toolbar…").is_none());
    assert!(label_bounds(&mut app, &prev::fl!("toolbar-customize")).is_none());
    app.send_pdf(P::Overflow(Some(Bar::Main)));
    click(&mut app, &prev::fl!("toolbar-customize"));
    click(&mut app, &prev::fl!("markup-pin-pen-color"));
    finish(&mut app);
    assert_eq!(
        app.prev.settings.markup_bar.as_ref().unwrap().items[1],
        Item::PenColor
    );
    click(&mut app, &prev::fl!("toolbar-done"));
    assert_eq!(
        app.prev.settings.markup_bar.as_ref().unwrap().items[0],
        Item::Pen
    );
    let id = app.doc();
    app.prev.pdf_mut(id).unwrap().set_markup_layout(MarkupBar {
        items: vec![Item::Pen],
    });
    app.send_pdf(P::Overflow(Some(Bar::Markup)));
    assert!(label_bounds(&mut app, &prev::fl!("markup-more-hidden")).is_some());
    assert!(label_bounds(&mut app, &prev::fl!("markup-tool-note")).is_some());
}

#[test]
fn favorite_keyboard_edits_type_highlight_font_color_and_confirms_removal() {
    use keyboard::key::Named::{Enter, Space, Tab};
    use pdf_window::{Customize, FavoriteEvent as F};
    use prev_store::settings::{FavoriteFont, FavoriteStyle, HighlightStyle};

    fn press(app: &mut App, key: keyboard::key::Named, mods: Modifiers, repeat: bool) {
        let mut event = named_key(key);
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            modifiers,
            repeat: held,
            ..
        }) = &mut event
        {
            *modifiers = mods;
            *held = repeat;
        }
        app.settle(vec![event]);
    }
    fn tab(app: &mut App, count: i32) {
        let mods = if count < 0 {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
        for _ in 0..count.abs() {
            press(app, Tab, mods, false);
        }
    }

    let mut app = app_with_settings(480.);
    app.send_pdf(P::Customize(Customize::Open));
    press(&mut app, Enter, Modifiers::ALT, false);
    type_text_in_app(&mut app, "Feedback");
    tab(&mut app, 2); // Pen, Highlight
    app.settle(vec![named_key(Space)]);
    assert!(label_bounds(&mut app, &prev::fl!("markup-style-underline")).is_some());
    tab(&mut app, 4); // Text, Note, Highlight, Underline
    app.settle(vec![named_key(Enter)]);
    tab(&mut app, 4); // Strike, Squiggle, Red, Blue
    app.settle(vec![named_key(Space)]);
    tab(&mut app, 5); // Green, Black, hex, Cancel, Save
    app.settle(vec![named_key(Enter)]);
    finish(&mut app);
    let saved = &app.prev.settings.toolbar_favorites[0];
    assert_eq!(saved.name, "Feedback");
    assert_eq!(
        saved.style,
        FavoriteStyle::Highlight {
            style: HighlightStyle::Underline
        }
    );
    assert_eq!(saved.color, [0, 122, 255]);
    let id = saved.id;

    app.frame(TITLE_BAR, Size::new(480., 414.), false);
    app.send_pdf(P::Favorite(F::Edit(id)));
    tab(&mut app, 3); // Text
    app.settle(vec![named_key(Enter)]);
    tab(&mut app, 3); // Note, Helvetica, Times
    app.settle(vec![named_key(Space)]);
    tab(&mut app, 8); // Courier, four colors, hex, size, comment
    type_text_in_app(&mut app, "Explain why");
    assert!(
        app.scrollers().last().unwrap().2.y > 0.,
        "reveal the comment field"
    );
    app.settle(vec![named_key(Enter)]);
    finish(&mut app);
    assert!(matches!(&app.prev.settings.toolbar_favorites[0].style,
        FavoriteStyle::Text { font: FavoriteFont::Times, text, .. } if text == "Explain why"));

    app.send_pdf(P::Favorite(F::Edit(id)));
    tab(&mut app, -3); // wrap to Update, Cancel, Remove
    app.settle(vec![named_key(Enter)]);
    assert!(label_bounds(&mut app, &prev::fl!("toolbar-confirm-remove")).is_some());
    press(&mut app, Enter, Modifiers::empty(), true);
    assert!(
        app.pdf().is_typing(),
        "holding Return must not confirm removal"
    );
    app.settle(vec![named_key(Enter)]);
    finish(&mut app);
    assert!(app.prev.settings.toolbar_favorites.is_empty());
    assert!(!app.pdf().is_typing() && app.pdf().is_customizing());
    press(&mut app, Enter, Modifiers::ALT, false);
    tab(&mut app, -1); // empty name disables Save, so go straight to Cancel
    app.settle(vec![named_key(Space)]);
    assert!(!app.pdf().is_typing() && app.pdf().is_customizing());
}
