use super::*;

/// The item for action `id`, with its label and shortcut, recorded so
/// [`sync_menu_state`] can enable or disable it dynamically.
fn item(id: &'static str, label: String, items: &mut HashMap<&'static str, MenuItem>) -> MenuItem {
    let key = ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .and_then(|(_, action)| accelerator(*action));
    let entry = MenuItem::with_id(id, label, true, key);
    items.insert(id, entry.clone());
    entry
}

// Show single-letter shortcuts without making AppKit intercept typing.
fn tool_label(title: String, action: Action) -> String {
    if accelerator(action).is_some() {
        title
    } else {
        shortcuts::hint(title, action)
    }
}

/// Copy, Paste and Select All: the system's own items while they keep
/// their standard shortcuts, so text fields still get those keys; prev's,
/// with the shortcut the settings give, when that changed.
fn standard(
    id: &'static str,
    label: String,
    system: fn(Option<&str>) -> PredefinedMenuItem,
    standard: Code,
    items: &mut HashMap<&'static str, MenuItem>,
) -> Box<dyn IsMenuItem> {
    let action = ACTIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .map(|(_, action)| *action);
    let unchanged = action
        .and_then(accelerator)
        .is_some_and(|key| key == Accelerator::new(Modifiers::META, standard));
    if unchanged {
        Box::new(system(Some(&label)))
    } else {
        Box::new(item(id, label, items))
    }
}

/// Builds the menu bar in the interface's language and puts it up.
/// Called at start and when the language changes; on the main thread.
pub fn install() {
    match build() {
        Ok((menu, window, help)) => {
            menu.init_for_nsapp();
            configure_native_tab_items();
            window.set_as_windows_menu_for_nsapp();
            help.set_as_help_menu_for_nsapp();
            MENU.with(|slot| *slot.borrow_mut() = Some(menu));
            // Populate File > Open in New Window and File > Open in New Tab hover
            // submenus with live recent files plus Open from Finder… (replacing the
            // redundant standalone Open Recent item).
            crate::recents_macos::install_open_submenus(
                "Open in New Window",
                "Open in New Tab",
                "Open from Finder…",
                &crate::fl!("menu-clear-recent"),
            );
            crate::share_macos::install_menu(&crate::fl!("menu-share"), &crate::fl!("menu-export"));
            set_close_whole_window_visible(false);
        }
        Err(error) => eprintln!("prev: no menu bar: {error}"),
    }
}

