//! A real press and release for the repeatable choices, with no reopen
//! between clicks. Run by check-ui.zsh with the rest of ui_invariants.
use super::*;
use prev::ui::reading::controls::{Pane, Rate};
use prev_store::settings::SplitOrientation::{Horizontal, Vertical};

fn readers() -> [App; 4] {
    [
        fixture(1120.),
        markdown_app(1120.),
        photo_app(1120.),
        svg_app(1120.),
    ]
    .map(|mut app| {
        app.prev.settings_path = Some(app._dir.path().join("menu.toml"));
        app.frame(TITLE_BAR, Size::new(1120., 820.), false);
        app
    })
}

fn more(app: &mut App) {
    toolbar_click(app, iced::Point::new(app.size.width - 21., 27.));
    check(app, "More", "Reading Locks");
}

fn check_panel(app: &mut App, clicked: &str, panel: &str, toolbar: bool) {
    let doc = app.doc();
    let overflow_open = if let Some(pdf) = app.prev.pdf_mut(doc) {
        pdf.overflow_shown()
    } else if let Some(md) = app.prev.markdown_mut(doc) {
        md.overflow_shown()
    } else {
        app.prev.images_mut(doc).unwrap().overflow_shown()
    };
    assert_eq!(overflow_open, !toolbar, "after {clicked}");
    assert_eq!(
        app.prev.menu_state().reading.split_options,
        toolbar,
        "after {clicked}"
    );
    assert!(
        label_bounds(app, panel).is_some(),
        "lost {panel} after {clicked}"
    );
}

fn check(app: &mut App, clicked: &str, panel: &str) {
    check_panel(app, clicked, panel, false);
}

fn choices(app: &mut App, panel: &str, labels: &[&str]) {
    choices_in(app, panel, false, labels);
}

fn choices_in(app: &mut App, panel: &str, toolbar: bool, labels: &[&str]) {
    for label in labels {
        let at = laid_out_labels(app)
            .into_iter()
            .rev()
            .find(|(s, b)| s == label && b.y > TITLE_BAR)
            .unwrap_or_else(|| panic!("missing {label} in {panel}"))
            .1
            .center();
        move_pointer(app, at);
        let cursor = reading_cursor(app);
        assert!(
            matches!(
                cursor,
                mouse::Interaction::Idle | mouse::Interaction::Pointer
            ),
            "{panel} at {label} showed {cursor:?}"
        );
        app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let messages = app.pass(&[Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left,
        ))]);
        assert!(!messages.is_empty(), "no action at {label} in {panel}");
        for msg in messages {
            // Check the synchronous menu effect without executing a system
            // clipboard write, recognition request, or native dialog.
            let task = app.prev.update(msg);
            if !matches!(
                *label,
                "Copy Image" | "Copy SVG Source" | "Copy All as Markdown" | "Recognize Text"
            ) {
                app.absorb(task);
            }
        }
        app.settle(vec![]);
        check_panel(app, label, panel, toolbar);
    }
}

fn split_choices(app: &mut App, toolbar: bool) {
    let panel = "Swap Panes";
    for (label, orientation) in [("Top & Bottom", Horizontal), ("Side by Side", Vertical)] {
        choices_in(app, panel, toolbar, &[label]);
        assert_eq!(app.prev.menu_state().split_active, Some(orientation));
    }
    let original = app.prev.menu_state().reading.pane;
    choices_in(app, panel, toolbar, &[panel]);
    assert_eq!(app.prev.menu_state().reading.pane, original.other());
    choices_in(
        app,
        panel,
        toolbar,
        &["Link Scrolling", "Keep Pages Aligned", "Same Distance"],
    );
    assert!(app.prev.menu_state().linked);
    for pane in [Pane::First, Pane::Second] {
        for rate in Rate::ALL {
            sideways::select_rate(app, rate.label(), pane);
            check_panel(app, rate.label(), panel, toolbar);
            assert_eq!(
                app.prev.menu_state().reading.linked.rates[pane as usize],
                rate
            );
        }
    }
    choices_in(app, panel, toolbar, &["Link Scrolling"]);
    assert!(!app.prev.menu_state().linked);
}

