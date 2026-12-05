//! Bookmark titles and the inline editor in the Bookmarks sidebar.
use super::*;
use prev_pdf::text::TextLayout;

impl PdfWindow {
    pub(super) fn toggle_bookmark(&mut self, page: usize) -> Task<Message> {
        let Some(store_path) = bookmarks::default_path() else {
            self.notice = Some(crate::fl!("pdf-bookmarks-no-home"));
            return Task::none();
        };
        let mut store = BookmarkStore::load_from(&store_path);
        self.pending_bookmark_titles.remove(&page);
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
        let handle = (adding && title.is_none()).then(|| viewer.handle.clone());
        let outline_pending = adding && !self.outline_loaded;
        let handle = if outline_pending {
            Some(viewer.handle.clone())
        } else {
            handle
        };
        let saved_title = if outline_pending {
            String::new()
        } else {
            title.clone().unwrap_or_default()
        };
        store.toggle(&self.path, page, saved_title);
        if !self.save_bookmarks(&store_path, &store) {
            return Task::none();
        }
        let Some(handle) = handle else {
            return Task::none();
        };
        self.bookmark_title_request += 1;
        let request = self.bookmark_title_request;
        self.pending_bookmark_titles.insert(page, request);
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
            move |title| Message::BookmarkTitleLoaded(page, request, title),
        )
    }

    pub(super) fn edit_bookmark(&mut self, page: usize) -> Task<Message> {
        let Some(bookmark) = self.bookmarks.iter().find(|b| b.page == page) else {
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
        let mut store = BookmarkStore::load_from(&store_path);
        if automatic
            && (title.is_empty()
                || !store
                    .get(&self.path)
                    .iter()
                    .any(|bookmark| bookmark.page == page && bookmark.title.is_empty()))
        {
            return;
        }
        if store.rename(&self.path, page, title) {
            self.save_bookmarks(&store_path, &store);
        }
    }

    fn save_bookmarks(&mut self, path: &Path, store: &BookmarkStore) -> bool {
        match store.save_to(path) {
            Ok(()) => {
                self.bookmarks = store.get(&self.path).to_vec();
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
        let rows = self.bookmarks.iter().map(|bookmark| {
            let page = bookmark.page;
            let label = viewer.page_label(page);
            let default = page_title(&label);
            let distinct = distinct_title(&bookmark.title, &default, page);
            let title: Element<'_, Message> = if let Some((_, draft)) = self
                .editing_bookmark
                .as_ref()
                .filter(|(editing, _)| *editing == page)
            {
                text_input(&default, draft)
                    .id(self.bookmark_input_id.clone())
                    .size(13)
                    .padding([4, 5])
                    .on_input(Message::BookmarkTitleChanged)
                    .on_submit(Message::SaveBookmarkTitle)
                    .into()
            } else {
                let display = distinct.unwrap_or(&default).to_owned();
                let title = iced::widget::responsive(move |size| {
                    container(
                        iced::widget::text(fit_title(&display, size.width))
                            .font(ui::font::TEXT)
                            .size(13)
                            .shaping(text::Shaping::Advanced)
                            .wrapping(text::Wrapping::None)
                            .style(|theme| text::Style {
                                color: Some(ui::reading::title(theme)),
                            }),
                    )
                    .center_y(Fill)
                    .into()
                })
                .width(Fill)
                .height(32);
                let mut face = row![title].align_y(Center).spacing(6);
                if distinct.is_some() {
                    face = face.push(
                        iced::widget::text(crate::fl!("pdf-bookmark-page-badge", page = label))
                            .size(11)
                            .wrapping(text::Wrapping::None)
                            .style(|theme| text::Style {
                                color: Some(ui::reading::paper_hint(theme)),
                            }),
                    );
                }
                ui::button::custom(Kind::Row, face)
                    .selected(page == viewer.current)
                    .width(Fill)
                    .height(32.)
                    .on_press(Message::Viewer(PdfMessage::GoTo { page, point: None }))
                    .into()
            };
            row![
                filled_bookmark(),
                title,
                component::tip(
                    ui::icon_button(Icon::Edit)
                        .size(button::Size::ExtraSmall)
                        .on_press(Message::RenameBookmark(page)),
                    crate::fl!("pdf-rename-bookmark")
                ),
                component::tip(
                    ui::icon_button(Icon::Close)
                        .size(button::Size::ExtraSmall)
                        .on_press(Message::ToggleBookmark(page)),
                    crate::fl!("pdf-remove-bookmark")
                ),
            ]
            .spacing(4)
            .align_y(Center)
            .into()
        });
        self.sidebar_scroll(
            component::scroll(column(rows).spacing(2).padding(12).width(Fill)).height(Fill),
        )
    }
}

pub(super) fn filled_bookmark<'a>() -> iced::widget::Text<'a> {
    ui::icon::filled(Icon::Bookmark, 15).style(|theme| text::Style {
        color: Some(ui::reading::accent(theme)),
    })
}

fn fit_title(title: &str, width: f32) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let measure = |text: &str| ui::font::measure(text, Type::BodySmall) * (13. / 12.);
    if measure(title) <= width {
        return title.to_owned();
    }
    let ends: Vec<_> = title.grapheme_indices(true).map(|(at, _)| at).collect();
    let count =
        ends.partition_point(|&at| measure(&format!("{}…", title[..at].trim_end())) <= width);
    if count == 0 {
        String::new()
    } else {
        format!("{}…", title[..ends[count - 1]].trim_end())
    }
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
}
