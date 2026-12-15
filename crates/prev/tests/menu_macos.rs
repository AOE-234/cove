//! Inspect the actual native menu tree without installing it or opening a window.
fn main() {
    #[cfg(target_os = "macos")]
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use muda::{MenuItemKind, Submenu};
    use prev::image::window::CanvasBackdrop;
    use prev::menu_macos::{MenuState, build, sync_menu_state};
    use prev::pdf::PaperMode;
    use prev_store::settings::{SplitOrientation, WidthMargins};

    fn group(entries: Vec<MenuItemKind>, name: &str) -> Submenu {
        entries
            .into_iter()
            .find_map(|entry| match entry {
                MenuItemKind::Submenu(sub) if sub.text() == name => Some(sub),
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {name}"))
    }

    fn children(menu: &Submenu, expected: &[&str]) {
        let names: Vec<_> = menu
            .items()
            .into_iter()
            .filter_map(|entry| match entry {
                MenuItemKind::Submenu(sub) => Some(sub.text()),
                MenuItemKind::MenuItem(item) => Some(item.text()),
                MenuItemKind::Check(item) => Some(item.text()),
                _ => None,
            })
            .collect();
        assert_eq!(names, expected, "{}", menu.text());
    }

    #[expect(unsafe_code, reason = "Inspect native AppKit shortcut equivalents on the main thread")]
    fn equivalent(group: &Submenu, title: &str) -> (String, objc2_app_kit::NSEventModifierFlags) {
        use muda::ContextMenu;
        use objc2_app_kit::NSMenu;
        use objc2_foundation::NSString;
        // SAFETY: muda owns this NSMenu for the borrowed submenu's lifetime.
        // This headless integration test runs on the process main thread.
        let menu = unsafe { &*group.ns_menu().cast::<NSMenu>() };
        let item = menu.itemWithTitle(&NSString::from_str(title)).unwrap();
        (
            item.keyEquivalent().to_string(),
            item.keyEquivalentModifierMask(),
        )
    }

    pub fn run() {
        prev::i18n::set_language(Some("en"));
        let (menu, _, _) = build().unwrap();
        for name in ["File", "Edit", "View", "Tools", "Window", "Help"] {
            group(menu.items(), name);
        }
        let find = group(group(menu.items(), "Edit").items(), "Find");
        children(
            &find,
            &["Find", "Show All Results", "Find Next", "Find Previous"],
        );
        let (key, flags) = equivalent(&find, "Show All Results");
        assert_eq!(key.to_lowercase(), "f");
        assert!(flags.contains(Flags::Command | Flags::Shift));
        let view = group(menu.items(), "View");
        let tools = group(menu.items(), "Tools");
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
        for state in [pdf, md, photo, pdf, photo, md] {
            sync_menu_state(state);
            children(
                &group(view.items(), "Reading Locks"),
                &[
                    "Lock Zoom",
                    "Lock Horizontal Scroll",
                    "Lock Vertical Scroll",
                    "Unlock All",
                ],
            );
            children(
                &group(view.items(), "Scroll Speed"),
                &["Slow", "Normal", "Fast"],
            );
            let split = group(view.items(), "Split View Options");
            assert!(view.items().iter().any(|item| matches!(
                item, MenuItemKind::Check(i) if i.text() == "Split View" && i.is_checked() == state.split_active.is_some()
            )));
            if state == md {
                children(
                    &split,
                    &[
                        "Side by Side",
                        "Top & Bottom",
                        "Swap Sides",
                        "Link Scrolling",
                    ],
                );
            } else {
                children(&split, &["Side by Side", "Top & Bottom"]);
            }
            assert!(!split.items()[0].as_check_menuitem_unchecked().is_checked());
            assert_eq!(
                split.items()[1].as_check_menuitem_unchecked().is_checked(),
                state == md
            );
            for (id, present) in [
                ("zoom-in", state != md),
                ("zoom-out", state != md),
                ("inspector", state != photo),
            ] {
                assert_eq!(
                    view.items()
                        .iter()
                        .filter(|i| i.id().as_ref() == id)
                        .count(),
                    usize::from(present)
                );
            }
            if state == photo {
                children(
                    &group(view.items(), "Image Display"),
                    &["Zoom to Fit", "Actual Size", "Details"],
                );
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
                    children(&layout, &["Text Size", "Reading Width", "Pointer"]);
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
                    children(
                        &group(layout.items(), "Page Margins"),
                        &["Edge to Edge", "Small", "Wide", "Extra Wide"],
                    );
                    let margins = group(layout.items(), "Page Margins");
                    for (choice, label) in [
                        (WidthMargins::Edge, "Edge to Edge"),
                        (WidthMargins::Wide, "Wide"),
                        (WidthMargins::ExtraWide, "Extra Wide"),
                        (WidthMargins::Small, "Small"),
                    ] {
                        sync_menu_state(MenuState { margins: Some(choice), ..pdf });
                        for item in margins.items() {
                            let check = item.as_check_menuitem_unchecked();
                            let selected = check.text() == label;
                            assert_eq!(check.is_enabled(), !selected);
                            assert_eq!(check.is_checked(), selected);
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
        // The reading reference is reversible. Markdown source and
        // preview retain their assigned sides during editing.
        for state in [pdf, photo, md] {
            sync_menu_state(MenuState {
                split_active: Some(SplitOrientation::Vertical),
                ..state
            });
            let split = group(view.items(), "Split View Options");
            assert!(split.items().iter().any(|item| matches!(
                item, MenuItemKind::MenuItem(i) if i.text() == "Swap Sides" && i.is_enabled()
            )));
        }
        sync_menu_state(MenuState {
            markdown_linkable: false,
            ..md
        });
        children(
            &group(view.items(), "Split View Options"),
            &["Side by Side", "Top & Bottom"],
        );

        // Rebuild the real AppKit objects with the same path used by install().
        use objc2_app_kit::NSEventModifierFlags as Flags;
        use prev::ui::reading::controls::{Pane, Rate};
        for layout in [SplitOrientation::Horizontal, SplitOrientation::Vertical] {
            for mut chooser in [pdf, md, photo] {
                chooser.split_active = Some(layout);
                chooser.reading.comparison = Some(layout);
                chooser.markdown_linkable = false;
                sync_menu_state(chooser);
                let split = group(view.items(), "Split View Options");
                for (index, orientation) in [SplitOrientation::Vertical, SplitOrientation::Horizontal].iter().enumerate() {
                    let entries = split.items();
                    let layout_item = entries[index].as_check_menuitem_unchecked();
                    assert_eq!(layout_item.is_checked(), *orientation == layout);
                    assert!(layout_item.is_enabled(), "the checked layout must toggle off");
                }
                assert!(split.items().iter().any(|item| matches!(
                    item, MenuItemKind::Check(i) if i.text() == "Link Scrolling" && i.is_enabled() && !i.is_checked()
                )));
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
            let titles =
                [Pane::First, Pane::Second].map(|pane| format!("{} speed", pane.name(layout)));
            children(
                &split,
                &[
                    "Side by Side",
                    "Top & Bottom",
                    "Swap Sides",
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
                    let item = entry.as_check_menuitem_unchecked();
                    assert_eq!(item.is_checked(), i == chosen);
                    assert_eq!(item.is_enabled(), i != chosen);
                }
            }
            pair.linked = false;
            sync_menu_state(pair);
            children(
                &split,
                &[
                    "Side by Side",
                    "Top & Bottom",
                    "Swap Sides",
                    "Link Scrolling",
                ],
            );
            sync_menu_state(pdf);
            children(&split, &["Side by Side", "Top & Bottom"]);
        }

        use prev::shortcuts::{self, Action, ToolKey};
        for (binding, expected) in [("j", ""), ("Shift+J", ""), ("Cmd+J", "j"), ("", "")] {
            let keys = toml::from_str(&format!("laser-pointer = '{binding}'\npen = 'Cmd+Shift+B'"))
                .unwrap();
            assert!(shortcuts::configure(&keys).is_empty());
            let (updated, _, _) = build().unwrap();
            let view = group(updated.items(), "View");
            let (key, modifiers) = equivalent(&view, &prev::fl!("laser-pointer"));
            assert_eq!(key.to_lowercase(), expected);
            if !key.is_empty() {
                assert!(modifiers.contains(Flags::Command));
            }
            let tools = group(updated.items(), "Tools");
            let labels = group(tools.items(), "Tool Shortcuts");
            let (key, mods) = equivalent(&labels, "Pen (Freehand)");
            assert_eq!(key.to_lowercase(), "b");
            assert!(mods.contains(Flags::Command | Flags::Shift));
            assert_eq!(
                shortcuts::hint("Pen".into(), Action::Tool(ToolKey::Pen)),
                "Pen  ⇧⌘B"
            );
        }
        println!("menu_macos: native menu hierarchy and format changes passed");
    }
}
