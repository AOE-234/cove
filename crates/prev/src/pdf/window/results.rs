//! Optional PDF Find results. The ordinary Find field owns the query and
//! the viewer owns the selected word. This panel stores only its reading place.
use super::*;
use crate::pdf::viewer::SearchState;
use crate::ui::reading as bar;
use iced::widget::{button, rich_text, span};

const HEADING: f32 = 30.;
const ROW: f32 = 76.;

pub(super) struct Results {
    pub previous: Option<Sidebar>,
    id: Id,
    offset: f32,
    height: f32,
    anchor: Option<(u64, usize, usize, f32)>,
}

impl Default for Results {
    fn default() -> Self {
        Self {
            previous: None,
            id: Id::unique(),
            offset: 0.,
            height: 0.,
            anchor: None,
        }
    }
}

impl Results {
    pub fn scrolled(&mut self, viewport: Viewport) {
        self.offset = viewport.absolute_offset().y;
        self.height = viewport.bounds().height;
    }
}

fn row_top(search: &SearchState, index: usize) -> f32 {
    let page = search.matches[index].0;
    let headings = search.groups.partition_point(|&p| p <= page);
    headings as f32 * HEADING + index as f32 * ROW
}

impl PdfWindow {
    pub(super) fn permanent_sidebar(&self) -> Option<Sidebar> {
        if self.sidebar == Some(Sidebar::Search) {
            self.results.previous
        } else {
            self.sidebar
        }
    }

    pub(super) fn close_results(&mut self) -> Task<Message> {
        if self.sidebar != Some(Sidebar::Search) {
            return Task::none();
        }
        self.handle(Message::ShowSidebar(self.results.previous))
    }

    pub(super) fn show_results(&mut self) -> Task<Message> {
        if !self.search_accepts_keys() {
            return Task::none();
        }
        let show = self.handle(Message::ShowSidebar(Some(Sidebar::Search)));
        let focus = if self
            .viewer()
            .is_some_and(|v| v.search.query.trim().is_empty())
        {
            self.shortcut(Action::Find).unwrap_or_default()
        } else {
            Task::none()
        };
        // A narrow Find popover would intercept the first row click.
        #[cfg(target_os = "macos")]
        let focus = if self.search_dropdown_shown()
            && self
                .viewer()
                .is_some_and(|v| !v.search.query.trim().is_empty())
        {
            self.search_dropdown(false)
        } else {
            focus
        };
        Task::batch([show, focus, self.follow_results(true)])
    }

