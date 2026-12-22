//! Inspect the actual native menu tree without installing it or opening a window.
fn main() {
    macos::run();
}

mod macos {
    mod steps;
    use muda::{MenuItemKind, Submenu};
    use objc2_app_kit::NSEventModifierFlags as Flags;
    use prev::image::window::CanvasBackdrop;
    use prev::menu_macos::{MenuState, build, sync_menu_state};
    use prev::pdf::PaperMode;
    use prev::shortcuts::{self, Action, ToolKey};
    use prev::ui::reading::controls::{Pane, Rate};
    use prev_store::settings::{SplitOrientation, WidthMargins};

    fn group(entries: Vec<MenuItemKind>, name: &str) -> Submenu {
        entries
            .into_iter()
            .find_map(|e| match e {
                MenuItemKind::Submenu(sub) if sub.text() == name => Some(sub),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {name}"))
    }

    fn children(menu: &Submenu, expected: &[&str]) {
        let names: Vec<_> = menu
            .items()
            .into_iter()
            .filter_map(|e| match e {
                MenuItemKind::Submenu(s) => Some(s.text()),
                MenuItemKind::MenuItem(i) => Some(i.text()),
                MenuItemKind::Check(i) => Some(i.text()),
                _ => None,
            })
            .collect();
        assert_eq!(names, expected, "{}", menu.text());
    }

    #[expect(
        unsafe_code,
        reason = "Inspect native AppKit shortcut equivalents on the main thread"
    )]
    fn equivalent(group: &Submenu, title: &str) -> (String, Flags) {
        use muda::ContextMenu;
        // SAFETY: muda owns this NSMenu for the borrowed submenu's lifetime on the main thread.
        let menu = unsafe { &*group.ns_menu().cast::<objc2_app_kit::NSMenu>() };
        let item = menu
            .itemWithTitle(&objc2_foundation::NSString::from_str(title))
            .unwrap();
        (
            item.keyEquivalent().to_string(),
            item.keyEquivalentModifierMask(),
        )
    }

    fn has_item(menu: &Submenu, title: &str, enabled: Option<bool>) -> bool {
        menu.items().iter().any(|e| match e {
            MenuItemKind::MenuItem(i) => {
                i.text() == title && enabled.is_none_or(|on| i.is_enabled() == on)
            }
            _ => false,
        })
    }

    fn has_check(menu: &Submenu, title: &str, checked: bool, enabled: Option<bool>) -> bool {
        menu.items().iter().any(|e| match e {
            MenuItemKind::Check(i) => {
                i.text() == title
                    && i.is_checked() == checked
                    && enabled.is_none_or(|on| i.is_enabled() == on)
            }
            _ => false,
        })
    }