#[test]
fn ui_invariant_split_options_stay_open_in_every_reader() {
    for mut app in readers() {
        let button = iced::Point::new(105., 27.);
        show_again(&mut app);
        finish(&mut app);
        toolbar_click(&mut app, button);
        check_panel(&mut app, "toolbar", "Swap Panes", true);
        split_choices(&mut app, true);
        dispatch_real_escape(&mut app);
        assert!(!app.prev.menu_state().reading.split_options);
        assert!(app.prev.menu_state().split_active.is_some());
        toolbar_click(&mut app, button);
        toolbar_click(&mut app, iced::Point::new(380., 650.));
        assert!(!app.prev.menu_state().reading.split_options);
        toolbar_click(&mut app, button);
        check_panel(&mut app, "reopen after outside press", "Swap Panes", true);
        toolbar_click_label(&mut app, "Side by Side");
        assert!(app.prev.menu_state().split_active.is_none());
        // Run the same complete window update as the Mac shortcut, including
        // the chooser state copied back to each reader after dispatch.
        let toggle = Message::External(crate::External::Menu(Action::ToggleSplitView));
        app.deliver(vec![toggle.clone()]);
        app.settle(vec![]);
        assert!(app.prev.menu_state().split_active.is_some());
        toolbar_click(&mut app, button);
        check_panel(&mut app, "empty split", "Swap Panes", true);
        app.deliver(vec![toggle]);
        app.settle(vec![]);
        assert!(app.prev.menu_state().split_active.is_none());
        assert!(!app.prev.menu_state().reading.split_options);
    }
}

#[test]
fn ui_invariant_page_crop_keeps_page_tools_open() {
    use prev::pdf::{markup::Tool, viewer::editing::EditMessage};
    let mut app = fixture(1120.);
    app.send_pdf(P::Edit(EditMessage::SetTool(Tool::Area)));
    let b = app.scroller().0;
    let (x, y) = app.in_view(iced::Point::new(b.center_x(), b.center_y()));
    app.tell_pdf(PdfMessage::Press {
        x,
        y,
        clicks: 1,
        link: None,
    });
    app.tell_pdf(PdfMessage::Drag {
        x: x + 90.,
        y: y + 90.,
    });
    app.tell_pdf(PdfMessage::Release {
        x: x + 90.,
        y: y + 90.,
    });
    assert!(app.pdf().can_crop());
    more(&mut app);
    choices(&mut app, "Rotate Left", &["Page Tools", "Crop"]);
    finish(&mut app);
    check(&mut app, "Crop", "Rotate Left");
}

