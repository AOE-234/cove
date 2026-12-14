//! Optional PDF Find results. The ordinary Find field owns the query and
//! the viewer owns the selected word. This panel stores only its reading place.
use super::*;
use crate::pdf::viewer::SearchState;
use crate::ui::reading as bar;
use iced::widget::{button, rich_text, span};

const HEADING: f32 = 20.;
const SECTION: f32 = 16.;
const FONT_SIZE: f32 = 12.5;
const LINE: f32 = 16.;
const PAD: f32 = 5.;
const GAP: f32 = 4.;
const ROW: f32 = 2. * (LINE + PAD) + GAP;

pub(super) struct Results {
    pub previous: Option<Sidebar>,
    pub rail: Id,
    pub rail_y: f32,
    id: Id,
    offset: f32,
    height: f32,
    anchor: Option<(u64, usize, usize, f32)>,
}

impl Default for Results {
    fn default() -> Self {
        Self {
            previous: None,
            rail: Id::unique(),
            rail_y: 0.,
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

// A match at the end of a paragraph can have up to 55 characters of
// preceding context. Leave the second line free for the bold match, even
// beside the scan badge. Keep the nearest words and whole graphemes.
fn leading_context(prefix: &str, room: f32) -> std::borrow::Cow<'_, str> {
    use unicode_segmentation::UnicodeSegmentation;
    let width = |s: &str| ui::font::measure_at(s, FONT_SIZE, ui::font::TEXT);
    if width(prefix) <= room {
        return prefix.into();
    }
    let room = room - width("…");
    let starts: Vec<_> = prefix.grapheme_indices(true).map(|(at, _)| at).collect();
    let index = starts.partition_point(|&at| width(&prefix[at..]) > room);
    let Some(&at) = starts.get(index) else {
        return "…".into();
    };
    let tail = &prefix[at..];
    let words = tail.split_once(' ').map_or(
        tail,
        |(_, rest)| {
            if rest.trim().is_empty() { tail } else { rest }
        },
    );
    format!("…{words}").into()
}

fn row_top(search: &SearchState, index: usize) -> f32 {
    let page = search.matches[index].0;
    let headings = search.groups.partition_point(|&p| p <= page);
    headings as f32 * HEADING + index as f32 * ROW + search.section_row(index).0 as f32 * SECTION
}

fn first_row(search: &SearchState, y: f32) -> usize {
    let mut lo = 0;
    let mut hi = search.matches.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        if row_top(search, mid) + ROW <= y {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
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
            (y - HEADING
                - if search.section_row(i).1.is_some() {
                    SECTION
                } else {
                    0.
                })
            .max(0.)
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
        let total = row_top(search, n - 1) + ROW;
        let height = self.results.height.max(viewer.view.height).max(700.);
        let offset = self.results.offset.min((total - height).max(0.));
        let lo = first_row(search, offset - height);
        let mut rows = iced::widget::Column::new().width(Fill);
        let mut bottom = 0.;
        for i in lo..n {
            let (page, hit) = &search.matches[i];
            let top = row_top(search, i);
            let first = i == 0 || search.matches[i - 1].0 != *page;
            let section = search.section_row(i).1;
            if i == lo {
                let before =
                    if first { HEADING } else { 0. } + if section.is_some() { SECTION } else { 0. };
                rows = rows.push(space().height(top - before));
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
            if let Some(title) = section {
                let (label, clipped) =
                    contents::fit(title, (self.sidebar_width.value - 44.).max(1.), 12., false);
                let line = container(
                    text(label)
                        .font(ui::Type::LabelLarge.font(false))
                        .size(12)
                        .style(|theme| text::Style {
                            color: Some(bar::paper_hint(theme)),
                        })
                        .wrapping(text::Wrapping::None),
                )
                .padding([0, 9])
                .width(Fill)
                .center_y(SECTION)
                .clip(true);
                let line: Element<'_, Message> = if clipped {
                    bar::hover(line, title)
                } else {
                    line.into()
                };
                rows = rows.push(line);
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
            let badge = if hit.from_ocr {
                ui::font::measure_at("From scan", 10.5, bar::name_font()) + 6.
            } else {
                0.
            };
            let room = (self.sidebar_width.value - 44. - badge).max(1.);
            let preview = rich_text([
                span::<(), _>(leading_context(&snippet.prefix, room)),
                marked.font(iced::Font {
                    weight: iced::font::Weight::Bold,
                    ..ui::font::TEXT
                }),
                span(snippet.suffix.as_str()),
            ])
            .size(FONT_SIZE)
            .line_height(iced::Pixels(LINE))
            .width(Fill)
            .wrapping(text::Wrapping::WordOrGlyph);
            // Keep both lines for the match. A scan label shares the row
            // horizontally and never changes the virtual scroll stride.
            let preview = container(preview).width(Fill).height(2. * LINE).clip(true);
            let mut body = row![preview].spacing(6).align_y(Center);
            if hit.from_ocr {
                body = body.push(
                    text("From scan")
                        .size(10.5)
                        .wrapping(text::Wrapping::None)
                        .font(bar::name_font())
                        .style(|theme| text::Style {
                            color: Some(bar::paper_hint(theme)),
                        }),
                );
            }
            let current = search.current == Some(i);
            let choose = Message::Viewer(PdfMessage::ChooseMatch {
                generation: search.generation,
                page: *page,
                hit: Box::new(hit.clone()),
            });
            let result = button(body)
                .width(Fill)
                .height(ROW - GAP)
                .padding([PAD, 9.])
                .style(move |t, status| {
                    let mut style = bar::menu_row_style(t, status, false);
                    style.text_color = bar::title(t);
                    if current {
                        style.background = Some(bar::selection_fill(t).into());
                        style.border = iced::border::rounded(8)
                            .width(1.)
                            .color(bar::active_ink(t).scale_alpha(0.5));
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

#[test]
fn long_context_leaves_room_for_the_hit_beside_a_scan_label() {
    let prefix = "A long paragraph ending with the nearest words ";
    let room = ui::font::measure_at("…the nearest words ", FONT_SIZE, ui::font::TEXT);
    let shown = leading_context(prefix, room);
    assert!(shown.starts_with('…') && shown.ends_with("words "));
    assert!(ui::font::measure_at(&shown, FONT_SIZE, ui::font::TEXT) <= room + 0.1);
    assert_eq!(leading_context("short ", room), "short ");
}

#[test]
fn section_transitions_and_virtual_offsets_follow_the_outline_revision() {
    use prev_pdf::{
        engine::LinkTarget,
        geometry::{Point, Rect},
        text::Hit,
    };
    let mut search = SearchState::default();
    search.groups.extend([0, 1]);
    for (page, y) in [(0, 8.), (0, 30.), (0, 45.), (0, 120.), (1, 20.)] {
        search
            .matches
            .push_back((page, Hit::from(Rect::new(1., y, 10., y + 2.))));
    }
    let item = |name: &str, y| OutlineItem {
        title: name.into(),
        target: Some(LinkTarget::Page {
            index: 0,
            point: Some(Point::new(0., y)),
        }),
        children: vec![],
    };
    assert_eq!(row_top(&search, 4), 2. * HEADING + 4. * ROW);
    let mut parent = item("Parent", 30.);
    parent.children.push(item("Nested", 30.));
    search.replace_outline(&[
        item("Later", 100.),
        OutlineItem {
            title: "External".into(),
            target: Some(LinkTarget::Uri("https://example.org".into())),
            children: vec![parent],
        },
    ]);
    assert_eq!(search.section_row(0), (0, None));
    assert_eq!(search.section_row(1), (1, Some("Nested")));
    assert_eq!(search.section_row(2), (1, None));
    assert_eq!(search.section_row(3), (2, Some("Later")));
    assert_eq!(search.section_row(4), (3, Some("Later")));
    assert_eq!(row_top(&search, 4), 2. * HEADING + 4. * ROW + 3. * SECTION);
    for i in 0..5 {
        assert_eq!(first_row(&search, row_top(&search, i)), i);
        let end = row_top(&search, i) + ROW;
        assert_eq!(first_row(&search, end - 0.5), i);
        assert_eq!(first_row(&search, end), i + 1);
        assert_eq!(first_row(&search, end + 0.5), i + 1);
    }
    search.replace_outline(&[]);
    assert_eq!(search.section_row(4), (0, None));
}