/// Construct the native hierarchy on the main thread without installing it.
/// The headless parity test walks the same menu objects used at startup.
pub fn build() -> muda::Result<(Menu, Submenu, Submenu)> {
    LAST_MENU_STATE.set(None);
    use crate::fl;
    let separator = PredefinedMenuItem::separator;
    let mut items = HashMap::new();
    let about = AboutMetadata {
        name: Some("Cove".into()),
        version: Some(env!("COVE_VERSION").into()),
        short_version: Some(concat!("Build ", env!("COVE_BUILD")).into()),
        // macOS draws the copyright line small, grey and centred under the
        // version; plain credits text would come out large and left-aligned.
        copyright: Some(
            "Built on prev by Scramble Tools\nAGPL-3.0-or-later \u{b7} github.com/AOE-234/cove"
                .into(),
        ),
        license: Some("AGPL-3.0-or-later".into()),
        website: Some("https://github.com/AOE-234/cove".into()),
        ..AboutMetadata::default()
    };
    let app = Submenu::with_items(
        "Cove",
        true,
        &[
            &PredefinedMenuItem::about(Some(&fl!("menu-about")), Some(about)),
            #[cfg(feature = "public-updates")]
            &item("updates", "Check for Updates…".into(), &mut items),
            &separator(),
            &item("settings", fl!("menu-settings"), &mut items),
            &separator(),
            &PredefinedMenuItem::services(Some(&fl!("menu-services"))),
            &separator(),
            &PredefinedMenuItem::hide(Some(&fl!("menu-hide"))),
            &PredefinedMenuItem::hide_others(Some(&fl!("menu-hide-others"))),
            &PredefinedMenuItem::show_all(Some(&fl!("menu-show-all"))),
            &separator(),
            &item("quit", fl!("menu-quit"), &mut items),
        ],
    )?;
    let close = item("close", fl!("menu-close"), &mut items);
    let new_window_menu = Submenu::with_items(
        "Open in New Window",
        true,
        &[&item(
            "new-window",
            "New Empty Window".to_owned(),
            &mut items,
        )],
    )?;
    let new_tab_menu = Submenu::with_items(
        "Open in New Tab",
        true,
        &[&item("new-tab", "Open from Finder…".to_owned(), &mut items)],
    )?;
    let file = Submenu::with_items(
        fl!("menu-file"),
        true,
        &[
            &item("start-screen", fl!("menu-start-screen"), &mut items),
            &separator(),
            &new_window_menu,
            &new_tab_menu,
            &item(
                "reopen-closed-tab",
                fl!("menu-reopen-closed-tab"),
                &mut items,
            ),
            &item("open", fl!("menu-open"), &mut items),
            &item("open-folder", "Open Folder…".to_owned(), &mut items),
            &item("combine-files", "Combine Files…".to_owned(), &mut items),
            &separator(),
            &close,
            &item(
                "close-whole-window",
                fl!("menu-close-whole-window"),
                &mut items,
            ),
            &separator(),
            &item("save", fl!("menu-save"), &mut items),
            &item("rename", fl!("menu-rename"), &mut items),
            &item("reveal", fl!("menu-reveal"), &mut items),
            &separator(),
            &item("move-to-trash", "Move to Trash".to_owned(), &mut items),
            &separator(),
            &item("export", fl!("menu-export"), &mut items),
            &item("export-flattened", fl!("menu-export-flattened"), &mut items),
            &separator(),
            &item("print", fl!("menu-print"), &mut items),
        ],
    )?;
    let copy = standard(
        "copy",
        fl!("menu-copy"),
        PredefinedMenuItem::copy,
        Code::KeyC,
        &mut items,
    );
    let paste = standard(
        "paste",
        fl!("menu-paste"),
        PredefinedMenuItem::paste,
        Code::KeyV,
        &mut items,
    );
    let select_all = standard(
        "select-all",
        fl!("menu-select-all"),
        PredefinedMenuItem::select_all,
        Code::KeyA,
        &mut items,
    );
    let edit = Submenu::with_items(
        fl!("menu-edit"),
        true,
        &[
            &item("undo", fl!("menu-undo"), &mut items),
            &item("redo", fl!("menu-redo"), &mut items),
            &separator(),
            &PredefinedMenuItem::cut(Some(&fl!("menu-cut"))),
            copy.as_ref(),
            paste.as_ref(),
            select_all.as_ref(),
            &separator(),
            &Submenu::with_items(
                fl!("menu-find"),
                true,
                &[
                    &item("find", fl!("menu-find"), &mut items),
                    &item("show-all-results", "Show All Results".into(), &mut items),
                    &item("find-next", fl!("menu-find-next"), &mut items),
                    &item("find-previous", fl!("menu-find-previous"), &mut items),
                ],
            )?,
        ],
    )?;
    let paper = Submenu::new(Panel::Paper.label(), true);
    let mut choices = Vec::new();
    for (id, mode, label) in [
        (
            "paper-original",
            PaperMode::Original,
            fl!("menu-paper-original"),
        ),
        ("paper-night", PaperMode::Night, fl!("menu-paper-night")),
        ("paper-hearth", PaperMode::Hearth, fl!("menu-paper-hearth")),
    ] {
        let entry =
            muda::CheckMenuItem::with_id(id, label, false, false, accelerator(Action::Paper(mode)));
        paper.append(&entry)?;
        choices.push((mode, entry));
    }
    PAPER.with_borrow_mut(|items| *items = choices);
    // View ▸ Page Layout: the same choices as `…` ▸ Page Layout.
    let mut layouts = Vec::new();
    let mut layout = |id: &'static str, choice: Layout, label: String| {
        let entry = muda::CheckMenuItem::with_id(
            id,
            label,
            false,
            false,
            accelerator(Action::Layout(choice)),
        );
        layouts.push((choice, entry.clone()));
        entry
    };
    let one_page = layout("one-page", Layout::OnePage, fl!("reading-one-page"));
    let two_pages = layout("two-pages", Layout::TwoPages, fl!("pdf-view-two-pages"));
    let edge = layout(
        "margins-edge",
        Layout::Margins(WidthMargins::Edge),
        fl!("settings-width-edge"),
    );
    let small = layout(
        "margins-small",
        Layout::Margins(WidthMargins::Small),
        fl!("settings-width-small"),
    );
    let medium = layout(
        "margins-medium",
        Layout::Margins(WidthMargins::Medium),
        fl!("settings-width-medium"),
    );
    let wide = layout(
        "margins-wide",
        Layout::Margins(WidthMargins::Wide),
        fl!("settings-width-wide"),
    );
    let extra_wide = layout(
        "margins-extra-wide",
        Layout::Margins(WidthMargins::ExtraWide),
        fl!("settings-width-extra-wide"),
    );
    LAYOUT.with_borrow_mut(|items| *items = layouts);
    let margins = Submenu::with_items(
        fl!("settings-width-margins"),
        true,
        &[&edge, &small, &medium, &wide, &extra_wide],
    )?;
    let actual = item("actual-size", fl!("menu-actual-size"), &mut items);
    let fit = item("zoom-to-fit", fl!("reading-fit-page"), &mut items);
    let width = item("fit-width", fl!("menu-fit-width"), &mut items);
    let inspector = item("inspector", fl!("menu-inspector"), &mut items);
    let zoom_in = item("zoom-in", fl!("menu-zoom-in"), &mut items);
    let zoom_out = item("zoom-out", fl!("menu-zoom-out"), &mut items);
    let page_layout = Submenu::with_items(
        Panel::Layout.label(),
        true,
        &[
            &one_page,
            &two_pages,
            &separator(),
            &width,
            &fit,
            &actual,
            &separator(),
            &margins,
        ],
    )?;
    let mut choices = Vec::new();
    let mut check = |id: &'static str, label: String| {
        let action = ACTIONS.iter().find(|(key, _)| *key == id).unwrap().1;
        let entry = muda::CheckMenuItem::with_id(id, label, false, false, accelerator(action));
        choices.push((id, entry.clone()));
        entry
    };
    let larger_text = item("larger-text", fl!("reading-larger-text"), &mut items);
    let smaller_text = item("smaller-text", fl!("reading-smaller-text"), &mut items);
    let text_size = Submenu::with_items(
        fl!("reading-text-size"),
        true,
        &[&larger_text, &smaller_text, &actual],
    )?;
    let reading_width = Submenu::with_items(
        fl!("reading-width-label"),
        true,
        &[
            &check("width-focused", fl!("reading-width-focused")),
            &check("width-full", fl!("reading-width-full")),
        ],
    )?;
    let folder_bar = Submenu::new("Folder Bar", true);
    for &(id, action) in ACTIONS {
        if let Action::FolderBar(mode) = action {
            folder_bar.append(&check(id, mode.label().into()))?;
        }
    }
    let position = Submenu::new("Position", true);
    for &(id, action) in ACTIONS {
        if let Action::FolderEdge(edge) = action {
            position.append(&check(id, edge.label().into()))?;
        }
    }
    folder_bar.append_items(&[&PredefinedMenuItem::separator(), &position])?;
    // The switches under the file name's Folder Options, by the same names.
    folder_bar.append_items(&[
        &PredefinedMenuItem::separator(),
        &check("folder-sidebar", "Show Folder Sidebar".into()),
        &check("folder-checkmarks", "Show Checkmarks".into()),
        &check("folder-skip", "Skip Checked Files".into()),
    ])?;
    let cursor = check(
        "pointer-cursor",
        tool_label(fl!("reading-pointer-cursor"), Action::Pointer(false)),
    );
    let hand = check(
        "pointer-hand",
        tool_label(fl!("reading-pointer-hand"), Action::Pointer(true)),
    );
    let markdown_layout =
        Submenu::with_items(Panel::Layout.label(), true, &[&text_size, &reading_width])?;
    let image_fit = item("image-fit", fl!("menu-zoom-to-fit"), &mut items);
    let image_layout = Submenu::with_items(Panel::Display.label(), true, &[&image_fit, &actual])?;
    let backdrop = Submenu::new(Panel::Backdrop.label(), true);
    for (id, value) in [
        ("backdrop-warm", CanvasBackdrop::Warm),
        ("backdrop-light", CanvasBackdrop::Light),
        ("backdrop-dark", CanvasBackdrop::Dark),
        ("backdrop-check", CanvasBackdrop::Check),
    ] {
        backdrop.append(&check(id, value.label()))?;
    }
    let mut reading = Vec::new();
    let mut control_item = |control: Control| {
        let action = Action::Reading(control);
        let id = ACTIONS.iter().find(|(_, a)| *a == action).unwrap().0;
        let entry =
            muda::CheckMenuItem::with_id(id, control.label(), false, false, accelerator(action));
        reading.push((control, entry.clone()));
        entry
    };
    let speed = Submenu::new(SPEED_HEADING, true);
    for control in SPEEDS {
        speed.append(&control_item(control))?;
    }
    let modes = MODES.map(&mut control_item);
    let toggle_split = check("split-view", Panel::Split.label().into());
    let side = check("split-side", SIDE_BY_SIDE.into());
    let stack = check("split-stack", TOP_AND_BOTTOM.replace('&', "&&"));
    let link = check("link-scrolling", fl!("menu-link-scrolling"));
    let swap = item("swap-sides", SWAP_SIDES.into(), &mut items);
    let split = Submenu::with_items("Split View Options", true, &[&side, &stack])?;
    CHOICES.with_borrow_mut(|slot| *slot = choices);
    let locks = Submenu::new(Panel::Locks.label(), true);
    for &control in &LOCKS {
        locks.append(&control_item(control))?;
    }
    let rates = [
        Submenu::new("Left speed", true),
        Submenu::new("Right speed", true),
    ];
    for pane in [Pane::First, Pane::Second] {
        for (id, control) in rate_controls(pane) {
            let entry = muda::CheckMenuItem::with_id(id, control.label(), true, false, None);
            rates[pane as usize].append(&entry)?;
            reading.push((control, entry));
        }
    }
    READING.with_borrow_mut(|items| *items = reading);
    let view = Submenu::with_items(
        fl!("menu-view"),
        true,
        &[
            &item("hide-sidebar", fl!("menu-hide-sidebar"), &mut items),
            &item("thumbnails", fl!("menu-thumbnails"), &mut items),
            &item("contents", fl!("menu-contents"), &mut items),
            &item("notes", fl!("menu-notes"), &mut items),
            &item("bookmarks", fl!("menu-bookmarks"), &mut items),
            &folder_bar,
            &separator(),
            &zoom_in,
            &zoom_out,
            &page_layout,
            &paper,
            &separator(),
            &toggle_split,
            &split,
            &locks,
            &speed,
            &separator(),
            &inspector,
            &item("slideshow", fl!("menu-slideshow"), &mut items),
            &item("laser-pointer", fl!("laser-pointer"), &mut items),
            &PredefinedMenuItem::fullscreen(Some(&fl!("menu-full-screen"))),
            &separator(),
            &item(
                "customize-toolbar",
                fl!("menu-customize-toolbar"),
                &mut items,
            ),
        ],
    )?;
    let go = Submenu::with_items(
        fl!("menu-go"),
        true,
        &[
            &item("back", fl!("menu-back"), &mut items),
            &item("forward", fl!("menu-forward"), &mut items),
            &separator(),
            &item("first-page", fl!("menu-first-page"), &mut items),
            &item("previous-page", fl!("menu-previous-page"), &mut items),
            &item("next-page", fl!("menu-next-page"), &mut items),
            &item("last-page", fl!("menu-last-page"), &mut items),
            &item("go-to-page", fl!("menu-go-to-page"), &mut items),
            &separator(),
            &item("bookmark", fl!("menu-bookmark"), &mut items),
        ],
    )?;
    let left = item("rotate-left", fl!("menu-rotate-left"), &mut items);
    let right = item("rotate-right", fl!("menu-rotate-right"), &mut items);
    let crop = item("crop", fl!("menu-crop"), &mut items);
    let page_tools = Submenu::with_items(
        PAGE_TOOLS,
        true,
        &[
            &left,
            &right,
            &separator(),
            &item("insert-blank-page", fl!("pages-insert-blank"), &mut items),
            &item("insert-file", fl!("pages-insert-file"), &mut items),
            &item("copy-pages", "Copy Pages".into(), &mut items),
            &item("paste-pages", "Paste Pages".into(), &mut items),
            &item("select-pages", fl!("pages-select-all"), &mut items),
            &item("delete-pages", "Delete Pages".into(), &mut items),
            &separator(),
            &crop,
            &item("recognize-text", "Recognize Text".into(), &mut items),
            &item("redact", fl!("pages-apply-redactions"), &mut items),
        ],
    )?;
    let image_tools = Submenu::with_items(
        Panel::Tools.label(),
        true,
        &[
            &crop,
            &item("adjust-color", fl!("menu-adjust-color"), &mut items),
            &item("resize-image", fl!("reading-resize"), &mut items),
            &separator(),
            &left,
            &right,
            &item(
                "flip-horizontal",
                fl!("reading-flip-horizontal"),
                &mut items,
            ),
            &item("flip-vertical", fl!("reading-flip-vertical"), &mut items),
        ],
    )?;
    let markup = Submenu::new("Markup Tools", true);
    let mut entries: Vec<_> = crate::pdf::viewer::PdfViewer::markup_menu().collect();
    // Preserve native shortcuts assigned to individual shapes and other variants.
    for &(action, _) in shortcuts::NAMES {
        if let Action::Tool(tool) = action
            && accelerator(action).is_some()
            && !entries.iter().any(|(key, _)| *key == tool)
        {
            entries.push((tool, shortcuts::title(action).into()));
        }
    }
    let mut tool_keys = Vec::new();
    for (tool, title) in entries {
        let action = Action::Tool(tool);
        let name = shortcuts::NAMES
            .iter()
            .find(|(a, _)| *a == action)
            .unwrap()
            .1;
        // Mark for Redaction and Apply Redactions must never share a command.
        let entry = muda::CheckMenuItem::with_id(
            format!("markup-tool-{name}"),
            tool_label(title, action),
            false,
            false,
            accelerator(action),
        );
        markup.append(&entry)?;
        tool_keys.push((tool, entry));
    }
    let tools = Submenu::with_items(
        fl!("menu-tools"),
        true,
        &[
            &cursor,
            &hand,
            &separator(),
            &item("markup", fl!("menu-markup"), &mut items),
            &markup,
            &separator(),
            &page_tools,
        ],
    )?;
    TOOL_KEYS.with_borrow_mut(|keys| *keys = tool_keys);
    GROUPS.with_borrow_mut(|slot| {
        *slot = Some(FormatMenus {
            view: view.clone(),
            tools: tools.clone(),
            layouts: [page_layout, markdown_layout, image_layout],
            papers: [paper.clone(), paper, backdrop],
            split: SplitMenu {
                menu: split,
                visible: SplitChoices::default(),
                swap,
                link,
                modes,
                rates,
            },
            actions: [page_tools.clone(), page_tools, image_tools],
            zoom: [zoom_in, zoom_out],
            current: 0,
        })
    });
    let window = Submenu::with_items(
        fl!("menu-window"),
        true,
        &[
            &PredefinedMenuItem::minimize(Some(&fl!("menu-minimize"))),
            &PredefinedMenuItem::maximize(Some(&fl!("menu-zoom"))),
            &separator(),
            &item("previous-tab", fl!("menu-previous-tab"), &mut items),
            &item("next-tab", fl!("menu-next-tab"), &mut items),
            &item(
                "merge-all-windows",
                fl!("menu-merge-all-windows"),
                &mut items,
            ),
            &separator(),
            &PredefinedMenuItem::bring_all_to_front(Some(&fl!("menu-bring-all-to-front"))),
        ],
    )?;
    let help = Submenu::with_items(
        fl!("menu-help"),
        true,
        &[&item("tips", fl!("reading-tips"), &mut items)],
    )?;
    let menu = Menu::new();
    for submenu in [&app, &file, &edit, &view, &go, &tools, &window, &help] {
        menu.append(submenu)?;
    }
    add_key_only_tab_items(&window)?;
    CLOSE_ITEM.with_borrow_mut(|slot| *slot = Some(close));
    ITEMS.with_borrow_mut(|slot| *slot = items);
    Ok((menu, window, help))
}

