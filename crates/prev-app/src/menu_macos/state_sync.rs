use super::*;

/// Show Folder Sidebar, Show Checkmarks and Skip Checked Files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderSwitches {
    pub sidebar: bool,
    pub checkmarks: bool,
    pub skip: bool,
}

/// Live Menu Bar availability derived from the active window and document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuState {
    pub has_window: bool,
    pub fullscreen: bool,
    pub folder_bar: Option<FolderMode>,
    pub folder_edge: Option<FolderEdge>,
    /// Folder Options' switches while a folder is open.
    pub folder_switches: Option<FolderSwitches>,
    pub folder_steps: [bool; 2],
    pub multiple_tabs: bool,
    pub reopen_closed: bool,
    /// Two Cove windows or more whose tabs could share one.
    pub merge_windows: bool,
    pub settings_open: bool,
    /// A choice such as Combine, Share customization or a permission prompt.
    pub dialog_open: bool,
    pub save: bool,
    pub rename: bool,
    pub reveal: bool,
    pub revert_to: bool,
    /// File > Move to Trash has a file to move: the open one, or files
    /// picked on the Start screen.
    pub trash: bool,
    pub export: bool,
    /// A Markdown file or an SVG is in front: its export saves a picture,
    /// so File ▸ Export… reads Export Image…, as its ⋯ menu does.
    pub export_image: bool,
    pub print: bool,
    pub edits: prev_chrome::undo::UndoState,
    pub find: bool,
    pub find_steps: bool,
    pub show_all_results: bool,
    pub hide_sidebar: bool,
    pub thumbnails: bool,
    pub contents: bool,
    pub notes: bool,
    pub bookmarks: bool,
    pub zoom: bool,
    pub peer_zoom: Option<bool>,
    pub reading: Reading,
    pub horizontal: bool,
    pub inspector: bool,
    pub slideshow: bool,
    pub laser_pointer: bool,
    pub split_view: bool,
    pub paper: Option<PaperMode>,
    /// Some while a PDF shows pages: whether two show side by side.
    pub two_pages: Option<bool>,
    /// Some while a PDF shows pages: the margin preference.
    pub margins: Option<WidthMargins>,
    /// A picture is in front, so Tools ▸ Page Tools reads Image Tools.
    pub backdrop: Option<CanvasBackdrop>,
    pub markdown_width: Option<bool>,
    pub formatting: bool,
    pub hand: bool,
    pub active_tool: Option<shortcuts::ToolKey>,
    pub split_active: Option<SplitOrientation>,
    pub linked: bool,
    pub markdown_linkable: bool,
    pub delete_pages: bool,
    /// How many pages Copy and Delete act on, for their names.
    pub target_pages: usize,
    pub paste_pages: bool,
    pub redact: bool,
    pub customize_toolbar: bool,
    pub history: bool,
    pub pages: bool,
    pub go_to_page: bool,
    pub bookmark: bool,
    pub bookmarked: bool,
    pub markup: bool,
    pub rotate: bool,
    pub flip: bool,
    pub crop: bool,
    pub insert_pages: bool,
    pub recognize_text: bool,
    pub adjust_color: bool,
    pub tips: bool,
}

impl MenuState {
    // In the Markdown editor the source and preview occupy fixed roles.
    pub(super) fn reading_split(self) -> bool {
        self.split_active.is_some()
            && (self.markdown_width.is_none()
                || self.markdown_linkable
                || self.reading.comparison.is_some())
    }

    fn format(self) -> usize {
        if self.backdrop.is_some() {
            2
        } else if self.markdown_width.is_some() {
            1
        } else {
            0
        }
    }

    /// File ▸ Export's name for the document in front.
    pub fn export_title(self) -> String {
        if self.export_image {
            crate::fl!("reading-export-image")
        } else {
            crate::fl!("menu-export")
        }
    }

    /// View's name for entering or leaving full screen.
    pub fn full_screen_title(self) -> String {
        if self.fullscreen {
            crate::fl!("menu-exit-full-screen")
        } else {
            crate::fl!("menu-full-screen")
        }
    }

