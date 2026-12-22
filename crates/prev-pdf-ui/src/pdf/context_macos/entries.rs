use super::*;

pub(super) fn page_entries(viewer: &PdfViewer, link: bool, copy_link: bool) -> (String, Clicked) {
    // Over a note or form field being edited, the menu leaves out what
    // acts on the page's selection, which is not the editor's.
    let editing = viewer.edit.text.is_some() || viewer.edit.typing_field();
    let area = !editing && viewer.edit.area.is_some();
    // Copy fetches missing pages. Look Up and Highlight need the complete selection.
    let missing = !editing
        && !area
        && viewer.selection().is_some_and(|s| {
            let (a, b) = (s.anchor.0, s.focus.0);
            (a.min(b)..=a.max(b)).any(|page| !viewer.texts.contains_key(&page))
        });
    let text = if missing || editing || area {
        None
    } else {
        viewer.selected_text()
    }
    .unwrap_or_default();
    let selection = if missing {
        SelectedText::UnloadedPages
    } else if text.trim().is_empty() {
        SelectedText::Empty
    } else {
        SelectedText::Ready
    };
    let clicked = Clicked {
        text: selection,
        link,
        copy_link,
        area,
        view: ViewState::of(viewer),
    };
    (text, clicked)
}

/// The menu for a right-click on a single word, which is selected first: the
/// word's own commands, then the page's, as for a dragged selection.
pub(super) fn word_entries(viewer: &PdfViewer, link: bool, copy_link: bool) -> (String, Clicked) {
    let text = viewer.selected_text().unwrap_or_default();
    if text.trim().is_empty() {
        return page_entries(viewer, link, copy_link);
    }
    let clicked = Clicked {
        text: SelectedText::Ready,
        link,
        copy_link,
        area: false,
        view: ViewState::of(viewer),
    };
    (text, clicked)
}

impl PageMenuActions {
    /// The menu for what was clicked, in short groups that grow more
    /// advanced further down: finding out more (Look Up, Search with
    /// Google, Ask, and for an area cropping to it) nearest the pointer,
    /// because the user reaches for these most; a figure's own commands; what was
    /// clicked, copied, with Paste beside Copy; marking up what was selected
    /// and adding a note or text where the pointer is; and the rarer page and
    /// document commands in two named submenus.
    pub(super) fn menu_entries(&self, clicked: Clicked) -> Vec<Entry> {
        use Command::*;
        use Entry::*;
        let add = !self.image_mode;
        let ready = !clicked.area && clicked.text == SelectedText::Ready;
        let copy = if clicked.area {
            Some(CopyArea)
        } else if clicked.text != SelectedText::Empty {
            Some(Copy)
        } else {
            None
        };
        let mut groups: Vec<Vec<Entry>> = Vec::new();
        // The most used commands go closest to the pointer: see
        // docs/decisions/0007-custom-context-menu-and-hover-aim.md.
        let mut find = context::lookup_search_ask_group(
            ready.then_some(Item(LookUp, true)),
            None,
            ready.then_some(Item(SearchWeb, true)),
            self.ask.is_some().then_some(Item(Ask, true)),
        );
        if clicked.area {
            find.push(Item(CropSelection, true));
        }
        groups.push(find);
        if let Some(image) = self.image {
            groups.push(image.items());
        }
        if let Some(copy) = copy {
            let mut clipboard = vec![Item(copy, true)];
            if add {
                clipboard.push(Item(Paste, self.paste));
            }
            groups.push(clipboard);
        }
        if clicked.link {
            let mut link = vec![Item(OpenLink, true)];
            if clicked.copy_link {
                link.push(Item(CopyLink, true));
            }
            groups.push(link);
        }
        // The markup strip is a group of its own, with a line under it as
        // well as over it.
        if ready {
            groups.push(vec![Markup]);
        }
        let mut mark = Vec::new();
        if add {
            mark.extend([Item(AddNote, true), Item(AddText, true)]);
            // With nothing clicked to copy, Paste adds to the page too.
            if copy.is_none() {
                mark.push(Item(Paste, self.paste));
            }
        }
        groups.push(mark);
        let mut more = Vec::new();
        if add {
            more.push(PageTools);
        }
        more.push(View(clicked.view));
        groups.push(more);
        context::grouped(groups, || Divider)
    }

    /// Page Tools: what changes the clicked page itself.
    pub(super) fn page_tools(&self) -> Vec<Entry> {
        use Command::*;
        use Entry::*;
        let mut items = vec![
            Item(
                if self.bookmarked {
                    RemoveBookmark
                } else {
                    Bookmark
                },
                true,
            ),
            Item(RotateLeft, true),
            Item(RotateRight, true),
        ];
        if self.ocr_active {
            if self.has_native_text {
                items.push(Item(UseNativeText, true));
            }
            items.push(Item(RerecognizeText, true));
        } else {
            items.push(Item(RecognizeText, true));
        }
        items
    }

