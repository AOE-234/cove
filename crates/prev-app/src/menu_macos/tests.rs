use super::*;

/// D7: a press on the bar's Share button opens the menu just below the
/// 54-point bar, from the button's left edge, and leftwards from its
/// right edge when the window's right side is near, never outside the
/// window. A right-click menu's Share… still opens at the pointer.
#[test]
fn the_share_menu_opens_below_its_button_and_inside_the_window() {
    let bar = Some(54.);
    // Room to the right: from the button's left edge, below the bar.
    assert_eq!(
        share_menu_origin((400., 27.), 1200., 240., bar),
        (384., 54.)
    );
    // Near the right edge (the audit's case, 91 points past it): it
    // opens leftwards and ends at the button's right edge.
    let (x, y) = share_menu_origin((1150., 22.), 1200., 240., bar);
    assert_eq!((x, y), (1166. - 240., 54.));
    assert!(x + 240. <= 1200. - 8.);
    // A very narrow window keeps the menu off both sides where it can.
    let (x, _) = share_menu_origin((150., 27.), 300., 280., bar);
    assert_eq!(x, 8.);
    // A press below the bar (a context menu) opens at the pointer.
    assert_eq!(
        share_menu_origin((500., 300.), 1200., 240., bar),
        (500., 300.)
    );
    assert_eq!(
        share_menu_origin((500., 20.), 1200., 240., None),
        (500., 20.)
    );
}

#[test]
fn commands_moved_from_the_pdf_toolbar_keep_their_mac_menu_bindings() {
    for (identifier, command) in [
        ("open", Action::Open),
        ("settings", Action::Settings),
        ("close", Action::CloseWindow),
        ("save", Action::Save),
        ("rename", Action::Rename),
        ("reveal", Action::RevealInFinder),
        ("zoom-in", Action::ZoomIn),
        ("zoom-out", Action::ZoomOut),
        ("larger-text", Action::ZoomIn),
        ("smaller-text", Action::ZoomOut),
        ("actual-size", Action::ActualSize),
        ("find", Action::Find),
        ("show-all-results", Action::ShowAllResults),
        ("find-next", Action::FindNext),
        ("find-previous", Action::FindPrevious),
        ("go-to-page", Action::GoToPage),
        ("first-page", Action::FirstPage),
        ("last-page", Action::LastPage),
        (
            "margins-medium",
            Action::Layout(Layout::Margins(WidthMargins::Medium)),
        ),
        (
            "margins-extra-wide",
            Action::Layout(Layout::Margins(WidthMargins::ExtraWide)),
        ),
        ("customize-toolbar", Action::CustomizeToolbar),
        ("tips", Action::Tips),
    ] {
        assert!(ACTIONS.contains(&(identifier, command)), "{identifier}");
    }
}

#[test]
fn menu_state_disables_inapplicable_items_and_guards_settings() {
    assert!(ACTIONS.contains(&("reopen-closed-tab", Action::ReopenClosedTab)));
    let settings = MenuState {
        has_window: true,
        settings_open: true,
        reopen_closed: true,
        rotate: true,
        crop: true,
        ..Default::default()
    };
    assert!(settings.enabled_for("settings"));
    assert!(settings.enabled_for("quit"));
    assert!(settings.enabled_for("close"));
    assert!(!settings.enabled_for("rotate-right"));
    assert!(!settings.enabled_for("crop"));
    assert!(!settings.enabled_for("find"));
    assert!(!settings.enabled_for("reopen-closed-tab"));

    let single_tab = MenuState {
        has_window: true,
        multiple_tabs: false,
        ..Default::default()
    };
    assert!(single_tab.enabled_for("close"));
    assert!(!single_tab.enabled_for("close-whole-window"));
    assert!(!single_tab.enabled_for("next-tab"));
    assert!(!single_tab.enabled_for("reopen-closed-tab"));

    let no_windows = MenuState::default();
    assert!(no_windows.enabled_for("settings"));
    assert!(no_windows.enabled_for("new-tab"));
    assert!(no_windows.enabled_for("open"));
    assert!(!no_windows.enabled_for("close"));
    assert!(!no_windows.enabled_for("print"));

    let mut md_zoom = MenuState {
        has_window: true,
        zoom: true,
        markdown_width: Some(false),
        ..Default::default()
    };
    assert_eq!(menu_action("larger-text"), Some(Action::ZoomIn));
    assert_eq!(menu_action("smaller-text"), Some(Action::ZoomOut));
    assert!(md_zoom.enabled_for("larger-text"));
    assert!(md_zoom.enabled_for("smaller-text"));
    md_zoom.reading.locks.zoom = true;
    assert!(!md_zoom.enabled_for("larger-text"));
    assert!(!md_zoom.enabled_for("smaller-text"));
}

