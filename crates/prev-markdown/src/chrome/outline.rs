//! Contents sidebar and heading navigation.
use super::*;
use iced::widget::column;

impl MarkdownWindow {
    pub(crate) fn reading_page_width(&self, window: f32) -> f32 {
        if window >= OUTLINE_MIN
            && (self.results.open
                || (!self.edit.active && self.chrome.outline && self.headings().next().is_some()))
        {
            window - OUTLINE_WIDTH
        } else {
            window
        }
    }

    /// Whether the search results or the contents list shows: beside the
    /// page, or over it in a narrow window.
    pub fn sidebar_shown(&self) -> bool {
        let contents = if self.chrome.narrow.get() {
            self.chrome.outline_overlay
        } else {
            self.chrome.outline
        };
        self.results_open() || (contents && !self.edit.active && self.has_headings())
    }

    /// The page with the contents list beside it, or over it in a narrow
    /// window. The list and the page keep their places in the widget tree
    /// whether or not it shows, so it can slide and the page move over.
    pub(crate) fn with_outline<'a>(
        &'a self,
        page: Element<'a, Message>,
        width: f32,
        panels: u8,
    ) -> Element<'a, Message> {
        use ui::fade::{Look, slot};
        let paper = self.paper;
        let list = if self.results.open {
            Some(self.search_results(width))
        } else if self.edit.active {
            None
        } else {
            self.outline_list(width)
        };
        let wide = width >= OUTLINE_MIN;
        let over = !wide && list.is_some();
        let (beside, above) = if wide { (list, None) } else { (None, list) };
        let panels = panels | u8::from(beside.is_some());
        let page = row![
            slot(beside, Look::FROM_LEFT).settled(),
            ui::follow::follow(page, panels)
                .from_top()
                .backdrop(move |theme| crate::paper_style(paper, theme))
        ]
        .height(Fill);
        let beside_list = mouse_area(bar::frame::full_layer());
        stack![
            page,
            if over {
                beside_list.on_press(Message::Outline)
            } else {
                beside_list
            },
            slot(above, Look::FROM_LEFT).settled()
        ]
        .into()
    }

    fn search_results(&self, width: f32) -> Element<'_, Message> {
        use bar::results::{Entry, Panel, ROW};
        let lines = self.results.lines.borrow();
        let generation = self.results.generation;
        let panel = self.results.list.view(
            Panel {
                width: OUTLINE_WIDTH,
                height: self.geometry.viewport,
                query: &self.query,
                searching: false,
                count: lines.len(),
                current: self.current,
                close: Message::CloseResults,
                scrolled: Message::ResultsScrolled,
            },
            |i| i as f32 * ROW,
            |i| Entry {
                heading: None,
                snippet: lines[i].snippet(),
                from_ocr: false,
                key: (generation, self.content_revision, i),
                choose: Message::ChooseResult(generation, i),
            },
        );
        if width >= OUTLINE_MIN {
            bar::frame::sidebar(panel, OUTLINE_WIDTH)
        } else {
            iced::widget::opaque(
                container(panel)
                    .width(OUTLINE_WIDTH)
                    .height(Fill)
                    .style(bar::menu_surface),
            )
        }
    }

    fn outline_list<'a>(&self, width: f32) -> Option<Element<'a, Message>> {
        if (width >= OUTLINE_MIN && !self.chrome.outline)
            || (width < OUTLINE_MIN && !self.chrome.outline_overlay)
        {
            return None;
        }
        let current = self.geometry.y + self.geometry.viewport * 0.25;
        let headings: Vec<_> = self.headings().collect();
        if headings.is_empty() {
            return None;
        }
        let selected = headings
            .iter()
            .rev()
            .find(|(i, _, _)| {
                self.geometry
                    .blocks
                    .get(*i)
                    .copied()
                    .flatten()
                    .is_some_and(|(top, _)| top <= current)
            })
            .or_else(|| headings.first())
            .map(|(i, _, _)| *i);
        let entries = column(headings.into_iter().map(|(i, level, label)| {
            container(iced::widget::lazy(
                (
                    i,
                    level,
                    label,
                    selected == Some(i),
                    ui::component::tooltips_suppressed(),
                ),
                move |(_, _, label, _, suppress)| -> Element<'static, Message> {
                    let label = label.clone();
                    let active = selected == Some(i);
                    let indent = f32::from(level - 1) * 14. + OUTLINE_ROW_PAD;
                    let font = if active {
                        bar::name_font()
                    } else {
                        ui::font::TEXT
                    };
                    let full = label;
                    let label = outline_label(&full, indent, font, OUTLINE_WIDTH);
                    let shortened = label != full;
                    let entry = button(
                        container(
                            text(label)
                                .size(13)
                                .font(font)
                                .wrapping(text::Wrapping::None),
                        )
                        .height(Fill)
                        .align_y(Center),
                    )
                    .on_press(Message::JumpTo(i))
                    .width(Fill)
                    .height(30)
                    .padding(iced::Padding::default().left(indent).right(OUTLINE_ROW_PAD))
                    .style(move |t, status| {
                        let mut style = bar::sidebar_row_style(t, status, active);
                        style.text_color = if active || level == 1 {
                            bar::title(t)
                        } else {
                            bar::ink(t)
                        };
                        style
                    });
                    // Like the file name in the reading bar, a shortened heading
                    // shows its full text on hover; one that fits needs no tip.
                    if shortened && !suppress {
                        bar::hover(entry, full)
                    } else {
                        entry.into()
                    }
                },
            ))
            .width(Fill)
            .height(30)
            .into()
        }));
        // The contents list is a sidebar: same 22-point zone and bar as the
        // PDF sidebar's (menus keep their own 9-point one).
        // The rows end OUTLINE_BAR_GUTTER before the list's edge, so the
        // widened scroll bar never covers the selected row's tint.
        let entries = entries.padding(iced::Padding::default().right(OUTLINE_BAR_GUTTER));
        let sidebar = container(reading_scroll::decorate(
            reading_scroll::scroll(entries, reading_scroll::Kind::Sidebar).height(Fill),
            reading_scroll::Kind::Sidebar,
        ))
        .height(Fill)
        .padding(10);
        Some(if width >= OUTLINE_MIN {
            // The divider takes its point from the gap beside the rows.
            let gap = 10. - bar::frame::SIDEBAR_DIVIDER;
            let sidebar = sidebar.padding(iced::Padding::new(10.).right(gap));
            bar::frame::sidebar(sidebar, OUTLINE_WIDTH)
        } else {
            // Its blank space is still the list, not the page under it.
            iced::widget::opaque(sidebar.width(OUTLINE_WIDTH).style(bar::menu_surface))
        })
    }
}