    /// View, Share and Print: the view's size and history, then sending
    /// the document on.
    pub(super) fn view_share_print(&self, view: ViewState) -> Vec<Entry> {
        use Command::*;
        use Entry::*;
        context::view_share_print_submenu(
            vec![
                Item(ZoomIn, view.zoom_in),
                Item(ZoomOut, view.zoom_out),
                Item(ActualSize, view.actual_size),
                Item(ZoomFit, view.fit_page),
            ],
            vec![Item(Back, view.back), Item(Forward, view.forward)],
            Item(Share, self.share),
            Item(Print, self.print),
            || Divider,
        )
    }
}

pub(in crate::pdf) fn delete_entry(kind: &prev_pdf::annotation::Kind) -> MenuEntry {
    MenuEntry::item(
        MenuPick::DeleteNote,
        super::super::window::markup_ui::note_delete_label(kind),
    )
}

/// The note's color, chosen from swatches in the menu itself.
pub(in crate::pdf) fn note_color_entry(current: Option<prev_pdf::annotation::Rgb>) -> MenuEntry {
    MenuEntry::Colors {
        current: current.and_then(super::super::window::markup_ui::palette::note_index),
    }
}

pub(in crate::pdf) fn page_note_entries(
    annotation: &prev_pdf::annotation::Annotation,
    can_copy: bool,
) -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry::item(
        MenuPick::EditNote,
        crate::fl!("notes-edit"),
    )];
    if can_copy {
        entries.push(MenuEntry::item(
            MenuPick::CopyNote,
            crate::fl!("notes-copy"),
        ));
    }
    entries.extend([
        MenuEntry::Divider,
        note_color_entry(annotation.style.color),
        MenuEntry::Divider,
        MenuEntry::item(MenuPick::DeleteNote, crate::fl!("notes-delete-note")),
    ]);
    entries
}

pub(in crate::pdf) fn annotation_entries(kind: &prev_pdf::annotation::Kind) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    if let Some(label) = note_edit_label(kind) {
        entries.extend([
            MenuEntry::item(MenuPick::EditNote, label),
            MenuEntry::Divider,
        ]);
    } else if *kind == prev_pdf::annotation::Kind::Redact {
        entries.extend([
            MenuEntry::item(
                MenuPick::ApplyRedactions,
                crate::fl!("pages-apply-redactions"),
            ),
            MenuEntry::Divider,
        ]);
    }
    entries.push(delete_entry(kind));
    entries
}

pub(in crate::pdf) fn thumbnail_entries(
    bookmarked: bool,
    count: usize,
    can_delete: bool,
    paste_pages: Option<usize>,
) -> Vec<MenuEntry> {
    let page = |command: Command| MenuEntry::item(MenuPick::Page(command), command.label(""));
    // Copy beside Paste, then the page's everyday commands, then adding and
    // exporting pages, with Delete apart at the foot.
    let mut items = vec![MenuEntry::item(
        MenuPick::CopyPages,
        crate::fl!("pages-copy", count = count),
    )];
    if let Some(paste_count) = paste_pages {
        items.push(MenuEntry::item(
            MenuPick::PastePages,
            crate::fl!("pages-paste", count = paste_count),
        ));
    }
    items.extend([
        MenuEntry::Divider,
        // The bookmark toggles, as the page's own Add Bookmark does.
        MenuEntry::item(
            MenuPick::Page(Command::Bookmark),
            if bookmarked {
                Command::RemoveBookmark
            } else {
                Command::Bookmark
            }
            .label(""),
        ),
        page(Command::RotateLeft),
        page(Command::RotateRight),
        MenuEntry::Divider,
        MenuEntry::Submenu {
            icon: MenuPick::InsertBlank.icon(),
            label: crate::fl!("pages-insert-pages"),
            hint: String::new(),
            items: vec![
                MenuEntry::item(MenuPick::InsertBlank, crate::fl!("pages-insert-blank")),
                MenuEntry::item(MenuPick::InsertFile, crate::fl!("pages-insert-file")),
            ],
        },
        MenuEntry::item(MenuPick::ExportPages, crate::fl!("menu-export")),
        MenuEntry::Divider,
        MenuEntry::Item {
            id: MenuPick::DeletePages,
            label: crate::fl!("pdf-context-delete-pages", count = count),
            enabled: can_delete,
        },
    ]);
    without_ellipses(items)
}

/// Every row's name without a trailing "…" (see [`doc::without_ellipsis`]),
/// its submenu's included. A folder's name is the user's own and is kept.
pub(in crate::pdf) fn without_ellipses(entries: Vec<MenuEntry>) -> Vec<MenuEntry> {
    entries
        .into_iter()
        .map(|entry| match entry {
            MenuEntry::Item { id, label, enabled } => MenuEntry::Item {
                id,
                label: doc::without_ellipsis(&label),
                enabled,
            },
            MenuEntry::Submenu {
                icon,
                label,
                hint,
                items,
            } => MenuEntry::Submenu {
                icon,
                label: doc::without_ellipsis(&label),
                hint,
                items: without_ellipses(items),
            },
            MenuEntry::Tiles(tiles) => MenuEntry::Tiles(
                tiles
                    .into_iter()
                    .map(|c| Choice {
                        label: doc::without_ellipsis(&c.label),
                        ..c
                    })
                    .collect(),
            ),
            other => other,
        })
        .collect()
}