/// File ▸ Export… reads Export Image…
/// while a Markdown file or an SVG is in front, as their ⋯ menus say, and
/// Export… for a PDF or a photo. View ▸ Pages reads Filmstrip for pictures.
#[test]
fn file_export_and_view_pages_are_named_for_the_document_in_front() {
    let pdf = MenuState {
        has_window: true,
        export: true,
        ..Default::default()
    };
    assert_eq!(pdf.export_title(), "Export…");
    assert_eq!(pdf.thumbnails_title(), "Pages");
    let photo = MenuState {
        backdrop: Some(CanvasBackdrop::Warm),
        ..pdf
    };
    assert_eq!(photo.export_title(), "Export…");
    assert_eq!(photo.thumbnails_title(), "Filmstrip");
    let svg = MenuState {
        export_image: true,
        ..photo
    };
    assert_eq!(svg.export_title(), "Export Image…");
    let markdown = MenuState {
        export_image: true,
        markdown_width: Some(false),
        ..pdf
    };
    assert_eq!(markdown.export_title(), "Export Image…");
    // Nothing about when the command is available changes with its name.
    assert!(svg.enabled_for("export") && markdown.enabled_for("export"));
    assert!(!MenuState::default().enabled_for("export"));
}

#[test]
fn tools_follow_the_front_reader_and_keep_marking_separate_from_applying() {
    use shortcuts::ToolKey::*;
    let pdf = MenuState {
        zoom: true,
        markup: true,
        ..Default::default()
    };
    let photo = MenuState {
        backdrop: Some(CanvasBackdrop::Warm),
        ..pdf
    };
    for (name, tool, on_photo) in [
        ("pen", Pen, true),
        ("eraser", Eraser, true),
        ("highlight", Highlight, false),
        ("text-box", Text, true),
        ("shape", Shape, true),
        ("add-note", Note, false),
        ("signature", Signature, true),
        ("redact", Redact, false),
    ] {
        assert_eq!(
            menu_action(&format!("markup-tool-{name}")),
            Some(Action::Tool(tool))
        );
        assert!(pdf.tool_enabled(tool));
        assert_eq!(photo.tool_enabled(tool), on_photo);
        assert!(!MenuState::default().tool_enabled(tool));
    }
    assert!(!pdf.enabled_for("redact"));
    for (id, hand) in [("pointer-cursor", false), ("pointer-hand", true)] {
        assert_eq!(menu_action(id), Some(Action::Pointer(hand)));
        assert!(MenuState { hand, ..pdf }.checked(id));
        assert!(!MenuState::default().enabled_for(id));
    }
}

#[test]
fn folder_bar_choices_can_restore_a_hidden_bar() {
    let state = MenuState {
        folder_bar: Some(FolderMode::Off),
        has_window: true,
        ..Default::default()
    };
    for (id, mode) in [
        ("folder-always", FolderMode::Always),
        ("folder-auto", FolderMode::AutoHide),
        ("folder-off", FolderMode::Off),
    ] {
        assert_eq!(menu_action(id), Some(Action::FolderBar(mode)));
        assert!(state.enabled_for(id));
        assert_eq!(state.checked(id), mode == FolderMode::Off);
    }
}

/// View ▸ Folder Bar has Folder Options' switches; skipping
/// waits for checkmarks there as it does in Folder Options.
#[test]
fn folder_bar_menu_has_the_folder_options_switches() {
    let state = |checkmarks| MenuState {
        has_window: true,
        folder_switches: Some(FolderSwitches {
            sidebar: true,
            checkmarks,
            skip: true,
        }),
        ..Default::default()
    };
    for (id, action) in [
        ("folder-sidebar", Action::FolderSidebar),
        ("folder-checkmarks", Action::FolderCheckmarks),
        ("folder-skip", Action::FolderSkip),
    ] {
        assert_eq!(menu_action(id), Some(action));
        assert!(
            !MenuState::default().enabled_for(id),
            "{id} without a folder"
        );
        assert_eq!(state(false).enabled_for(id), id != "folder-skip");
        assert!(state(true).enabled_for(id) && state(true).checked(id));
    }
    assert!(!state(false).checked("folder-skip"));
}
