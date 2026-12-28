//! Bookmark titles and the inline editor in the Bookmarks sidebar.
use super::*;
use crate::column;
use prev_pdf::text::TextLayout;

/// Independent navigation, one bookmark list and one pending title per page.
#[derive(Default)]
pub(super) struct Bookmarks {
    pub(super) rows: Vec<Bookmark>,
    /// The file could not be read, so `rows` says nothing about it yet.
    pub(super) unread: bool,
    /// Page numbers on disk must follow the write that commits the new order.
    pending_order: Option<u64>,
    /// At most one snapshot per distinct order actually sent for writing.
    writing: std::collections::BTreeMap<u64, Vec<Bookmark>>,
    pub(super) titles: std::collections::HashMap<usize, prev_pdf::worker::Ticket>,
}

impl PdfWindow {
    /// The bookmarks displayed by this view, in the current page order.
    pub fn bookmarks(&self) -> std::cell::Ref<'_, [Bookmark]> {
        std::cell::Ref::map(self.bookmarks.borrow(), |b| b.rows.as_slice())
    }

    /// Takes over what the file says about this document.
    pub(super) fn show_bookmarks(&self, store: &BookmarkStore, pages: usize) {
        let mut state = self.bookmarks.borrow_mut();
        state.unread = false;
        state.rows = store.get(&self.path).to_vec();
        state.rows.retain(|bookmark| bookmark.page < pages);
    }

    pub(super) fn bookmark_store(
        &mut self,
        path: &Path,
    ) -> Option<(Option<prev_store::StoreLock>, BookmarkStore)> {
        let (unread, pending) = {
            let state = self.bookmarks.borrow();
            (state.unread, state.pending_order.is_some())
        };
        if pending && !unread {
            let mut store = BookmarkStore::default();
            store.replace(&self.path, &self.bookmarks());
            return Some((None, store));
        }
        match prev_store::catalog_lock(path)
            .and_then(|lock| Ok((lock, BookmarkStore::read_for_update(path)?)))
        {
            Ok((lock, mut store)) => {
                if unread {
                    let pages = self.viewer().map_or(usize::MAX, PdfViewer::page_count);
                    self.show_bookmarks(&store, pages);
                }
                store.replace(&self.path, &self.bookmarks());
                Some((Some(lock), store))
            }
            Err(error) => {
                self.notice = Some(crate::fl!(
                    "pdf-bookmarks-save-failed",
                    error = error.to_string()
                ));
                None
            }
        }
    }

    pub(super) fn reorder_bookmarks(
        &mut self,
        entry: Option<crate::pdf::history::Entry>,
        new_of: &std::collections::HashMap<usize, usize>,
    ) {
        self.editing_bookmark = self
            .editing_bookmark
            .take()
            .and_then(|(old, title)| new_of.get(&old).map(|&new| (new, title)));
        let (Some(entry), Some(viewer)) = (entry, self.viewer()) else {
            return;
        };
        if self.bookmarks.borrow().unread
            && let Some(path) = bookmarks::default_path()
            && let Ok(store) = BookmarkStore::read_for_update(&path)
        {
            // Its page numbers are still the ones from before this change.
            self.show_bookmarks(&store, usize::MAX);
        }
        let mut state = self.bookmarks.borrow_mut();
        // What is still being read for a title goes with its page.
        state.titles = std::mem::take(&mut state.titles)
            .into_iter()
            .filter_map(|(old, request)| Some((*new_of.get(&old)?, request)))
            .collect();
        if state.unread {
            return;
        }
        viewer
            .edit
            .history
            .remap_bookmarks(entry, new_of, &mut state.rows);
        state.pending_order = Some(self.save_generation);
    }

    pub(super) fn remember_bookmark_order(&self) {
        let mut state = self.bookmarks.borrow_mut();
        if let Some(order) = state.pending_order {
            let rows = state.rows.clone();
            state.writing.insert(order, rows);
        }
    }

    pub(super) fn saved_bookmark_order(&mut self, generation: u64) {
        let rows = {
            let mut state = self.bookmarks.borrow_mut();
            let Some(order) = state.pending_order else {
                return;
            };
            if order <= generation {
                state.pending_order = None;
                state.writing.clear();
                state.rows.clone()
            } else {
                // An earlier write finished after another reorder. Only
                // commit the last order it actually covers.
                let Some((&saved, _)) = state.writing.range(..=generation).next_back() else {
                    return;
                };
                let rows = state.writing.remove(&saved).unwrap();
                state.writing.retain(|&key, _| key > saved);
                rows
            }
        };
        let Some(path) = bookmarks::default_path() else {
            return;
        };
        let result = prev_store::catalog_lock(&path).and_then(|_lock| {
            let mut store = BookmarkStore::read_for_update(&path)?;
            if store.get(&self.path) == rows {
                return Ok(());
            }
            store.replace(&self.path, &rows);
            store.save_to(&path)
        });
        if let Err(error) = result {
            self.notice = Some(crate::fl!(
                "pdf-bookmarks-save-failed",
                error = error.to_string()
            ));
        }
    }

    pub(super) fn toggle_bookmark(&mut self, page: usize) -> Task<Message> {
        let Some(store_path) = bookmarks::default_path() else {
            self.notice = Some(crate::fl!("pdf-bookmarks-no-home"));
            return Task::none();
        };
        self.toggle_bookmark_in(&store_path, page)
    }

    fn toggle_bookmark_in(&mut self, store_path: &Path, page: usize) -> Task<Message> {
        if self.viewer().is_none_or(|v| page >= v.page_count()) {
            return Task::none();
        }
        let unread = self.bookmarks.borrow().unread;
        let Some((_lock, mut store)) = self.bookmark_store(store_path) else {
            return Task::none();
        };
        if unread && self.bookmarks().iter().any(|b| b.page == page) {
            // Asked for while it was not shown: it is there already.
            self.notice = None;
            return Task::none();
        }
        self.bookmarks.borrow_mut().titles.remove(&page);
        if self
            .editing_bookmark
            .as_ref()
            .is_some_and(|(editing, _)| *editing == page)
        {
            self.editing_bookmark = None;
        }
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let adding = !store
            .get(&self.path)
            .iter()
            .any(|bookmark| bookmark.page == page);
        let title = adding
            .then(|| {
                outline_title(&viewer.info.outline, page)
                    .map(str::to_owned)
                    .or_else(|| viewer.texts.get(&page).map(|text| text_title(text)))
            })
            .flatten();
        let outline_pending = adding && !self.outline_loaded;
        let saved_title = if outline_pending {
            String::new()
        } else {
            title.clone().unwrap_or_default()
        };
        store.toggle(&self.path, page, saved_title);
        if !self.save_bookmarks(store_path, &store)
            || !adding
            || title.is_some() && !outline_pending
        {
            return Task::none();
        }
        self.ask_bookmark_title(page, title, outline_pending)
    }

    /// Asks again for every title still being read. Its page may have had
    /// another number when it was read.
    pub(super) fn ask_waiting_titles(&self) -> Task<Message> {
        let waiting: Vec<_> = self.bookmarks.borrow().titles.keys().copied().collect();
        Task::batch(
            waiting
                .into_iter()
                .map(|page| self.ask_bookmark_title(page, None, true)),
        )
    }

    /// Reads the title of the bookmark on `page`: its heading in the
    /// outline, when that is still to be asked for, then `title`, then the
    /// first words on the page.
    fn ask_bookmark_title(
        &self,
        page: usize,
        title: Option<String>,
        outline_pending: bool,
    ) -> Task<Message> {
        let Some(handle) = self.viewer().map(|viewer| viewer.handle.clone()) else {
            return Task::none();
        };
        let request = prev_pdf::worker::Ticket::new();
        self.bookmarks
            .borrow_mut()
            .titles
            .insert(page, request.clone());
        Task::perform(
            async move {
                if outline_pending
                    && let Ok(outline) = flatten(handle.outline().await)
                    && let Some(title) = outline_title(&outline, page)
                {
                    return title.to_owned();
                }
                if let Some(title) = title {
                    return title;
                }
                let Ok(display) = flatten(handle.display(page).await) else {
                    return String::new();
                };
                spawn(move || {
                    display
                        .text()
                        .map(|text| text_title(&text))
                        .unwrap_or_default()
                })
                .await
                .unwrap_or_default()
            },
            move |title| Message::BookmarkTitleLoaded(page, request.clone(), title),
        )
    }

    pub(super) fn bookmark_title_read(
        &mut self,
        page: usize,
        request: &prev_pdf::worker::Ticket,
        title: &str,
    ) -> Task<Message> {
        let awaited = |waiting: &prev_pdf::worker::Ticket| waiting.is(request);
        if !self
            .bookmarks
            .borrow()
            .titles
            .get(&page)
            .is_some_and(awaited)
        {
            return Task::none();
        }
        if self.viewer().is_some_and(PdfViewer::page_change_pending) {
            // It may already have been read under the numbers to come.
            return self.ask_bookmark_title(page, None, true);
        }
        self.bookmarks.borrow_mut().titles.remove(&page);
        self.rename_bookmark(page, title, true);
        Task::none()
    }

    pub(super) fn edit_bookmark(&mut self, page: usize) -> Task<Message> {
        let Some(bookmark) = self.bookmarks().iter().find(|b| b.page == page).cloned() else {
            return Task::none();
        };
        let Some(viewer) = self.viewer() else {
            return Task::none();
        };
        let title = if bookmark.title.is_empty() {
            page_title(&viewer.page_label(page))
        } else {
            bookmark.title.clone()
        };
        self.editing_bookmark = Some((page, title));
        self.search_focused = false;
        operation::focus(self.bookmark_input_id.clone())
            .chain(operation::select_all(self.bookmark_input_id.clone()))
    }

    pub(super) fn rename_bookmark(&mut self, page: usize, title: &str, automatic: bool) {
        let Some(store_path) = bookmarks::default_path() else {
            self.notice = Some(crate::fl!("pdf-bookmarks-no-home"));
            return;
        };
        self.rename_bookmark_in(&store_path, page, title, automatic);
    }

    fn rename_bookmark_in(&mut self, store_path: &Path, page: usize, title: &str, automatic: bool) {
        if automatic
            && (title.is_empty()
                || !self
                    .bookmarks()
                    .iter()
                    .any(|bookmark| bookmark.page == page && bookmark.title.is_empty()))
        {
            return;
        }
        let Some((_lock, mut store)) = self.bookmark_store(store_path) else {
            return;
        };
        if store.rename(&self.path, page, title) {
            self.save_bookmarks(store_path, &store);
        }
    }

    pub(super) fn save_bookmarks(&mut self, path: &Path, store: &BookmarkStore) -> bool {
        if self.bookmarks.borrow().pending_order.is_some() {
            self.bookmarks.borrow_mut().rows = store.get(&self.path).to_vec();
            return true;
        }
        match store.save_to(path) {
            Ok(()) => {
                self.bookmarks.borrow_mut().rows = store.get(&self.path).to_vec();
                self.notice = None;
                true
            }
            Err(error) => {
                self.notice = Some(crate::fl!(
                    "pdf-bookmarks-save-failed",
                    error = error.to_string()
                ));
                false
            }
        }
    }

    pub(super) fn bookmarks_view<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let bookmarks = self.bookmarks();
        let rows = bookmarks.iter().map(|bookmark| {
            let page = bookmark.page;
            let label = viewer.page_label(page);
            let default = page_title(&label);
            let distinct = distinct_title(&bookmark.title, &default, page);
            let editing = self
                .editing_bookmark
                .as_ref()
                .filter(|(editing, _)| *editing == page);
            let title: Element<'_, Message> = if let Some((_, draft)) = editing {
                text_input(&default, draft)
                    .id(self.bookmark_input_id.clone())
                    .size(13)
                    .width(Fill)
                    .padding([4, 6])
                    .on_input(Message::BookmarkTitleChanged)
                    .on_submit(Message::SaveBookmarkTitle)
                    .into()
            } else {
                iced::widget::text(distinct.unwrap_or(&default).to_owned())
                    .font(ui::font::TEXT)
                    .size(13)
                    .line_height(text::LineHeight::Absolute(iced::Pixels(18.)))
                    .shaping(text::Shaping::Advanced)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .width(Fill)
                    .into()
            };
            let badge = if distinct.is_some() {
                iced::widget::text(crate::fl!("pdf-bookmark-page-badge", page = label))
                    .size(11)
                    .wrapping(text::Wrapping::None)
                    .style(|theme| text::Style {
                        color: Some(ui::reading::paper_hint(theme)),
                    })
                    .into()
            } else {
                space().into()
            };
            let actions = sidebar_cards::Actions::default();
            let meta = sidebar_cards::meta(
                badge,
                actions.icon(
                    Icon::Edit,
                    crate::fl!("pdf-rename-bookmark"),
                    Message::RenameBookmark(page),
                    22.,
                ),
                actions.icon(
                    Icon::Close,
                    crate::fl!("pdf-remove-bookmark"),
                    Message::ToggleBookmark(page),
                    22.,
                ),
            );
            let current = page == viewer.current;
            let card = actions.card(
                row![
                    container(filled_bookmark()).padding(iced::Padding::default().top(1.)),
                    column![title, meta].width(Fill).spacing(2),
                ]
                .spacing(10),
                current,
                current || editing.is_some(),
                editing
                    .is_none()
                    .then_some(Message::Viewer(PdfMessage::GoTo { page, point: None })),
            );
            crate::pdf::context_macos::area(card, self.modifiers, ContextTarget::Bookmark(page))
        });
        let scroll = self.sidebar_scroll(
            component::scroll(column(rows).spacing(4).padding(12).width(Fill)).height(Fill),
        );
        if self.bookmarks().is_empty() {
            scroll
        } else {
            column![
                sidebar_clear::header(
                    crate::fl!("bookmarks-count", count = self.bookmarks().len()),
                    None,
                    self.bookmark_actions_button(viewer.current),
                ),
                scroll
            ]
            .into()
        }
    }
}