    /// View's name for the pages sidebar: the filmstrip while a picture
    /// is in front, as its bar button says.
    pub fn thumbnails_title(self) -> String {
        if self.backdrop.is_some() {
            crate::fl!("reading-filmstrip")
        } else {
            crate::fl!("menu-thumbnails")
        }
    }

    pub(super) fn checked(self, id: &str) -> bool {
        match id {
            "folder-always" => self.folder_bar == Some(FolderMode::Always),
            "folder-auto" => self.folder_bar == Some(FolderMode::AutoHide),
            "folder-off" => self.folder_bar == Some(FolderMode::Off),
            "folder-bottom" => self.folder_edge == Some(FolderEdge::Bottom),
            "folder-top" => self.folder_edge == Some(FolderEdge::Top),
            "folder-left" => self.folder_edge == Some(FolderEdge::Left),
            "folder-right" => self.folder_edge == Some(FolderEdge::Right),
            "folder-sidebar" => self.folder_switches.is_some_and(|s| s.sidebar),
            "folder-checkmarks" => self.folder_switches.is_some_and(|s| s.checkmarks),
            "folder-skip" => self.folder_switches.is_some_and(|s| s.checkmarks && s.skip),
            "split-view" => self.split_active.is_some(),
            "split-side" => self.split_active == Some(SplitOrientation::Vertical),
            "split-stack" => self.split_active == Some(SplitOrientation::Horizontal),
            "link-scrolling" => self.linked,
            "width-focused" => self.markdown_width == Some(false),
            "width-full" => self.markdown_width == Some(true),
            "pointer-cursor" => self.zoom && !self.hand && self.active_tool.is_none(),
            "pointer-hand" => self.hand,
            "backdrop-warm" => self.backdrop == Some(CanvasBackdrop::Warm),
            "backdrop-light" => self.backdrop == Some(CanvasBackdrop::Light),
            "backdrop-dark" => self.backdrop == Some(CanvasBackdrop::Dark),
            "backdrop-check" => self.backdrop == Some(CanvasBackdrop::Check),
            _ => false,
        }
    }

    pub(super) fn tool_enabled(self, tool: shortcuts::ToolKey) -> bool {
        self.enabled_for("markup") && (self.backdrop.is_none() || tool.photo())
    }