#[test]
fn ui_invariant_more_keeps_every_non_modal_choice_open() {
    let _file = prev_test_kit::bookmark_file_lock();
    for (index, mut app) in readers().into_iter().enumerate() {
        more(&mut app);
        choices(
            &mut app,
            "Side by Side",
            &["Split View", "Side by Side", "Top & Bottom", "Top & Bottom"],
        );
        assert!(app.prev.menu_state().split_active.is_none());
        choices(&mut app, "Swap Panes", &["Side by Side"]);
        // The chooser is outside More. Fill it using actual pointer events.
        toolbar_click_label(&mut app, "+");
        toolbar_click_label(&mut app, "This Document Again");
        finish(&mut app);
        more(&mut app);
        choices(&mut app, "Swap Panes", &["Split View"]);
        split_choices(&mut app, false);
        choices(&mut app, "Side by Side", &["Side by Side"]);
        choices(
            &mut app,
            "Open in New Tab",
            &["Open File", "Open in New Tab", "Open in New Window"],
        );
        choices(&mut app, "Lock Zoom", &["Reading Locks"]);
        for name in [
            "Lock Zoom",
            "Lock Horizontal Scroll",
            "Lock Vertical Scroll",
        ] {
            if index == 1 && name == "Lock Horizontal Scroll" {
                continue;
            }
            choices(&mut app, "Lock Zoom", &[name]);
            assert!(app.prev.menu_state().reading.locks.any());
            choices(&mut app, "Lock Zoom", &[name]);
            assert!(!app.prev.menu_state().reading.locks.any());
        }
        choices(
            &mut app,
            "Reading Locks",
            &["Laser Pointer", "Laser Pointer"],
        );
        if index < 2 {
            choices(&mut app, "Night", &["Paper", "Night", "Hearth", "Original"]);
            choices(&mut app, "Slow", &["Page Layout"]);
        } else {
            choices(&mut app, "Slow", &["Image Display"]);
        }
        choices(&mut app, "Slow", &["Fast", "Slow", "Normal"]);
        match index {
            0 => {
                choices(
                    &mut app,
                    "Slow",
                    &[
                        "Two Pages",
                        "One Page",
                        "Fit Page",
                        "Actual Size",
                        "Fit Width",
                        "Wide",
                        "Extra Wide",
                        "Small",
                        "Edge to Edge",
                    ],
                );
                choices(
                    &mut app,
                    "Reading Locks",
                    &[
                        "Add Bookmark",
                        "Remove Bookmark",
                        "Add Note",
                        "Stop Adding Notes",
                    ],
                );
                choices(&mut app, "Rotate Left", &["Page Tools", "Rotate Left"]);
                finish(&mut app);
                choices(&mut app, "Rotate Left", &["Undo"]);
                finish(&mut app);
                choices(&mut app, "Rotate Left", &["Redo"]);
                finish(&mut app);
                choices(
                    &mut app,
                    "Rotate Left",
                    &[
                        "Laser Pointer",
                        "Laser Pointer",
                        "Add Note",
                        "Stop Adding Notes",
                    ],
                );
                for name in [
                    "Rotate Right",
                    "Insert Blank Page",
                    "Delete Page",
                    "Copy Page",
                    "Paste Page",
                    "Recognize Text",
                    "Select All Pages",
                ] {
                    choices(&mut app, "Rotate Left", &[name]);
                    finish(&mut app);
                    check(&mut app, name, "Rotate Left");
                }
            }
            1 => {
                choices(
                    &mut app,
                    "Slow",
                    &["+", "−", "Full", "Focused", "Hand", "Cursor"],
                );
                choices(
                    &mut app,
                    "Reading Locks",
                    &["Inspector", "Inspector", "Copy All as Markdown"],
                );
            }
            3 => {
                choices(&mut app, "Slow", &["Actual Size", "Zoom to Fit"]);
                // Inspector is a row of the menu itself, as in Markdown.
                choices(&mut app, "Reading Locks", &["Inspector", "Inspector"]);
                choices(
                    &mut app,
                    "Checkerboard",
                    &["Canvas Backdrop", "White", "Warm", "Dark", "Checkerboard"],
                );
                choices(&mut app, "Reading Locks", &["Copy SVG Source"]);
            }
            _ => {
                choices(&mut app, "Slow", &["Actual Size", "Zoom to Fit"]);
                // Inspector is a row of the menu itself, as in Markdown.
                choices(&mut app, "Reading Locks", &["Inspector", "Inspector"]);
                choices(
                    &mut app,
                    "Checkerboard",
                    &["Canvas Backdrop", "White", "Warm", "Dark", "Checkerboard"],
                );
                choices(
                    &mut app,
                    "Crop",
                    &[
                        "Image Tools",
                        "Adjust Color…",
                        "Adjust Color…",
                        "Resize…",
                        "Resize…",
                    ],
                );
                let bar = label_bounds(&mut app, "Rotate and Flip").unwrap();
                use image_window::Edit;
                for (i, edit) in [
                    Edit::RotateLeft,
                    Edit::RotateRight,
                    Edit::FlipHorizontal,
                    Edit::FlipVertical,
                ]
                .into_iter()
                .enumerate()
                {
                    let at = iced::Point::new(bar.x + 23. + 54. * i as f32, bar.y + 32.);
                    move_pointer(&mut app, at);
                    app.mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
                    let sent = app.mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                    assert!(
                        sent.iter()
                            .any(|msg| matches!(msg, Message::Image(_, I::Edit(which))
                        if std::mem::discriminant(which) == std::mem::discriminant(&edit))),
                        "missing {edit:?} at {at:?}"
                    );
                    finish(&mut app);
                    check(&mut app, "Rotate or Flip", "Crop");
                }
                choices(
                    &mut app,
                    "Reading Locks",
                    &["Undo", "Redo", "Copy Image", "Save"],
                );
                finish(&mut app);
                check(&mut app, "Save", "Crop");
                choices(&mut app, "Crop", &["Crop"]);
                app.prev.settings.assistant_mode = prev_store::settings::AssistantMode::SidePanel;
                // the Assistant is a button on the bar at this width.
                // Its row is in the menu only while the bar has no room.
                assert!(label_bounds(&mut app, "Assistant").is_none());
                app.frame(TITLE_BAR, Size::new(420., 820.), false);
                choices(&mut app, "Reading Locks", &["Assistant"]);
            }
        }
    }
}