impl PdfWindow {
    /// The Bookmarks sidebar's "…" button and its Bookmark Actions menu, in
    /// the same place and style as the Notes sidebar's Markup Actions:
    /// bookmark (or un-bookmark) the page on screen, a divider, then
    /// "Delete All Bookmarks…", which asks first exactly as before.
    fn bookmark_actions_button(&self, current: usize) -> Element<'_, Message> {
        let bookmarked = self.bookmarks().iter().any(|b| b.page == current);
        let toggle = if bookmarked {
            crate::fl!("bookmark-actions-remove")
        } else {
            crate::fl!("bookmark-actions-add")
        };
        sidebar_clear::actions_button(
            crate::fl!("bookmark-actions"),
            self.bookmark_actions_open,
            Message::BookmarkActions,
            // Room for "Remove Bookmark from This Page" with even margins.
            240.,
            vec![(toggle, Some(Message::BookmarkThisPage))],
            (
                crate::fl!("bookmark-actions-delete-all"),
                Some(Message::ClearBookmarks),
            ),
        )
    }
}

pub(super) fn filled_bookmark<'a>() -> iced::widget::Text<'a> {
    ui::icon::filled(Icon::Bookmark, 15).style(|theme| text::Style {
        color: Some(ui::reading::accent(theme)),
    })
}