    fn menu_names_the_step_undo_will_take_back(edit: &Submenu) {
        use prev::image::window::{Edit, Message};
        use prev::undo::{Label, UndoState};
        use prev_test_kit::formats::photo_fixture;
        use prev_test_kit::reading::{finish, label_bounds, move_pointer, press_at, reading_image};
        use std::time::{Duration, Instant};

        let sync = |edits| {
            sync_menu_state(MenuState {
                has_window: true,
                edits,
                ..Default::default()
            })
        };
        sync(UndoState::default());
        assert!(has_item(edit, "Undo", Some(false)) && has_item(edit, "Redo", Some(false)));
        let check = |label, name: &str| {
            sync(UndoState {
                undo: Some(label),
                redo: None,
            });
            assert!(
                has_item(edit, &format!("Undo {name}"), Some(true)),
                "{name}"
            );
            assert!(has_item(edit, "Redo", Some(false)));
            sync(UndoState {
                undo: None,
                redo: Some(label),
            });
            assert!(
                has_item(edit, &format!("Redo {name}"), Some(true)),
                "{name}"
            );
            assert!(has_item(edit, "Undo", Some(false)));
        };
        for (key, name) in [
            ("typing", "Typing"),
            ("form-entry", "Form Entry"),
            ("move", "Move"),
            ("erase", "Erase"),
            ("delete-marks", "Delete Marks"),
            ("rotate-pages", "Rotate Pages"),
            ("move-pages", "Move Pages"),
            ("delete-pages", "Delete Pages"),
            ("insert-pages", "Insert Pages"),
            ("crop-pages", "Crop Pages"),
            ("sharpen-images", "Sharpen Images"),
            ("rotate", "Rotate"),
            ("flip", "Flip"),
            ("crop", "Crop"),
            ("resize", "Resize"),
            ("adjust-color", "Adjust Color"),
            ("sharpen", "Sharpen"),
        ] {
            check(Label::Step(key), name);
        }
        for (key, name) in [
            ("note", "Note"),
            ("text-box", "Text Box"),
            ("highlight", "Highlight"),
            ("underline", "Underline"),
            ("strikethrough", "Strikethrough"),
            ("squiggly", "Squiggly"),
            ("drawing", "Drawing"),
            ("shape", "Shape"),
            ("line", "Line"),
            ("stamp", "Stamp"),
            ("signature", "Signature"),
            ("redaction", "Redaction"),
        ] {
            check(Label::Add(key), &format!("Add {name}"));
            check(Label::Edit(key), &format!("Edit {name}"));
            check(Label::Delete(key), &format!("Delete {name}"));
        }

        // Re-read the actual AppKit items after clicking the offscreen ⋯ buttons.
        use prev::pdf::viewer::editing::EditMessage;
        use prev::pdf::window::{Bar, Message as Pdf};
        let mut pdf = prev_test_kit::reading::fixture(1040.);
        let add = prev_test_kit::save::note("Excellent");
        pdf.send_pdf(Pdf::Edit(EditMessage::Agent(Box::new(add))));
        let mut photo = photo_fixture(false);
        photo.send_image(Message::Edit(Edit::RotateRight));
        for (format, name, mut app) in [("Photo", "Rotate", photo), ("PDF", "Add Note", pdf)] {
            finish(&mut app);
            sync_menu_state(app.prev.menu_state());
            for (button, opposite) in [("Undo", "Redo"), ("Redo", "Undo")] {
                let title = format!("{button} {name}");
                assert!(has_item(edit, &title, Some(true)));
                if format == "PDF" {
                    app.send_pdf(Pdf::Overflow(Some(Bar::Main)));
                } else if !app.prev.images_mut(app.doc()).unwrap().overflow_shown() {
                    app.send_image(Message::ToggleOverflow);
                }
                let pos = label_bounds(&mut app, button).unwrap().center();
                move_pointer(&mut app, pos);
                let time = Instant::now() + Duration::from_secs(1);
                let _ = app.pass(&[iced::Event::Window(iced::window::Event::RedrawRequested(
                    time,
                ))]);
                if let Some(out) = std::env::var_os("COVE_UNDO_PICTURES") {
                    let picture = reading_image(&mut app, false);
                    assert_eq!(picture.width(), 2 * app.size.width as u32);
                    picture
                        .save(std::path::PathBuf::from(out).join(format!("{format}-{button}.png")))
                        .unwrap();
                }
                assert_eq!(label_bounds(&mut app, button).unwrap().center(), pos);
                assert!(
                    label_bounds(&mut app, &title).is_some(),
                    "missing hover {title}"
                );
                press_at(&mut app, pos.x, pos.y);
                finish(&mut app);
                sync_menu_state(app.prev.menu_state());
                assert!(has_item(edit, &format!("{opposite} {name}"), Some(true)));
            }
        }
    }

