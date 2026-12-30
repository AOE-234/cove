use super::*;

#[test]
fn backspace_does_not_delete_selected_annotation_while_export_dialog_is_open() {
    let (_dir, mut pdf) = super::tests::open_test_pdf();
    let pasted = pdf.update(Message::Edit(EditMessage::PasteText(
        "Grade: A".into(),
        None,
    )));
    for msg in super::tests::all_outputs(pasted) {
        let _ = pdf.update(msg);
    }
    assert!(
        pdf.viewer().unwrap().edit.selected.is_some(),
        "pasted text box should be selected"
    );

    let _ = pdf.update(Message::PageAction(PageAction::Export));
    assert!(pdf.blocks_shortcut_input());
    assert!(
        pdf.key(&Key::Named(Named::Backspace), Modifiers::empty())
            .is_none(),
        "Backspace behind Export dialog must not delete the selected annotation"
    );
    assert!(
        pdf.key(&Key::Named(Named::ArrowDown), Modifiers::empty())
            .is_none(),
        "Arrow keys behind Export dialog must not scroll the document"
    );

    let _ = pdf.update(Message::Export(ExportMessage::Cancel));
    assert!(!pdf.blocks_shortcut_input());
    assert!(
        pdf.key(&Key::Named(Named::Backspace), Modifiers::empty())
            .is_some(),
        "Backspace deletes the selected annotation once the dialog closes"
    );
}

#[test]
fn tool_keys_work_again_however_the_color_picker_was_left() {
    use crate::pdf::markup::Tool;
    use crate::shortcuts::ToolKey;
    use crate::ui::color_picker::State as Picker;
    type Way = fn(&mut PdfWindow);
    let ways: [(&str, Way); 8] = [
        ("Markup by key", |w| {
            let _ = w.shortcut(Action::ShowMarkup);
        }),
        ("Tips", |w| {
            let _ = w.update(Message::Tips(true));
            let _ = w.update(Message::Tips(false));
        }),
        ("Search", |w| {
            let _ = w.update(Message::SearchDropdown(true));
            let _ = w.update(Message::SearchDropdown(false));
        }),
        ("Rename", |w| {
            let _ = w.open_name_popover_with_text("Essay");
            let _ = w.shortcut(Action::Escape);
        }),
        ("Split View", |w| {
            let _ = w.update(Message::ToggleSplitView);
        }),
        ("a new signature", |w| {
            let _ = w.update(Message::NewSignature);
            let _ = w.shortcut(Action::Escape);
        }),
        ("another tool", |w| {
            let _ = w.update(Message::Edit(EditMessage::SetTool(Tool::Eraser)));
        }),
        ("a turned page", |w| {
            let turn = w.update(Message::PageAction(PageAction::RotateRight));
            for message in super::tests::all_outputs(turn) {
                let _ = w.update(message);
            }
        }),
    ];
    for (way, leave) in ways {
        let (_dir, mut pdf) = super::tests::open_test_pdf();
        let _ = pdf.update(Message::ToggleMarkupBar);
        let _ = pdf.update(Message::Menu(Some(Menu::PenOptions)));
        pdf.color_picker = Some((ColorPalette::Pen, Picker::from_rgb([20, 90, 200])));
        assert!(pdf.blocks_shortcut_input());
        leave(&mut pdf);
        assert!(pdf.menu.is_none() && pdf.color_picker.is_none(), "{way}");
        assert!(!pdf.blocks_shortcut_input(), "{way}");
        let _ = pdf.shortcut(Action::Tool(ToolKey::Pen));
        assert_eq!(pdf.viewer().unwrap().edit.tool, Tool::Draw, "{way}");
    }
}

fn with_a_selected_word() -> (tempfile::TempDir, PdfWindow) {
    use crate::pdf::viewer::{Granularity, TextSelection};
    use prev_pdf::geometry::{Point, Rect};
    use prev_pdf::text::{TextChar, TextLayout, TextLine};
    let (dir, mut pdf) = super::tests::open_test_pdf();
    let viewer = pdf.viewer_mut().unwrap();
    let _ = viewer.update(PdfMessage::ViewChanged(Area {
        x: 0.,
        y: 0.,
        width: 800.,
        height: 600.,
    }));
    let chars = "word".chars().enumerate().map(|(i, character)| {
        let x = 10. + 10. * i as f32;
        TextChar {
            character,
            quad: Rect::new(x, 100., x + 10., 110.).into(),
        }
    });
    let line = TextLine {
        bounds: Rect::new(10., 100., 50., 110.),
        chars: chars.collect(),
    };
    viewer
        .texts
        .insert(0, Arc::new(TextLayout { lines: vec![line] }));
    viewer.replace_selection(Some(TextSelection {
        anchor: (0, Point::new(10., 105.)),
        focus: (0, Point::new(50., 105.)),
        granularity: Granularity::Character,
    }));
    viewer.selection_by_mouse = true;
    (dir, pdf)
}