fn page_title(label: &str) -> String {
    crate::fl!("pdf-bookmark-page", page = label)
}

fn distinct_title<'a>(title: &'a str, default: &str, page: usize) -> Option<&'a str> {
    let title = title.trim();
    (!title.is_empty() && title != default && title != format!("Page {}", page + 1))
        .then_some(title)
}

// Use the most recent section and its deepest heading on a shared start page.
fn outline_title(items: &[OutlineItem], page: usize) -> Option<&str> {
    fn walk<'a>(
        items: &'a [OutlineItem],
        page: usize,
        depth: usize,
        best: &mut Option<((usize, usize), &'a str)>,
    ) {
        for item in items {
            if let Some(LinkTarget::Page { index, .. }) = item.target
                && index <= page
                && !item.title.trim().is_empty()
                && best.is_none_or(|(rank, _)| (index, depth) >= rank)
            {
                *best = Some(((index, depth), item.title.trim()));
            }
            walk(&item.children, page, depth + 1, best);
        }
    }
    let mut best = None;
    walk(items, page, 0, &mut best);
    best.map(|(_, title)| title)
}

fn text_title(text: &TextLayout) -> String {
    let line = text
        .lines
        .iter()
        .filter(|line| {
            line.chars
                .iter()
                .filter(|c| c.character.is_alphabetic())
                .take(3)
                .count()
                == 3
        })
        .min_by(|a, b| {
            a.bounds
                .y0
                .total_cmp(&b.bounds.y0)
                .then(a.bounds.x0.total_cmp(&b.bounds.x0))
        });
    let Some(line) = line else {
        return String::new();
    };
    let text: String = line.chars.iter().map(|c| c.character).collect();
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= 48 {
        return clean;
    }
    let limit = clean
        .char_indices()
        .nth(47)
        .map_or(clean.len(), |(index, _)| index);
    let mut prefix = &clean[..limit];
    if !clean[limit..].starts_with(' ') {
        prefix = prefix
            .rsplit_once(' ')
            .map_or(prefix, |(whole_words, _)| whole_words);
    }
    format!("{}…", prefix.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::geometry::Rect;
    use prev_pdf::text::{TextChar, TextLine};

    #[test]
    fn titles_use_reading_order_ignore_page_numbers_and_end_at_a_whole_word() {
        let line = |y, content: &str| {
            let bounds = Rect::new(10., y, 70., y + 10.);
            TextLine {
                bounds,
                chars: content
                    .chars()
                    .map(|character| TextChar {
                        character,
                        quad: bounds.into(),
                    })
                    .collect(),
            }
        };
        let text = TextLayout {
            lines: vec![
                line(72., "A weaker candidate later on the page"),
                line(10., "25 . . ."),
                line(
                    40.,
                    "Marine  surveys along the coast show the familiar tides",
                ),
            ],
        };
        let title = text_title(&text);
        assert_eq!(title, "Marine surveys along the coast show the…");
        assert!(title.chars().count() <= 48);
        assert_eq!(
            text_title(&TextLayout {
                lines: vec![line(1., "1 - 2")]
            }),
            ""
        );
    }

    #[test]
    fn titles_use_the_deepest_heading_on_the_latest_start_and_hide_old_page_titles() {
        let item = |index, title: &str, children| OutlineItem {
            target: Some(LinkTarget::Page { index, point: None }),
            title: title.to_owned(),
            children,
        };
        let outline = vec![
            item(2, " Coast ", vec![item(2, "  Tides ", vec![])]),
            item(5, "Estuary", vec![]),
        ];
        assert_eq!(outline_title(&outline, 1), None);
        assert_eq!(outline_title(&outline, 4), Some("Tides"));
        assert_eq!(outline_title(&outline, 5), Some("Estuary"));
        assert_eq!(distinct_title("", "Page 25", 24), None);
        assert_eq!(distinct_title("Page 25", "Page xxv", 24), None);
        assert_eq!(distinct_title("  Survey ", "Page 25", 24), Some("Survey"));
    }

    #[test]
    fn unreadable_bookmarks_file_is_not_overwritten_on_toggle_or_rename() {
        let dir = tempfile::tempdir().unwrap();
        let store_path = dir.path().join("bookmarks.toml");

        let (_pdf_dir, mut pdf) = super::super::tests::open_test_pdf();
        let _ = pdf.toggle_bookmark_in(&store_path, 0);
        assert_eq!(pdf.bookmarks().len(), 1);

        let corrupt = "[[document]\nbroken = ";
        std::fs::write(&store_path, corrupt).unwrap();

        pdf.rename_bookmark_in(&store_path, 0, "Custom", false);
        assert_eq!(std::fs::read_to_string(&store_path).unwrap(), corrupt);
        assert!(pdf.notice().is_some());

        pdf.notice = None;
        let _ = pdf.toggle_bookmark_in(&store_path, 0);
        assert_eq!(std::fs::read_to_string(&store_path).unwrap(), corrupt);
        assert!(pdf.notice().is_some());
    }
}