    pub fn enabled_for(self, id: &str) -> bool {
        if self.dialog_open {
            return matches!(id, "quit" | "new-window" | "close");
        }
        if self.settings_open {
            return matches!(
                id,
                "settings" | "quit" | "new-window" | "open" | "close" | "close-whole-window"
            );
        }
        match id {
            "settings" | "quit" | "new-window" | "new-tab" | "open" | "open-folder"
            | "combine-files" | "start-screen" => true,
            "reopen-closed-tab" => self.reopen_closed,
            "close" => self.has_window,
            "close-whole-window" => self.has_window && self.multiple_tabs,
            "previous-tab" | "next-tab" => self.has_window && self.multiple_tabs,
            "merge-all-windows" => self.has_window && self.merge_windows,
            "save" => self.save,
            "rename" => self.rename,
            "reveal" => self.reveal,
            "revert-to" => self.revert_to,
            "move-to-trash" => self.trash,
            "export" => self.export,
            "export-flattened" | "export-clean" => self.export && self.two_pages.is_some(),
            "print" => self.print,
            "undo" => self.edits.undo.is_some(),
            "redo" => self.edits.redo.is_some(),
            "find" => self.find,
            "show-all-results" => self.show_all_results,
            "find-next" | "find-previous" => self.find_steps,
            "folder-always" | "folder-auto" | "folder-off" => self.folder_bar.is_some(),
            "folder-bottom" | "folder-top" | "folder-left" | "folder-right" => {
                self.folder_edge.is_some()
            }
            "folder-sidebar" | "folder-checkmarks" => self.folder_switches.is_some(),
            // As in Folder Options, skipping waits for checkmarks.
            "folder-skip" => self.folder_switches.is_some_and(|s| s.checkmarks),
            "hide-sidebar" => self.hide_sidebar,
            "thumbnails" => self.thumbnails,
            "contents" => self.contents,
            "notes" => self.notes,
            "bookmarks" => self.bookmarks,
            "zoom-in" | "zoom-out" | "larger-text" | "smaller-text" | "actual-size"
            | "image-fit" | "zoom-to-fit" | "fit-width" => self.peer_zoom.unwrap_or(self.zoom),
            "inspector" | "inspector:editing" => self.inspector,
            "slideshow" => self.slideshow,
            "laser-pointer" => self.laser_pointer,
            "split-view" => self.split_view,
            "paper-original" | "paper-night" | "paper-hearth" => self.paper.is_some(),
            "one-page" | "two-pages" => self.two_pages.is_some(),
            "margins-edge" | "margins-small" | "margins-medium" | "margins-wide"
            | "margins-extra-wide" => self.margins.is_some(),
            "link-scrolling" => self.reading_split(),
            "split-side" | "split-stack" => self.split_view,
            "swap-sides" => self.reading_split(),
            "width-focused" | "width-full" => self.markdown_width.is_some(),
            "pointer-hand" | "pointer-cursor" => self.zoom,
            "backdrop-warm" | "backdrop-dark" | "backdrop-light" | "backdrop-check" => {
                self.backdrop.is_some()
            }
            "copy-pages" | "select-pages" => self.insert_pages,
            "delete-pages" => self.delete_pages,
            "paste-pages" => self.paste_pages,
            "redact" => self.redact,
            "resize-image" => self.adjust_color,
            "flip-horizontal" | "flip-vertical" => self.flip,
            "equal-distance" | "match-page" => self.linked,
            "lock-horizontal" => self.zoom && self.horizontal,
            "scroll-slow" | "scroll-normal" | "scroll-fast" | "lock-zoom" | "lock-vertical" => {
                self.zoom
            }
            "customize-toolbar" => self.customize_toolbar,
            "back" | "forward" => self.history,
            "first-page" | "previous-page" | "next-page" | "last-page" => self.pages,
            "go-to-page" => self.go_to_page,
            "previous-file" => self.folder_steps[0],
            "next-file" => self.folder_steps[1],
            "bookmark" => self.bookmark,
            "markup" => self.markup,
            "rotate-left" | "rotate-right" => self.rotate,
            "crop" => self.crop,
            "insert-file" | "insert-blank-page" => self.insert_pages,
            "recognize-text" => self.recognize_text,
            "adjust-color" => self.adjust_color,
            "sharpen" => self.recognize_text || self.adjust_color,
            "tips" => self.tips,
            _ if id.starts_with("format-") => self.formatting,
            _ => self.has_window,
        }
    }
}

pub(super) fn set_close_whole_window_visible(visible: bool) {
    use objc2::MainThreadMarker;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(file) = native::file_menu(mtm) else {
        return;
    };
    // With one tab, Close has the same name and comes just before it.
    let title = crate::fl!("menu-close-whole-window");
    let items = file.itemArray();
    let same_title = |item: &objc2_app_kit::NSMenuItem| item.title().to_string() == title;
    if let Some(item) = items.iter().filter(|item| same_title(item)).last() {
        item.setHidden(!visible);
    }
}

pub fn set_close_tab_label(multiple: bool) {
    CLOSE_ITEM.with_borrow(|slot| {
        if let Some(item) = slot {
            let label = if multiple {
                crate::fl!("menu-close-tab")
            } else {
                crate::fl!("menu-close")
            };
            if item.text() != label {
                item.set_text(label);
            }
        }
    });
    set_close_whole_window_visible(multiple);
}

fn show(item: &muda::CheckMenuItem, enabled: bool, checked: bool) {
    if item.is_enabled() != enabled {
        item.set_enabled(enabled);
    }
    if item.is_checked() != checked {
        item.set_checked(checked);
    }
}