#[test]
fn one_escape_closes_what_stands_before_the_selected_word() {
    type Step = fn(&mut PdfWindow);
    type Open = fn(&PdfWindow) -> bool;
    let fronts: [(&str, Step, Open); 6] = [
        (
            "Export",
            |w| drop(w.shortcut(Action::Export)),
            |w| w.export_dialog.is_some(),
        ),
        ("Tips", |w| drop(w.shortcut(Action::Tips)), |w| w.tips),
        (
            "Slideshow",
            |w| drop(w.shortcut(Action::Slideshow)),
            |w| w.slideshow.is_some(),
        ),
        (
            "Rename",
            |w| drop(w.open_name_popover_with_text("Essay")),
            |w| w.name_popover.is_some(),
        ),
        (
            "a new signature",
            |w| drop(w.update(Message::NewSignature)),
            |w| w.signature_dialog.is_some(),
        ),
        (
            "the question about unsaved changes",
            |w| w.unsaved_prompt = true,
            |w| w.unsaved_prompt,
        ),
    ];
    for (front, show, shown) in fronts {
        let (_dir, mut pdf) = with_a_selected_word();
        assert!(pdf.selection_pill_geometry().is_some(), "{front}");
        show(&mut pdf);
        assert!(shown(&pdf), "{front} opens");
        assert!(pdf.selection_pill_geometry().is_none(), "{front}");
        let _ = pdf.shortcut(Action::Escape);
        assert!(!shown(&pdf), "{front} closes with the first Escape");
        assert!(!pdf.pill_dismissed, "{front}");
    }
    let (_dir, mut pdf) = with_a_selected_word();
    let _ = pdf.shortcut(Action::Escape);
    assert!(pdf.pill_dismissed);
    assert!(pdf.viewer().unwrap().selection().is_some());
}

#[test]
fn delete_leaves_the_selected_mark_alone_while_a_sidebar_menu_is_open() {
    let (_dir, mut pdf) = super::tests::open_test_pdf();
    let pasted = pdf.update(Message::Edit(EditMessage::PasteText(
        "Grade: A".into(),
        None,
    )));
    for message in super::tests::all_outputs(pasted) {
        let _ = pdf.update(message);
    }
    let (page, id) = pdf.viewer().unwrap().edit.selected.clone().unwrap();
    let press = |pdf: &mut PdfWindow, named| pdf.key(&Key::Named(named), Modifiers::empty());
    let strip = |page, id: &str| Message::ToggleNoteColorStrip(page, id.to_owned());
    for (tab, open, close) in [
        (
            Sidebar::Notes,
            Message::ToggleNoteFilter,
            Message::ToggleNoteFilter,
        ),
        (
            Sidebar::Notes,
            Message::NoteActions(true),
            Message::NoteActions(false),
        ),
        (Sidebar::Notes, strip(page, &id), strip(page, &id)),
        (
            Sidebar::Bookmarks,
            Message::BookmarkActions(true),
            Message::BookmarkActions(false),
        ),
    ] {
        pdf.sidebar = Some(tab);
        let way = format!("{open:?}");
        let _ = pdf.update(open);
        assert!(pdf.blocks_shortcut_input(), "{way}");
        assert!(press(&mut pdf, Named::Delete).is_none(), "{way}");
        assert_eq!(
            pdf.viewer().unwrap().edit.selected,
            Some((page, id.clone())),
            "{way}"
        );
        pdf.sidebar = None;
        assert!(press(&mut pdf, Named::Space).is_some(), "{way}");
        pdf.sidebar = Some(tab);
        let _ = pdf.update(close);
        assert!(!pdf.blocks_shortcut_input(), "{way}");
    }
    assert!(press(&mut pdf, Named::Delete).is_some());
}

#[test]
fn keys_that_change_the_page_wait_while_the_rename_box_is_open() {
    let (_dir, mut pdf) = super::tests::open_test_pdf();
    let _ = pdf.open_name_popover_with_text("Essay");
    let _ = pdf.shortcut(Action::ToggleBookmark);
    assert!(pdf.bookmarks().is_empty());
    let _ = pdf.shortcut(Action::Sharpen);
    assert!(pdf.notice().is_none());
    assert!(pdf.name_popover.is_some());
    let _ = pdf.shortcut(Action::Escape);
    let _ = pdf.shortcut(Action::ToggleBookmark);
    assert_eq!(pdf.bookmarks().len(), 1);
}