    pub fn run() {
        prev::i18n::set_language(Some("en"));
        let (menu, _, _) = build().unwrap();
        menu_names_the_step_undo_will_take_back(&group(menu.items(), "Edit"));
        let app = group(menu.items(), "Cove");
        #[cfg(feature = "public-updates")]
        {
            let entries = app.items();
            assert!(matches!(&entries[0], MenuItemKind::Predefined(_)));
            assert!(
                matches!(&entries[1], MenuItemKind::MenuItem(i) if i.text()=="Check for Updates…")
            );
            assert!(matches!(&entries[2], MenuItemKind::Predefined(_)));
            assert!(
                matches!(&entries[3], MenuItemKind::MenuItem(i) if i.id().as_ref()=="settings")
            );
            prev::menu_macos::update_item("Checking for Updates…", false);
            assert!(has_item(&app, "Checking for Updates…", Some(false)));
        }
        #[cfg(not(feature = "public-updates"))]
        assert!(!has_item(&app, "Check for Updates…", None));
        for name in ["File", "Edit", "View", "Tools", "Window", "Help"] {
            group(menu.items(), name);
        }
        let find = group(group(menu.items(), "Edit").items(), "Find");
        children(
            &find,
            &["Find", "Show All Results", "Find Next", "Find Previous"],
        );
        let (key, flags) = equivalent(&find, "Show All Results");
        assert!(key.eq_ignore_ascii_case("f") && flags.contains(Flags::Command | Flags::Shift));

        let (view, tools, go) = (
            group(menu.items(), "View"),
            group(menu.items(), "Tools"),
            group(menu.items(), "Go"),
        );
        let pdf = MenuState {
            has_window: true,
            zoom: true,
            split_view: true,
            two_pages: Some(true),
            margins: Some(WidthMargins::Small),
            paper: Some(PaperMode::Night),
            ..Default::default()
        };
        let md = MenuState {
            has_window: true,
            zoom: true,
            markdown_width: Some(false),
            split_view: true,
            markdown_linkable: true,
            split_active: Some(SplitOrientation::Horizontal),
            paper: Some(PaperMode::Hearth),
            ..Default::default()
        };
        let photo = MenuState {
            has_window: true,
            zoom: true,
            split_view: true,
            backdrop: Some(CanvasBackdrop::Warm),
            ..Default::default()
        };

        let markup = group(tools.items(), "Markup Tools");
        children(
            &markup,
            &[
                "Pen  P",
                "Eraser  E",
                "Highlight  H",
                "Text  T",
                "Shape  S",
                "Note  N",
                "Sign",
                "Redact  R",
            ],
        );
        for (state, can_draw, can_note) in [
            (
                MenuState {
                    markup: true,
                    active_tool: Some(ToolKey::Pen),
                    ..pdf
                },
                true,
                true,
            ),
            (
                MenuState {
                    markup: true,
                    active_tool: Some(ToolKey::Pen),
                    ..photo
                },
                true,
                false,
            ),
            (photo, false, false),
            (md, false, false),
            (MenuState::default(), false, false),
        ] {
            sync_menu_state(state);
            assert!(has_check(&markup, "Pen  P", can_draw, Some(can_draw)));
            assert!(has_check(&markup, "Note  N", false, Some(can_note)));
            assert!(has_check(
                &tools,
                "Cursor  V",
                state.zoom && !can_draw,
                Some(state.zoom)
            ));
            assert!(has_check(&tools, "Hand  M", false, Some(state.zoom)));
        }
        sync_menu_state(MenuState { hand: true, ..md });
        assert!(has_check(&tools, "Hand  M", true, Some(true)));

        // 1. The bookmark item flips.
        let add = MenuState {
            bookmark: true,
            ..pdf
        };
        let remove = MenuState {
            bookmarked: true,
            ..add
        };
        steps::check(&go, pdf);
        let shortcut = equivalent(&go, "Add Bookmark");
        for (state, title) in [
            (add, "Add Bookmark"),
            (remove, "Remove Bookmark"),
            (add, "Add Bookmark"),
            (remove, "Remove Bookmark"),
            (md, "Add Bookmark"),
            (remove, "Remove Bookmark"),
            (photo, "Add Bookmark"),
        ] {
            sync_menu_state(state);
            assert_eq!(equivalent(&go, title), shortcut);
            assert!(go.items().iter().any(|item| matches!(
                item, MenuItemKind::MenuItem(i) if i.id().as_ref() == "bookmark" && i.text() == title && i.is_enabled() == state.bookmark
            )));
        }

        // 2. Switching across PDF, Markdown, and Photo rebuilds format-specific submenus cleanly.
        use prev_test_kit::reading::{FOLDER_MODES, FOLDER_POSITIONS, FOLDER_SWITCHES};
        for state in [pdf, md, photo, pdf, photo, md] {
            sync_menu_state(state);
            let folder = group(view.items(), "Folder Bar");
            children(
                &folder,
                &[&FOLDER_MODES[..], &["Position"], &FOLDER_SWITCHES].concat(),
            );
            children(&group(folder.items(), "Position"), &FOLDER_POSITIONS);
            children(
                &group(view.items(), "Reading Locks"),
                &[
                    "Lock Zoom",
                    "Lock Horizontal Scroll",
                    "Lock Vertical Scroll",
                ],
            );
            children(
                &group(view.items(), "Scroll Speed"),
                &["Slow", "Normal", "Fast"],
            );
            let split = group(view.items(), "Split View Options");
            assert!(has_check(
                &view,
                "Split View",
                state.split_active.is_some(),
                None
            ));
            children(
                &split,
                if state == md {
                    &[
                        "Side by Side",
                        "Top & Bottom",
                        "Swap Panes",
                        "Link Scrolling",
                    ]
                } else {
                    &["Side by Side", "Top & Bottom"]
                },
            );
            assert!(!split.items()[0].as_check_menuitem_unchecked().is_checked());
            assert_eq!(
                split.items()[1].as_check_menuitem_unchecked().is_checked(),
                state == md
            );
            for (id, present) in [
                ("zoom-in", state != md),
                ("zoom-out", state != md),
                ("inspector", true),
            ] {
                assert_eq!(
                    view.items()
                        .iter()
                        .filter(|i| i.id().as_ref() == id)
                        .count(),
                    usize::from(present)
                );
            }
            if state != md {
                assert!(has_item(&view, "Zoom In", None) && has_item(&view, "Zoom Out", None));
            }
            if state == photo {
                let display = group(view.items(), "Image Display");
                children(&display, &["Fit Width", "Zoom to Fit", "Actual Size"]);
                assert!(has_item(&display, "Fit Width", Some(true)));
                children(
                    &group(view.items(), "Canvas Backdrop"),
                    &["Warm", "White", "Dark", "Checkerboard"],
                );
                children(
                    &group(tools.items(), "Image Tools"),
                    &[
                        "Crop",
                        "Adjust Color…",
                        "Resize…",
                        "Rotate Left",
                        "Rotate Right",
                        "Flip Horizontal",
                        "Flip Vertical",
                    ],
                );
            } else {
                children(
                    &group(view.items(), "Paper"),
                    &["Original", "Night", "Hearth"],
                );
                let layout = group(view.items(), "Page Layout");
                if state == md {
                    children(&layout, &["Text Size", "Reading Width"]);
                    let ts = group(layout.items(), "Text Size");
                    children(&ts, &["Larger Text", "Smaller Text", "Actual Size"]);
                    for (title, ch) in [("Larger Text", "="), ("Smaller Text", "-")] {
                        let (k, m) = equivalent(&ts, title);
                        assert!(k == ch && m.contains(Flags::Command));
                    }
                } else {
                    children(
                        &layout,
                        &[
                            "One Page",
                            "Two Pages",
                            "Fit Width",
                            "Fit Page",
                            "Actual Size",
                            "Page Margins",
                        ],
                    );
                    let margins = group(layout.items(), "Page Margins");
                    children(
                        &margins,
                        &["Edge to Edge", "Small", "Medium", "Wide", "Extra Wide"],
                    );
                    for (choice, label) in [
                        (WidthMargins::Edge, "Edge to Edge"),
                        (WidthMargins::Medium, "Medium"),
                        (WidthMargins::Wide, "Wide"),
                        (WidthMargins::ExtraWide, "Extra Wide"),
                        (WidthMargins::Small, "Small"),
                    ] {
                        sync_menu_state(MenuState {
                            margins: Some(choice),
                            ..pdf
                        });
                        for item in margins.items() {
                            let c = item.as_check_menuitem_unchecked();
                            let sel = c.text() == label;
                            assert_eq!((c.is_enabled(), c.is_checked()), (!sel, sel));
                        }
                    }
                    children(
                        &group(tools.items(), "Page Tools"),
                        &[
                            "Rotate Left",
                            "Rotate Right",
                            "Insert Blank Page",
                            "Insert from File…",
                            "Copy Pages",
                            "Paste Pages",
                            "Select All Pages",
                            "Delete Pages",
                            "Crop",
                            "Recognize Text",
                            "Apply Redactions…",
                        ],
                    );
                }
            }
        }

        // 3. Swap Panes, Link Scrolling, and per-pane speed submenus across split orientations.
        for state in [pdf, photo, md] {
            sync_menu_state(MenuState {
                split_active: Some(SplitOrientation::Vertical),
                ..state
            });
            assert!(has_item(
                &group(view.items(), "Split View Options"),
                "Swap Panes",
                Some(true)
            ));
        }
        sync_menu_state(MenuState {
            markdown_linkable: false,
            ..md
        });
        children(
            &group(view.items(), "Split View Options"),
            &["Side by Side", "Top & Bottom"],
        );

        for layout in [SplitOrientation::Horizontal, SplitOrientation::Vertical] {
            for mut chooser in [pdf, md, photo] {
                chooser.split_active = Some(layout);
                chooser.reading.comparison = Some(layout);
                chooser.markdown_linkable = false;
                sync_menu_state(chooser);
                let split = group(view.items(), "Split View Options");
                for (idx, orient) in [SplitOrientation::Vertical, SplitOrientation::Horizontal]
                    .iter()
                    .enumerate()
                {
                    let entries = split.items();
                    let item = entries[idx].as_check_menuitem_unchecked();
                    assert!(item.is_checked() == (*orient == layout) && item.is_enabled());
                }
                assert!(has_check(&split, "Link Scrolling", false, Some(true)));
            }
            let mut pair = MenuState {
                split_active: Some(layout),
                linked: true,
                ..pdf
            };
            pair.reading.comparison = Some(layout);
            pair.reading.linked.enabled = true;
            pair.reading.linked.rates = [Rate::Half, Rate::OneAndHalf];
            sync_menu_state(pair);
            let split = group(view.items(), "Split View Options");
            let titles = [Pane::First, Pane::Second].map(|p| format!("{} speed", p.name(layout)));
            children(
                &split,
                &[
                    "Side by Side",
                    "Top & Bottom",
                    "Swap Panes",
                    "Link Scrolling",
                    "Same Distance",
                    "Keep Pages Aligned",
                    &titles[0],
                    &titles[1],
                ],
            );
            for (title, chosen) in titles.iter().zip([0, 4]) {
                let speeds = group(split.items(), title);
                children(&speeds, &["0.5×", "0.75×", "1×", "1.25×", "1.5×", "2×"]);
                for (i, entry) in speeds.items().iter().enumerate() {
                    let c = entry.as_check_menuitem_unchecked();
                    assert_eq!((c.is_checked(), c.is_enabled()), (i == chosen, i != chosen));
                }
            }
            pair.linked = false;
            sync_menu_state(pair);
            children(
                &split,
                &[
                    "Side by Side",
                    "Top & Bottom",
                    "Swap Panes",
                    "Link Scrolling",
                ],
            );
            sync_menu_state(pdf);
            children(&split, &["Side by Side", "Top & Bottom"]);
        }

        // 4. Custom shortcuts apply to native menu key equivalents and tool hints.
        for (binding, expected) in [("j", ""), ("Shift+J", ""), ("Cmd+J", "j"), ("", "")] {
            let keys = toml::from_str(&format!("laser-pointer = '{binding}'\npen = 'Cmd+Shift+B'"))
                .unwrap();
            assert!(shortcuts::configure(&keys).is_empty());
            let (updated, _, _) = build().unwrap();
            let (key, mods) =
                equivalent(&group(updated.items(), "View"), &prev::fl!("laser-pointer"));
            assert_eq!(key.to_lowercase(), expected);
            assert!(key.is_empty() || mods.contains(Flags::Command));
            let labels = group(group(updated.items(), "Tools").items(), "Markup Tools");
            let (key, mods) = equivalent(&labels, "Pen");
            assert!(key.eq_ignore_ascii_case("b") && mods.contains(Flags::Command | Flags::Shift));
            assert_eq!(
                shortcuts::hint("Pen".into(), Action::Tool(ToolKey::Pen)),
                "Pen  ⇧⌘B"
            );
        }
        println!("menu_macos: native menu hierarchy and format changes passed");
    }
}