pub(super) fn context_items(
    entries: Vec<Entry>,
    text: &str,
    actions: &PageMenuActions,
) -> Vec<MenuEntry> {
    let label = |command: Command| {
        doc::without_ellipsis(&if command == Command::Ask {
            actions.ask.clone().unwrap_or_default()
        } else {
            command.label(text)
        })
    };
    let item = |entry: Entry| match entry {
        Entry::Divider => MenuEntry::Divider,
        Entry::Item(command, enabled) => MenuEntry::Item {
            id: MenuPick::Page(command),
            label: label(command),
            enabled,
        },
        // Built below; never inside a submenu.
        Entry::Markup | Entry::PageTools | Entry::View(_) => MenuEntry::Divider,
    };
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Markup => MenuEntry::Tiles(
                [
                    Command::Highlight,
                    Command::Underline,
                    Command::Strikethrough,
                ]
                .map(|c| Choice {
                    id: MenuPick::Page(c),
                    label: label(c),
                    enabled: true,
                })
                .into(),
            ),
            Entry::PageTools => MenuEntry::Submenu {
                icon: Icon::Stacks,
                label: crate::fl!("reading-page-tools"),
                hint: crate::fl!("pdf-bookmark-page", page = actions.page.as_str()),
                items: actions.page_tools().into_iter().map(item).collect(),
            },
            Entry::View(view) => MenuEntry::Submenu {
                icon: Icon::FitScreen,
                label: crate::fl!("reading-view-share-print"),
                hint: String::new(),
                items: actions
                    .view_share_print(view)
                    .into_iter()
                    .map(item)
                    .collect(),
            },
            other => item(other),
        })
        .collect()
}

impl Clicked {
    /// Keep the original layout even when turning the page clears a
    /// selection. Rebuild availability from the live view so returning
    /// to a visible page can enable its commands again.
    pub(in crate::pdf) fn rows(
        mut self,
        viewer: &PdfViewer,
        actions: &PageMenuActions,
        text: &str,
        visible: bool,
        original_click: bool,
    ) -> Vec<MenuEntry> {
        self.view = ViewState::of(viewer);
        let entries = actions.menu_entries(self);
        let mut rows = context_items(entries.clone(), text, actions);
        for (row, entry) in rows.iter_mut().zip(entries) {
            match (row, entry) {
                (MenuEntry::Submenu { items, .. }, Entry::PageTools) if !visible => {
                    for item in items {
                        if let MenuEntry::Item { enabled, .. } = item {
                            *enabled = false;
                        }
                    }
                }
                (MenuEntry::Item { enabled, .. }, _) => *enabled &= visible && original_click,
                (MenuEntry::Tiles(tiles), _) if !visible || !original_click => {
                    for tile in tiles {
                        tile.enabled = false;
                    }
                }
                _ => {}
            }
        }
        rows
    }
}

pub(in crate::pdf) fn page_menu(
    viewer: &PdfViewer,
    link: bool,
    copy_link: bool,
    word_only: bool,
) -> (String, Clicked) {
    if word_only {
        word_entries(viewer, link, copy_link)
    } else {
        page_entries(viewer, link, copy_link)
    }
}

pub(in crate::pdf) fn note_entries(
    label: &str,
    kind: &prev_pdf::annotation::Kind,
    can_copy: bool,
) -> Vec<MenuEntry> {
    let mut items = vec![MenuEntry::item(
        MenuPick::GoToNote,
        crate::fl!("reading-go-to-note-page", page = label),
    )];
    if let Some(label) = note_edit_label(kind) {
        items.push(MenuEntry::item(MenuPick::EditNote, label));
    }
    if can_copy {
        items.push(MenuEntry::item(MenuPick::CopyNote, crate::fl!("menu-copy")));
    }
    items
}

pub(in crate::pdf) fn bookmark_entries() -> [MenuEntry; 2] {
    [
        MenuEntry::item(
            MenuPick::RenameBookmark,
            crate::fl!("reading-rename-bookmark"),
        ),
        MenuEntry::item(
            MenuPick::DeleteBookmark,
            crate::fl!("reading-delete-bookmark"),
        ),
    ]
}

pub(in crate::pdf) fn folder_entries() -> [MenuEntry; 2] {
    [
        MenuEntry::item(MenuPick::RenameFolder, crate::fl!("notes-folder-rename")),
        MenuEntry::item(
            MenuPick::DeleteFolder,
            crate::fl!("notes-folder-delete-action"),
        ),
    ]
}

pub(in crate::pdf) fn toolbar_entries() -> [MenuEntry; 1] {
    [MenuEntry::item(
        MenuPick::CustomizeToolbar,
        crate::fl!("toolbar-customize"),
    )]
}