    pub(super) fn follow_results(&mut self, opening: bool) -> Task<Message> {
        if self.sidebar != Some(Sidebar::Search) {
            return Task::none();
        }
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let search = &viewer.search;
        let list = &mut self.results;
        if search.matches.is_empty() {
            list.anchor = None;
            list.offset = 0.;
            return Task::none();
        }
        // The worker starts here, scans forward and then prepends earlier
        // pages. Keep the reader's group in place as those pages arrive.
        let i = search.current.unwrap_or_else(|| {
            let at = search
                .matches
                .partition_point(|(page, _)| *page < search.origin_page);
            if at == search.matches.len() {
                search.page_range(search.matches[at - 1].0).start
            } else {
                at
            }
        });
        let y = row_top(search, i);
        let page = search.matches[i].0;
        let in_page = i - search.page_range(page).start;
        let anchor = (search.generation, page, in_page, y);
        let old = list.anchor.replace(anchor);
        if !opening && old == Some(anchor) {
            return Task::none();
        }
        let height = if list.height > 0. {
            list.height
        } else {
            (viewer.view.height - 41.).max(ROW + HEADING)
        };
        let target = if opening || old.is_none_or(|a| a.0 != search.generation) {
            y - HEADING
        } else if let Some((_, previous_page, previous_word, previous_y)) = old
            && (previous_page, previous_word) == (page, in_page)
        {
            (list.offset + y - previous_y).max(0.)
        } else if y < list.offset || y + ROW > list.offset + height {
            (y - (height - ROW) / 2.).max(0.)
        } else {
            return Task::none();
        };
        list.offset = target;
        operation::scroll_to(
            list.id.clone(),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    pub(super) fn search_results<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let search = &viewer.search;
        let close = bar::hover(
            button(container(icon::icon(Icon::Close, 16)).center(24))
                .padding(0)
                .style(|t, status| bar::menu_row_style(t, status, false))
                .on_press(Message::CloseResults),
            "Close Results".to_owned(),
        );
        let title = row![
            text("Search Results").font(bar::name_font()).size(14),
            space().width(Fill),
            close
        ]
        .align_y(Center)
        .padding([8, 12]);
        let rule = container(space())
            .width(Fill)
            .height(1)
            .style(|t| container::Style::default().background(bar::hairline(t)));
        let mut panel = iced::widget::column![title, rule].width(Fill).height(Fill);
        if search.matches.is_empty() {
            let prompt = if search.query.trim().is_empty() {
                "Type in Find to see results."
            } else if search.finished && search.ocr_scanning.is_none() {
                "No matches"
            } else {
                "Searching…"
            };
            return panel
                .push(container(text(prompt).size(13)).padding(14))
                .into();
        }

        // Materialize only the viewport plus overscan. Headings and rows
        // keep their heights, so a scroll or keyboard jump never needs to
        // shape all the text in a book's results.
        let n = search.matches.len();
        let total = n as f32 * ROW + search.groups.len() as f32 * HEADING;
        let height = self.results.height.max(viewer.view.height).max(700.);
        let offset = self.results.offset.min((total - height).max(0.));
        let mut lo = 0;
        let mut hi = n;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if row_top(search, mid) + ROW < offset - height {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut rows = iced::widget::Column::new().width(Fill);
        let mut bottom = 0.;
        for i in lo..n {
            let (page, hit) = &search.matches[i];
            let top = row_top(search, i);
            let first = i == 0 || search.matches[i - 1].0 != *page;
            if i == lo {
                rows = rows.push(space().height(if first { top - HEADING } else { top }));
            }
            if first {
                let count = search.page_range(*page).len();
                let name = format!("Page {}", viewer.page_label(*page));
                let header = row![
                    text(name)
                        .size(12)
                        .font(bar::name_font())
                        .width(Fill)
                        .wrapping(text::Wrapping::None),
                    text(format!(
                        "{count} {}",
                        if count == 1 { "match" } else { "matches" }
                    ))
                    .size(11),
                ]
                .align_y(Center)
                .spacing(6);
                rows = rows.push(
                    container(header)
                        .height(HEADING)
                        .center_y(HEADING)
                        .padding([0, 9]),
                );
            }
            let snippet = &hit.snippet;
            let marked = if snippet.matched.is_empty() {
                &search.query
            } else {
                &snippet.matched
            };
            let marked = if let Some((end, _)) = marked.char_indices().nth(48) {
                span(format!("{}…", &marked[..end]))
            } else {
                span(marked.as_str())
            };
            let preview = rich_text([
                span::<(), _>(snippet.prefix.as_str()),
                marked.font(iced::Font {
                    weight: iced::font::Weight::Bold,
                    ..ui::font::TEXT
                }),
                span(snippet.suffix.as_str()),
            ])
            .size(12.5)
            .line_height(iced::Pixels(16.))
            .width(Fill)
            .wrapping(text::Wrapping::WordOrGlyph);
            // Reserve the scan label's line even for long pasted phrases.
            let mut body = iced::widget::Column::new().spacing(2).width(Fill);
            if hit.from_ocr {
                body = body.push(text("From scan").size(10.5).font(bar::name_font()));
            }
            let body = body.push(preview);
            let current = search.current == Some(i);
            let choose = Message::Viewer(PdfMessage::ChooseMatch {
                generation: search.generation,
                page: *page,
                hit: Box::new(hit.clone()),
            });
            let result = button(container(body).clip(true).center_y(ROW - 12.))
                .width(Fill)
                .height(ROW - 2.)
                .padding([5, 9])
                .style(move |t, status| {
                    let mut style = bar::menu_row_style(t, status, false);
                    style.text_color = bar::title(t);
                    if current {
                        style.background = Some(bar::selection_fill(t).into());
                        style.border = iced::border::rounded(8).width(1.).color(bar::active_ink(t));
                    }
                    style
                })
                .on_press(choose);
            let key = (search.generation, *page, hit.quads.first().copied());
            rows = rows.push(container(ui::bound::Bound::new(key, result)).height(ROW));
            bottom = top + ROW;
            if bottom > offset + 2. * height {
                break;
            }
        }
        rows = rows.push(space().height((total - bottom).max(0.)));
        let scroll =
            scrollable(container(rows).padding(iced::Padding::default().left(6).right(14)))
                .id(self.results.id.clone())
                .height(Fill)
                .width(Fill)
                .on_scroll(Message::ResultsScrolled);
        panel = panel.push(self.sidebar_scroll(scroll));
        panel.into()
    }
}