pub fn sync_menu_state(state: MenuState) {
    if LAST_MENU_STATE.replace(Some(state)) == Some(state) {
        return;
    }
    crate::recents_macos::set_open_enabled(state.enabled_for("open"));
    set_close_tab_label(state.multiple_tabs);
    FULL_SCREEN.with_borrow(|slot| {
        let title = state.full_screen_title();
        if let Some(item) = slot
            && item.text() != title
        {
            item.set_text(title);
        }
    });
    TOOL_KEYS.with_borrow(|items| {
        for (tool, item) in items {
            let enabled = state.tool_enabled(*tool);
            let checked = enabled && state.active_tool == Some(*tool);
            show(item, enabled, checked);
        }
    });
    LAYOUT.with_borrow(|items| {
        for (choice, item) in items {
            let chosen = match choice {
                Layout::OnePage => state.two_pages == Some(false),
                Layout::TwoPages => state.two_pages == Some(true),
                Layout::Margins(margins) => state.margins == Some(*margins),
            };
            // As with Paper: the chosen entry stays checked, not toggled off.
            let enabled = !chosen && state.enabled_for(item.id().as_ref());
            show(item, enabled, chosen);
        }
    });
    GROUPS.with_borrow_mut(|slot| {
        if let Some(groups) = slot
            && !state.settings_open
            && !state.dialog_open
            && let Err(error) = groups
                .select(state.format())
                .and_then(|()| groups.split.refresh(state))
                .and_then(|()| groups.give_italic_its_key(state.formatting))
        {
            eprintln!("Could not update the reading menus: {error}");
        }
    });
    CHOICES.with_borrow(|items| {
        for (id, item) in items {
            let enabled = state.enabled_for(id);
            let checked = state.checked(id);
            show(item, enabled, checked);
        }
    });
    READING.with_borrow(|items| {
        for (control, item) in items {
            let checked = state.reading.selected(*control);
            let enabled = state.enabled_for(item.id().as_ref())
                && !(checked
                    && matches!(
                        control,
                        Control::Speed(_) | Control::Link(_) | Control::PaneSpeed(..)
                    ))
                && (!matches!(control, Control::PaneSpeed(..)) || state.linked);
            show(item, enabled, checked);
        }
    });
    PAPER.with_borrow(|items| {
        for (mode, item) in items {
            let chosen = state.paper == Some(*mode);
            // CheckMenuItem toggles itself on click. Keep the chosen entry
            // checked even if the window state would otherwise be unchanged.
            let enabled = !chosen && state.enabled_for(item.id().as_ref());
            show(item, enabled, chosen);
        }
    });
    ITEMS.with_borrow(|items| {
        for (&id, item) in items {
            let title = match id {
                "undo" | "redo" => Some(state.edits.title(id == "redo")),
                "bookmark" if state.bookmarked => Some(crate::fl!("menu-remove-bookmark")),
                "bookmark" => Some(crate::fl!("menu-bookmark")),
                "copy-pages" => Some(crate::fl!("pages-copy", count = state.target_pages)),
                "delete-pages" => Some(crate::fl!("pages-delete", count = state.target_pages)),
                "export" => Some(state.export_title()),
                "thumbnails" => Some(state.thumbnails_title()),
                _ => None,
            };
            if let Some(title) = title
                && item.text() != title
            {
                item.set_text(title);
            }
            #[cfg(feature = "public-updates")]
            if id == "updates" {
                continue;
            }
            let enabled = state.enabled_for(id);
            if item.is_enabled() != enabled {
                item.set_enabled(enabled);
            }
        }
    });
}

/// Marks the macOS window matching `surface` as having unsaved edits so the
/// red close traffic light displays its native dirty dot.
pub fn set_document_edited(surface: usize, edited: bool) {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::NSApplication;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    for window in app.windows() {
        if let Some(view) = window.contentView()
            && Retained::as_ptr(&view) as usize == surface
        {
            if window.isDocumentEdited() != edited {
                window.setDocumentEdited(edited);
            }
            break;
        }
    }
}
