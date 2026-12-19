//! Contents sidebar and heading navigation.
use super::*;
use iced::widget::column;

impl MarkdownWindow {
    pub(crate) fn reading_page_width(&self, window: f32) -> f32 {
        if window >= OUTLINE_MIN && self.chrome.outline && self.headings().next().is_some() {
            window - OUTLINE_WIDTH
        } else {
            window
        }
    }

    /// The page with the contents list beside it, or over it in a narrow
    /// window. The list and the page keep their places in the widget tree
    /// whether or not it shows, so it can slide and the page move over.
    pub(crate) fn with_outline<'a>(
        &self,
        page: Element<'a, Message>,
        width: f32,
        panels: u8,
    ) -> Element<'a, Message> {
        use ui::fade::{Look, slot};
        let paper = self.paper;
        let list = self.outline_list(width);
        let wide = width >= OUTLINE_MIN;
        let over = !wide && list.is_some();
        let (beside, above) = if wide { (list, None) } else { (None, list) };
        let panels = panels | u8::from(beside.is_some());
        let page = row![
            slot(beside, Look::FROM_LEFT).settled(),
            ui::follow::follow(page, panels)
                .backdrop(move |theme| crate::paper_style(paper, theme))
        ]
        .height(Fill);
        let page = mouse_area(page);
        stack![
            if over {
                page.on_press(Message::Outline)
            } else {
                page
            },
            slot(above, Look::FROM_LEFT).settled()
        ]
        .into()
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
                    let indent = f32::from(level - 1) * 14. + 10.;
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
                    .padding(iced::Padding::default().left(indent).right(1))
                    .style(move |t, status| {
                        let mut style = bar::sidebar_row_style(t, status, false);
                        if active {
                            (style.background, style.border) = bar::picked_row(t);
                        }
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
            scrollable(entries)
                .direction(iced::widget::scrollable::Direction::Vertical(
                    reading_scroll::Kind::Sidebar.native(),
                ))
                .height(Fill)
                .style(|theme, status| {
                    let mut st = ui::style::scrollbar(theme, status);
                    reading_scroll::transparent(&mut st);
                    st
                }),
            reading_scroll::Kind::Sidebar,
        ))
        .width(OUTLINE_WIDTH)
        .height(Fill)
        .padding(10);
        Some(if width >= OUTLINE_MIN {
            sidebar.style(bar::paper).into()
        } else {
            sidebar.style(bar::menu_surface).into()
        })
    }
}