#[test]
fn ui_invariant_chooser_link_rates_follow_documents_and_active_layout_closes() {
    use prev_store::settings::LinkedScrollMode;
    for mut app in readers() {
        app.prev.settings_path = Some(app._dir.path().join("split.toml"));
        app.frame(TITLE_BAR, Size::new(1120., 820.), false);
        more(&mut app);
        choices(&mut app, "Side by Side", &["Split View", "Side by Side"]);
        for retired in ["Exit Split View", "Close Split View"] {
            assert!(label_bounds(&mut app, retired).is_none());
        }
        choices(
            &mut app,
            "Link Scrolling",
            &["Link Scrolling", "Keep Pages Aligned"],
        );
        sideways::select_rate(&mut app, "0.5×", Pane::First);
        sideways::select_rate(&mut app, "1.5×", Pane::Second);
        choices(&mut app, "Top speed", &["Top & Bottom", "Swap Panes"]);
        let check_link = |app: &App| {
            let state = app.prev.menu_state();
            assert!(state.linked);
            assert_eq!(state.reading.mode, LinkedScrollMode::MatchPagePosition);
            assert_eq!(state.reading.linked.rates, [Rate::OneAndHalf, Rate::Half]);
            assert_eq!(state.reading.pane, Pane::Second);
        };
        check_link(&app);
        dispatch_real_escape(&mut app);
        toolbar_click(&mut app, iced::Point::new(105., 27.));
        check_panel(&mut app, "chooser", "Swap Panes", true);
        choices_in(
            &mut app,
            "Swap Panes",
            true,
            &["Link Scrolling", "Link Scrolling"],
        );
        check_link(&app);
        dispatch_real_escape(&mut app);
        toolbar_click_label(&mut app, "+");
        toolbar_click_label(&mut app, "This Document Again");
        finish(&mut app);
        check_link(&app);
        app.shortcut(Action::SplitOrientation(Horizontal));
        assert!(app.prev.menu_state().split_active.is_none());
        assert!(!app.prev.menu_state().linked);
        for action in [Action::SplitOrientation(Vertical), Action::LinkScrolling] {
            app.send(Message::External(crate::External::Menu(action)));
        }
        assert!(app.prev.menu_state().linked);
        app.send(Message::External(crate::External::Menu(
            Action::SplitOrientation(Vertical),
        )));
        assert!(app.prev.menu_state().split_active.is_none());
    }
}

#[test]
fn ui_invariant_hand_and_cursor_work_from_more_in_every_reader() {
    let mut small = fixture(900.);
    small.prev.settings_path = Some(small._dir.path().join("menu.toml"));
    for (index, mut app) in readers().into_iter().chain([small]).enumerate() {
        more(&mut app);
        let layout = if [2, 3].contains(&index) {
            "Image Display"
        } else {
            "Page Layout"
        };
        choices(&mut app, "Slow", &[layout]);
        for (label, hand) in [("Hand", true), ("Cursor", false), ("Hand", true)] {
            choices(&mut app, "Slow", &[label]);
            assert_eq!(app.prev.menu_state().hand, hand, "{index} {label}");
        }
    }
}