const KEY_ONLY_PREFIX: &str = "Cove tab key ";

/// Tools ▸ Page Tools, matching `…` ▸ Page Tools; Image Tools while a
/// picture is in front, matching its `…` ▸ Image Tools.
pub const PAGE_TOOLS: &str = "Page Tools";

// Extra equivalents also run before a focused editor sees the keys.
fn add_key_only_tab_items(window: &Submenu) -> muda::Result<()> {
    for &(id, action) in ACTIONS.iter().filter(|(_, action)| action.switches_tabs()) {
        let skip = usize::from(!matches!(action, Action::SelectTab(_)));
        for (index, key) in shortcuts::bindings(action)
            .iter()
            .skip(skip)
            .filter_map(native_accelerator)
            .enumerate()
        {
            let item = MenuItem::with_id(
                format!("{id}:{index}"),
                format!("{KEY_ONLY_PREFIX}{id}:{index}"),
                true,
                Some(key),
            );
            window.append(&item)?;
        }
    }
    Ok(())
}

// muda gives the installed bar its own copy of each submenu. Hide the
// key-only entries on that copy while retaining their native equivalents.
fn configure_native_tab_items() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEventModifierFlags};
    use objc2_foundation::NSString;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(window) = NSApplication::sharedApplication(mtm)
        .mainMenu()
        .and_then(|menu| menu.itemWithTitle(&NSString::from_str(&crate::fl!("menu-window"))))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    for item in window.itemArray().iter() {
        // AppKit compares these keys against their shifted characters,
        // including the backtab character used for Shift-Tab.
        let modifiers = item.keyEquivalentModifierMask();
        if modifiers.contains(NSEventModifierFlags::Shift) {
            let shifted = match item.keyEquivalent().to_string().as_str() {
                "\t" => Some("\u{19}"),
                "[" => Some("{"),
                "]" => Some("}"),
                _ => None,
            };
            if let Some(key) = shifted {
                item.setKeyEquivalent(&NSString::from_str(key));
                item.setKeyEquivalentModifierMask(modifiers);
            }
        }
        if item.title().to_string().starts_with(KEY_ONLY_PREFIX) {
            item.setAllowsKeyEquivalentWhenHidden(true);
            item.setHidden(true);
        }
    }
}
