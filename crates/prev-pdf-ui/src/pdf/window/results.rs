//! PDF page and outline groups for the shared Find sidebar.
use super::*;
use crate::pdf::viewer::SearchState;
use crate::ui::reading::{
    self as bar,
    results::{Entry, List, Panel, ROW},
};
const HEADING: f32 = 20.;
const SECTION: f32 = 16.;
/// The panel's title row and the rule under it.
const TITLE: f32 = 41.;
pub(super) struct Results {
    pub previous: Option<Sidebar>,
    pub rail: Id,
    pub rail_y: f32,
    pub note_heights: std::cell::RefCell<note_rows::Heights>,
    pub list: List,
}
impl Default for Results {
    fn default() -> Self {
        Self {
            previous: None,
            rail: Id::unique(),
            rail_y: 0.,
            note_heights: Default::default(),
            list: List::default(),
        }
    }
}
fn row_top(search: &SearchState, index: usize) -> f32 {
    let page = search.matches[index].0;
    let headings = search.groups.partition_point(|&p| p <= page);
    headings as f32 * HEADING + index as f32 * ROW + search.section_row(index).0 as f32 * SECTION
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
        let focus = if self.search_drop_down_open()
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
        let list = &mut self.results.list;
        if search.matches.is_empty() {
            list.reset();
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

        let above = HEADING
            + if search.section_row(i).1.is_some() {
                SECTION
            } else {
                0.
            };
        list.follow(
            opening,
            (search.generation, page, in_page, y),
            above,
            viewer.view.height,
        )
    }

    pub(super) fn search_results<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let search = &viewer.search;

        let panel = self.results.list.view(
            Panel {
                width: self.sidebar_width.value,
                height: viewer.view.height,
                query: &search.query,
                searching: !search.finished || search.ocr_scanning.is_some(),
                count: search.matches.len(),
                current: search.current,
                close: Message::CloseResults,
                scrolled: Message::ResultsScrolled,
            },
            |i| row_top(search, i),
            |i| {
                let (page, hit) = &search.matches[i];
                let first = i == 0 || search.matches[i - 1].0 != *page;
                let section = search.section_row(i).1;
                let mut rows = iced::widget::Column::new().width(Fill);
                let before =
                    if first { HEADING } else { 0. } + if section.is_some() { SECTION } else { 0. };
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
                let choose = Message::Viewer(PdfMessage::ChooseMatch {
                    generation: search.generation,
                    page: *page,
                    hit: Box::new(hit.clone()),
                });

                Entry {
                    heading: (before > 0.).then(|| (rows.into(), before)),
                    snippet: hit.snippet.clone(),
                    from_ocr: hit.from_ocr,
                    key: (search.generation, *page, hit.quads.first().copied()),
                    choose,
                }
            },
        );
        match search.unread_warning() {
            // The panel itself would say there are no matches.
            Some(warning) if search.matches.is_empty() && search.ocr_scanning.is_none() => {
                iced::widget::column![
                    container(panel).height(TITLE).clip(true),
                    container(text(warning).size(13)).padding(14),
                ]
                .into()
            }
            _ => panel,
        }
    }
}

#[test]
fn section_transitions_and_virtual_offsets_follow_the_outline_revision() {
    use prev_pdf::{
        engine::LinkTarget,
        geometry::{Point, Rect},
        text::Hit,
    };
    let first_row = |search: &SearchState, y| {
        bar::results::first_row(search.matches.len(), |i| row_top(search, i), y)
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
