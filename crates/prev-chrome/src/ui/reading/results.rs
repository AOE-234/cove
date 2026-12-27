//! Virtualized Find sidebar shared by PDF and Markdown.
use super::{self as bar, reading_scroll};
use crate::ui::{self, Icon};
use iced::widget::{
    Id, button, container, operation, rich_text, row, scrollable, space, span, text,
};
use iced::{Center, Element, Fill, Task};
pub use prev_pdf::text::Snippet;

const FONT_SIZE: f32 = 12.5;
const LINE: f32 = 16.;
const PAD: f32 = 5.;
const GAP: f32 = 4.;
pub const ROW: f32 = 2. * (LINE + PAD) + GAP;

pub struct List {
    id: Id,
    offset: f32,
    height: f32,
    anchor: Option<(u64, usize, usize, f32)>,
}

impl Default for List {
    fn default() -> Self {
        Self {
            id: Id::unique(),
            offset: 0.,
            height: 0.,
            anchor: None,
        }
    }
}

impl List {
    pub fn scrolled(&mut self, viewport: scrollable::Viewport) {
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

pub struct Entry<'a, M, K> {
    pub heading: Option<(Element<'a, M>, f32)>,
    pub snippet: Snippet,
    pub from_ocr: bool,
    pub key: K,
    pub choose: M,
}

pub struct Panel<'a, M> {
    pub width: f32,
    pub height: f32,
    pub query: &'a str,
    pub searching: bool,
    pub count: usize,
    pub current: Option<usize>,
    pub close: M,
    pub scrolled: fn(scrollable::Viewport) -> M,
}

pub fn first_row(n: usize, top: impl Fn(usize) -> f32, y: f32) -> usize {
    let mut lo = 0;
    let mut hi = n;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if top(mid) + ROW <= y {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}

impl List {
    pub fn reset(&mut self) {
        self.anchor = None;
        self.offset = 0.;
    }

    /// Preserve the same word when earlier pages arrive in the background.
    pub fn follow<M: Send + 'static>(
        &mut self,
        opening: bool,
        anchor: (u64, usize, usize, f32),
        above: f32,
        viewport: f32,
    ) -> Task<M> {
        let (generation, page, in_page, y) = anchor;
        let old = self.anchor.replace(anchor);
        if !opening && old == Some(anchor) {
            return Task::none();
        }
        let height = if self.height > 0. {
            self.height
        } else {
            (viewport - 41.).max(ROW + above)
        };
        let target = if opening || old.is_none_or(|a| a.0 != generation) {
            (y - above).max(0.)
        } else if let Some((_, previous_page, previous_word, previous_y)) = old
            && (previous_page, previous_word) == (page, in_page)
        {
            (self.offset + y - previous_y).max(0.)
        } else if y < self.offset || y + ROW > self.offset + height {
            (y - (height - ROW) / 2.).max(0.)
        } else {
            return Task::none();
        };
        self.offset = target;
        operation::scroll_to(
            self.id.clone(),
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(target),
            },
        )
    }

    pub fn view<'a, M: Clone + 'a, K: Clone + PartialEq + 'static>(
        &self,
        spec: Panel<'a, M>,
        top_at: impl Fn(usize) -> f32,
        entry: impl Fn(usize) -> Entry<'a, M, K>,
    ) -> Element<'a, M> {
        let [top, right, bottom, _] = bar::PANEL_HEADER;
        let close = bar::hover(
            button(container(ui::icon(Icon::Close, 16)).center(bar::PANEL_BUTTON))
                .padding(0)
                .style(|t, status| bar::menu_row_style(t, status, false))
                .on_press(spec.close),
            "Close Results".to_owned(),
        );
        let title = row![
            bar::panel_title("Search Results"),
            space().width(Fill),
            close
        ]
        .align_y(Center)
        .padding(iced::Padding {
            top,
            right,
            bottom,
            // Where the words of the rows below start.
            left: 15.,
        });
        let rule = bar::rule();
        let mut panel = iced::widget::column![title, rule].width(Fill).height(Fill);
        if spec.count == 0 {
            let prompt = if spec.query.trim().is_empty() {
                "Type in Find to see results."
            } else if !spec.searching {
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
        let n = spec.count;
        let total = top_at(n - 1) + ROW;
        let height = self.height.max(spec.height).max(700.);
        let offset = self.offset.min((total - height).max(0.));
        let lo = first_row(n, &top_at, offset - height);
        let mut rows = iced::widget::Column::new().width(Fill);
        let mut bottom = 0.;
        for i in lo..n {
            let Entry {
                heading,
                snippet,
                from_ocr,
                key,
                choose,
            } = entry(i);
            let top = top_at(i);
            if i == lo {
                let before = heading.as_ref().map_or(0., |(_, h)| *h);
                rows = rows.push(space().height(top - before));
            }
            if let Some((header, _)) = heading {
                rows = rows.push(header);
            }
            let marked = if snippet.matched.is_empty() {
                spec.query
            } else {
                &snippet.matched
            };
            let marked = if let Some((end, _)) = marked.char_indices().nth(48) {
                span(format!("{}…", &marked[..end]))
            } else {
                span(marked.to_owned())
            };
            let badge = if from_ocr {
                ui::font::measure_at("From scan", 10.5, bar::name_font()) + 6.
            } else {
                0.
            };
            let room = (spec.width - 44. - badge).max(1.);
            let preview = rich_text([
                span::<(), _>(leading_context(&snippet.prefix, room).into_owned()),
                marked.font(iced::Font {
                    weight: iced::font::Weight::Bold,
                    ..ui::font::TEXT
                }),
                span(snippet.suffix),
            ])
            .size(FONT_SIZE)
            .line_height(iced::Pixels(LINE))
            .width(Fill)
            .wrapping(text::Wrapping::WordOrGlyph);
            // Keep both lines for the match. A scan label shares the row
            // horizontally and never changes the virtual scroll stride.
            let preview = container(preview).width(Fill).height(2. * LINE).clip(true);
            let mut body = row![preview].spacing(6).align_y(Center);
            if from_ocr {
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

            let current = spec.current == Some(i);
            let result = button(body)
                .width(Fill)
                .height(ROW - GAP)
                .padding([PAD, 9.])
                .style(move |t, status| {
                    let mut style = bar::menu_row_style(t, status, false);
                    style.text_color = bar::title(t);
                    if current {
                        (style.background, style.border) = bar::picked_row(t);
                    }
                    style
                })
                .on_press(choose);
            rows = rows.push(container(ui::bound::Bound::new(key, result)).height(ROW));
            bottom = top + ROW;
            if bottom > offset + 2. * height {
                break;
            }
        }
        rows = rows.push(space().height((total - bottom).max(0.)));

        let scroll = reading_scroll::scroll(
            container(rows).padding(iced::Padding::default().left(6).right(14)),
            reading_scroll::Kind::Sidebar,
        )
        .id(self.id.clone())
        .height(Fill)
        .width(Fill)
        .on_scroll(spec.scrolled);
        panel = panel.push(reading_scroll::decorate(
            scroll,
            reading_scroll::Kind::Sidebar,
        ));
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
