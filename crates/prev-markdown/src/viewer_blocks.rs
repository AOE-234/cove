//! Draw Markdown blocks, links, diagrams and equations.
use super::*;
use iced::widget::column;

/// The number of the first text in the block at `index`. Each block's texts
/// are counted from there, so that they stay in step with their block.
pub(super) fn first_text(index: usize) -> usize {
    index << 20
}

/// `message` from the text numbered `block`, which may have had another
/// number when it was laid out.
fn from_text(message: Message, block: usize) -> Message {
    match message {
        Message::LinkHovered(_, link) => Message::LinkHovered(block, link),
        Message::RightClickWord { offset, plain, .. } => Message::RightClickWord {
            block,
            offset,
            plain,
        },
        Message::TextSelected(Some(selection)) => {
            Message::TextSelected(Some(chrome::Selection { block, ..selection }))
        }
        message => message,
    }
}

const PROSE_LINE: text::LineHeight = text::LineHeight::Relative(1.6);

impl MarkdownWindow {
    /// The rendered document, with the matches of `query` marked.
    pub(super) fn rendered<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a Cell<usize>,
        width: f32,
    ) -> Element<'a, Message> {
        self.rendered_with(theme, query, found, width, None)
    }

    pub(super) fn rendered_with<'a>(
        &'a self,
        theme: &Theme,
        query: &'a str,
        found: &'a Cell<usize>,
        width: f32,
        extra_rich: Option<&'a HashMap<rich::RichKey, rich::RichOutput>>,
    ) -> Element<'a, Message> {
        let scheme = ui::Scheme::of(theme);
        let interactive = std::ptr::eq(found, &self.found);
        // Matches are numbered in the source there, not as on the page.
        let beside = interactive && self.search_source();
        let mut viewer = Viewer {
            images: &self.images,
            rich: &self.rich,
            extra_rich,
            rich_show_source: &self.rich_show_source,
            finder: find::Finder::new(
                query,
                self.current.filter(|_| !beside),
                found,
                find::Look::new(
                    theme,
                    bar::find_marks::focus(
                        self.focused_at,
                        std::time::Instant::now(),
                        crate::ui::motion::reduced(),
                    ),
                ),
            )
            .indexed((query.trim() == self.query.trim()).then_some(&self.matches))
            .in_pane(
                if interactive {
                    self.scroll_id.clone()
                } else {
                    self.split_scroll_id.clone()
                },
                (interactive && self.results.open && !self.search_source())
                    .then_some(&self.results.lines),
            ),
            highlights: &self.highlights,
            dark: scheme.dark,
            font_size: self.font_size,
            zoom: self.zoom(),
            foreground: reading_text(theme),
            quote_ink: bar::ink(theme),
            title: bar::title(theme),
            table_width: width,
            table_header: false,
            code_hover: interactive.then_some(self.chrome.hover_code).flatten(),
            copied: interactive && self.chrome.copied_code,
            code_index: std::rc::Rc::new(Cell::new(0)),
            text_index: std::rc::Rc::new(Cell::new(0)),
            text_hashes: &self.text_hashes,
            selected: interactive
                .then_some(self.chrome.selection.as_ref())
                .flatten(),
            hovered_link: interactive
                .then_some(self.chrome.hovered_link.as_ref())
                .flatten(),
            selection_fill: bar::selection_fill(theme),
            interactive,
            tasks: (interactive && self.edit.active).then(Default::default),
            bars: (self.laser.active && extra_rich.is_none()).then(|| self.laser.inside.clone()),
        };
        let preferences = settings(theme, f32::from(self.font_size));
        if interactive {
            let blocks = column(self.items.iter().zip(&self.blocks).enumerate().map(
                |(i, (item, id))| {
                    viewer.text_index.set(first_text(i));
                    if let Some(at) = self.results.beside.as_ref().filter(|_| beside) {
                        if i == at.blocks.start {
                            viewer.finder.current_from_here(at.nth);
                        } else if i == at.blocks.end {
                            viewer.finder.current_from_here(None);
                        }
                    }
                    let block = markdown::item(&viewer, preferences, item, i);
                    container(block).id(id.clone()).width(Fill).into()
                },
            ))
            .spacing(preferences.spacing.0);
            paired_blocks::paired(blocks, self.block_keys.clone())
        } else {
            markdown::view_with(&self.items, preferences, &viewer)
        }
    }
}

/// The hash of each text block's formatted words. The document hands out the
/// same words until it is read or styled again, so a book is not hashed anew
/// for every frame.
#[derive(Default)]
pub(super) struct TextHashes(RefCell<HashMap<usize, (Spans, u64)>>);

type Spans = Arc<[text::Span<'static, markdown::Uri>]>;

impl TextHashes {
    fn of(&self, block: usize, spans: &Spans) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut known = self.0.borrow_mut();
        if let Some((held, hash)) = known.get(&block)
            && Arc::ptr_eq(held, spans)
        {
            return *hash;
        }
        // Includes the destination of a link whose label stayed the same.
        // Edits elsewhere don't invalidate it.
        let mut hash = DefaultHasher::new();
        for span in spans.iter() {
            (
                &span.text,
                &span.link,
                span.font,
                span.size.map(|n| n.0.to_bits()),
                span.color.map(|c| c.into_rgba8()),
                span.strikethrough,
                span.highlight.is_some(),
            )
                .hash(&mut hash);
        }
        let hash = hash.finish();
        known.insert(block, (Arc::clone(spans), hash));
        hash
    }
}

#[derive(Clone)]
struct Viewer<'a> {
    images: &'a HashMap<String, Picture>,
    rich: &'a HashMap<rich::RichKey, rich::RichOutput>,
    extra_rich: Option<&'a HashMap<rich::RichKey, rich::RichOutput>>,
    rich_show_source: &'a std::collections::HashSet<usize>,
    finder: find::Finder<'a>,
    highlights: &'a code::Highlights,
    dark: bool,
    font_size: u8,
    zoom: f32,
    foreground: iced::Color,
    quote_ink: iced::Color,
    title: iced::Color,
    table_width: f32,
    table_header: bool,
    code_index: std::rc::Rc<Cell<usize>>,
    text_index: std::rc::Rc<Cell<usize>>,
    text_hashes: &'a TextHashes,
    selected: Option<&'a chrome::Selection>,
    hovered_link: Option<&'a (usize, String)>,
    selection_fill: iced::Color,
    code_hover: Option<usize>,
    copied: bool,
    interactive: bool,
    tasks: Option<std::rc::Rc<Cell<usize>>>,
    /// Where the Laser learns of the bars it must leave alone.
    bars: Option<laser::InsideBars>,
}

fn floating_pill_style(
    theme: &Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let menu = bar::menu_surface(theme);
    let row_style = bar::menu_row_style(theme, status, false);
    iced::widget::button::Style {
        background: row_style.background.or(menu.background),
        border: iced::border::rounded(7).width(1).color(menu.border.color),
        ..row_style
    }
}

fn chrome_card_style(theme: &Theme, radius: f32) -> container::Style {
    container::Style::default()
        .color(bar::field_hint(theme))
        .background(crate::ui::Scheme::of(theme).chrome)
        .border(
            iced::border::rounded(radius)
                .width(1)
                .color(chrome_style::content_rule(theme)),
        )
}

impl<'a> Viewer<'a> {
    /// Drawn for paper or for an exported picture, where nothing scrolls:
    /// what is too wide is wrapped or drawn smaller, never cut off.
    fn is_output(&self) -> bool {
        self.extra_rich.is_some()
    }

    fn wrapping(&self) -> text::Wrapping {
        if self.is_output() {
            text::Wrapping::WordOrGlyph
        } else {
            text::Wrapping::default()
        }
    }

    fn sideways(&self, picture: container::Container<'a, Message>) -> Element<'a, Message> {
        let scroller = ui::reading::reading_scroll::styled(picture)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default().width(6).scroller_width(6),
            ))
            .width(Fill);
        laser::inside(scroller, 6., self.bars.clone())
    }

    fn lookup_rich(&self, key: &rich::RichKey) -> Option<&'a rich::RichOutput> {
        self.rich
            .get(key)
            .or_else(|| self.extra_rich.and_then(|map| map.get(key)))
    }

    fn render_code_surface(
        &self,
        settings: markdown::Settings,
        language: Option<&str>,
        code: &str,
    ) -> Element<'static, Message> {
        let font = settings.style.code_block_font;
        // Lines that are only indented are mostly writing: they keep the text's
        // color and wrap, so none runs off a printed page.
        let indented = language == Some("");
        let lines = if indented {
            code.lines()
                .map(|line| vec![text::Span::new(line.to_owned())])
                .collect()
        } else {
            self.highlights.lines(language, code, self.dark)
        };
        let lines = column(lines.iter().map(|line| {
            let first = self.finder.count();
            let marks = self.finder.mark(line);
            let text = rich_text(line.clone())
                .highlights(move |p: &iced::advanced::graphics::text::Paragraph| {
                    p.highlights(&marks)
                })
                .font(font)
                .size(settings.code_size)
                .line_height(text::LineHeight::Relative(1.6))
                .wrapping(self.wrapping())
                .style(|theme| iced::widget::text::Style {
                    color: Some(code_text(theme)),
                })
                .on_link_click(Message::LinkClicked);
            self.finder.track(first, text)
        }));
        let lines = container(lines).padding([13, 8]);
        // On the page code keeps its own line breaks, so long lines are not wrapped:
        // they scroll sideways inside the block, under a thin bar that sits in
        // the block's bottom padding and shows whenever a line runs past.
        let lines: Element<'static, Message> = if indented || self.is_output() {
            lines.into()
        } else {
            let scroller = ui::reading::reading_scroll::styled(lines).direction(
                scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default()
                        .width(5)
                        .scroller_width(5)
                        .margin(3),
                ),
            );
            laser::inside(scroller, 11., self.bars.clone())
        };
        container(lines)
            .width(Fill)
            .padding([0, 8])
            .style(|theme| {
                container::Style::default()
                    .background(code_fill(theme))
                    .border(
                        iced::border::rounded(10)
                            .width(1)
                            .color(chrome_style::content_rule(theme)),
                    )
            })
            .into()
    }

    fn ordinary_code(
        &self,
        settings: markdown::Settings,
        language: Option<&str>,
        code: &str,
        index: usize,
    ) -> Element<'static, Message> {
        use iced::widget::{mouse_area, row, space, stack};
        let content = self.render_code_surface(settings, language, code);
        if !self.interactive {
            return content;
        }
        let copy: Element<'static, Message> = if self.code_hover == Some(index) {
            row![
                space().width(Fill),
                self.copy_pill(code.to_owned()),
                space().width(8)
            ]
            .padding(padding::top(8))
            .into()
        } else {
            space().into()
        };
        mouse_area(stack![content, copy])
            .on_enter(Message::HoverCode(Some(index)))
            .on_exit(Message::HoverCode(None))
            .on_right_press(Message::CodeContext(code.to_owned()))
            .into()
    }

    fn copy_pill<'b>(&self, payload: String) -> Element<'b, Message> {
        use iced::widget::{button, row};
        let label = if self.copied {
            crate::fl!("reading-copied")
        } else {
            crate::fl!("reading-copy")
        };
        let btn = button(
            container(
                row![ui::icon(Icon::ContentCopy, 13), text(label).size(11.5)]
                    .align_y(iced::Center)
                    .spacing(4),
            )
            .center_y(24),
        )
        .height(24)
        .padding([0, 9])
        .on_press(Message::CopyBlock(payload))
        .style(floating_pill_style);
        bar::hover(btn, crate::fl!("reading-copy"))
    }

    fn next_text_block(&self) -> usize {
        let block = self.text_index.get();
        self.text_index.set(block + 1);
        block
    }

    fn mermaid_block(
        &self,
        settings: markdown::Settings,
        code: &'a str,
        index: usize,
    ) -> Element<'a, Message> {
        use iced::widget::{button, mouse_area, row, space, stack};
        // Reserve a slot even while drawing, and while showing the source.
        // Later paragraphs must keep their identity as the diagram loads.
        let block = self.next_text_block();
        let showing_source = self.interactive && self.rich_show_source.contains(&index);
        let first = self.finder.count();
        let card: Element<'a, Message> = if showing_source {
            self.render_code_surface(settings, Some("mermaid"), code)
        } else {
            let (has_match, current) = self.finder.count_block(code);
            let key = rich::RichKey::mermaid(code, self.dark);
            match self.lookup_rich(&key) {
                Some(rich::RichOutput::Ready {
                    picture,
                    height,
                    labels,
                }) => {
                    let avail = (self.table_width - 40.0).max(160.0);
                    let natural_w = picture.width * self.zoom;
                    let natural_h = height * self.zoom;
                    let scroll = self.interactive && natural_w * 0.75 > avail;
                    let (w, h) = if scroll {
                        (natural_w * 0.75, natural_h * 0.75)
                    } else {
                        let width = natural_w.min(avail);
                        (width, natural_h * (width / natural_w.max(1.0)))
                    };
                    let mut content: Element<'a, Message> =
                        picture.view(self.extra_rich.is_none(), Some((w, h)));
                    if self.interactive
                        && let Some(labels) = labels
                    {
                        content = diagram::selectable(
                            content,
                            labels,
                            block,
                            self.selected,
                            picture.id.clone(),
                        );
                    }
                    let diagram = container(content).id(PICTURE);
                    let body: Element<'a, Message> = if scroll {
                        self.sideways(diagram)
                    } else {
                        diagram.center_x(Fill).into()
                    };
                    let body = match rich::title(code) {
                        Some(title) => {
                            let line = text(title).size(settings.text_size).width(Fill);
                            let line = line.center().wrapping(text::Wrapping::WordOrGlyph);
                            column![line, body].spacing(12).into()
                        }
                        None => body,
                    };
                    container(body)
                        .width(Fill)
                        .padding([20, 20])
                        .style(move |theme| {
                            let border_color = if has_match {
                                bar::search_match(theme, current)
                            } else {
                                chrome_style::content_rule(theme)
                            };
                            container::Style::default()
                                .background(crate::ui::Scheme::of(theme).chrome)
                                .border(
                                    iced::border::rounded(10)
                                        .width(if has_match { 2.0 } else { 1.0 })
                                        .color(border_color),
                                )
                        })
                        .into()
                }
                Some(rich::RichOutput::Failed(err)) => {
                    let banner = container(
                        row![
                            ui::icon(Icon::Error, 14),
                            text(format!("Could not draw diagram — {err}")).size(12.5)
                        ]
                        .spacing(6)
                        .align_y(iced::Center),
                    )
                    .padding([8, 12])
                    .width(Fill)
                    .style(|theme| chrome_card_style(theme, 8.0));
                    column![
                        banner,
                        self.render_code_surface(settings, Some("mermaid"), code)
                    ]
                    .spacing(4)
                    .into()
                }
                None => container(text("Drawing diagram…").size(12.5))
                    .width(Fill)
                    .padding([22, 20])
                    .center_x(Fill)
                    .style(|theme| chrome_card_style(theme, 10.0))
                    .into(),
            }
        };

        let card = if showing_source {
            card
        } else {
            self.finder.track(first, card)
        };
        if !self.interactive {
            return card;
        }
        let controls: Element<'a, Message> = if self.code_hover == Some(index) {
            let toggle_label = if showing_source { "Diagram" } else { "Source" };
            let toggle_tip = if showing_source {
                "View rendered diagram".to_owned()
            } else {
                "View Mermaid source".to_owned()
            };
            let toggle = bar::hover(
                button(container(text(toggle_label).size(11.5)).center_y(24))
                    .height(24)
                    .padding([0, 9])
                    .on_press(Message::ToggleMermaidSource(index))
                    .style(floating_pill_style),
                toggle_tip,
            );
            row![
                space().width(Fill),
                toggle,
                space().width(6),
                self.copy_pill(code.to_owned()),
                space().width(8)
            ]
            .padding(padding::top(8))
            .into()
        } else {
            space().into()
        };
        mouse_area(stack![card, controls])
            .on_enter(Message::HoverCode(Some(index)))
            .on_exit(Message::HoverCode(None))
            .on_right_press(Message::RichContext {
                source: code.to_owned(),
                kind: rich::RichKind::Mermaid,
                code_index: Some(index),
            })
            .into()
    }

    fn render_display_math(&self, source: &'a str) -> Element<'a, Message> {
        use iced::widget::{mouse_area, row};
        let first = self.finder.count();
        let (has_match, current) = self.finder.count_block(source);
        let key = rich::RichKey::math(source, self.dark, self.font_size);
        let mut ratio = 1.;
        let output = self.lookup_rich(&key).or_else(|| {
            if self.extra_rich.is_some() {
                return None;
            }
            let (old, picture) = self.rich.iter().find(|(old, _)| {
                old.kind == key.kind && old.dark == key.dark && old.source == key.source
            })?;
            ratio = f32::from(key.font_size.clamp(10, 40)) / f32::from(old.font_size.clamp(10, 40));
            Some(picture)
        });
        let content: Element<'a, Message> = match output {
            Some(rich::RichOutput::Ready {
                picture, height, ..
            }) => {
                let (width, height) = (picture.width * ratio, *height * ratio);
                let avail = self.table_width.max(160.0);
                let drawn = |size| {
                    container(picture.view(self.extra_rich.is_none(), Some(size))).id(PICTURE)
                };
                let inner = if width <= avail {
                    drawn((width, height)).center_x(Fill).into()
                } else if self.interactive {
                    self.sideways(drawn((width, height)).padding([0, 4]))
                } else {
                    let fitted = (avail, height * (avail / width.max(1.0)));
                    drawn(fitted).center_x(Fill).into()
                };
                container(inner)
                    .width(Fill)
                    .padding([8, 4])
                    .style(move |theme| {
                        if has_match {
                            container::Style::default().border(
                                iced::border::rounded(6)
                                    .width(2.0)
                                    .color(bar::search_match(theme, current)),
                            )
                        } else {
                            container::Style::default()
                        }
                    })
                    .into()
            }
            Some(rich::RichOutput::Failed(err)) => container(
                column![
                    text(source.trim())
                        .font(iced::Font::MONOSPACE)
                        .size(13.5 * self.zoom),
                    row![text(format!("Could not draw equation — {err}")).size(11.5)]
                ]
                .spacing(4),
            )
            .width(Fill)
            .padding([10, 14])
            .style(|theme| {
                container::Style::default()
                    .color(bar::field_hint(theme))
                    .background(code_fill(theme))
                    .border(
                        iced::border::rounded(8)
                            .width(1)
                            .color(chrome_style::content_rule(theme)),
                    )
            })
            .into(),
            None => container(
                text(source.trim())
                    .font(iced::Font::MONOSPACE)
                    .size(13.5 * self.zoom),
            )
            .width(Fill)
            .center_x(Fill)
            .padding([8, 4])
            .style(|theme| container::Style::default().color(bar::field_hint(theme)))
            .into(),
        };
        let content = self.finder.track(first, content);
        if !self.interactive {
            return content;
        }
        mouse_area(content)
            .on_right_press(Message::RichContext {
                source: source.to_owned(),
                kind: rich::RichKind::Math,
                code_index: None,
            })
            .into()
    }

    /// Text with its matches marked, wrapped so the current match can be
    /// scrolled to.
    fn text(
        &self,
        spans: Arc<[text::Span<'static, markdown::Uri>]>,
        size: iced::Pixels,
        weight: Option<iced::font::Weight>,
    ) -> Element<'a, Message> {
        let block = self.next_text_block();
        let first = self.finder.count();
        let marks = self.finder.mark(&spans);
        if !self.interactive {
            return self
                .finder
                .track(first, self.draw_text(block, &spans, size, weight, marks));
        }
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        self.text_hashes.of(block, &spans).hash(&mut hash);
        for (range, mark) in &marks {
            range.hash(&mut hash);
            mark.border.color.into_rgba8().hash(&mut hash);
            mark.border.width.to_bits().hash(&mut hash);
            if let iced::Background::Color(color) = mark.background {
                color.into_rgba8().hash(&mut hash);
            }
        }
        // Not the number of the text: what is laid out stays good when the
        // text moves along with its block.
        let key = (
            hash.finish(),
            size.0.to_bits(),
            weight,
            self.foreground.into_rgba8(),
            self.selection_fill.into_rgba8(),
            self.dark,
            self.selected
                .filter(|s| s.block == block)
                .map(|s| s.range.clone()),
            self.hovered_link
                .filter(|(at, _)| *at == block)
                .map(|(_, url)| url),
        );
        let viewer = self.clone();
        let content = iced::widget::lazy(key, move |_| {
            viewer.draw_text(block, &spans, size, weight, marks.clone())
        });
        let content = Element::from(content).map(move |message| from_text(message, block));
        self.finder.track(first, content)
    }

    fn draw_text(
        &self,
        block: usize,
        spans: &[text::Span<'static, markdown::Uri>],
        size: iced::Pixels,
        weight: Option<iced::font::Weight>,
        marks: find::Marks,
    ) -> Element<'static, Message> {
        #[cfg(test)]
        TEXT_BUILDS.set(TEXT_BUILDS.get() + 1);
        let mut spans = spans.to_vec();
        let mut has_links = false;
        for span in &mut spans {
            has_links |= span.link.is_some();
            if span.color.is_none() {
                span.color = Some(self.foreground);
            }
            if let Some(weight) = weight {
                let font = span.font.unwrap_or(ui::font::TEXT);
                span.font = Some(iced::Font { weight, ..font });
            }
        }
        let plain: String = if self.interactive {
            spans.iter().map(|span| span.text.as_ref()).collect()
        } else {
            String::new()
        };
        if let Some(selected) = self.selected.filter(|selected| selected.block == block) {
            spans = chrome::highlight_selection(spans, &selected.range, self.selection_fill);
        }
        let text = rich_text(spans)
            .highlights(move |p: &iced::advanced::graphics::text::Paragraph| p.highlights(&marks))
            .size(size)
            .line_height(PROSE_LINE)
            .wrapping(self.wrapping())
            .on_link_click(Message::LinkClicked);
        let hovered = self.hovered_link.filter(|(i, _)| *i == block);
        let text = if self.interactive {
            let text = text
                .on_link_context(Message::LinkContext)
                .on_link_hover(hovered.is_some(), move |link| {
                    Message::LinkHovered(block, link)
                });
            let text = {
                let word_at = plain.clone();
                text.on_text_hit(chrome::lookup_event, move |offset| {
                    Message::LookUpWord(chrome::word_at(&word_at, offset).to_owned())
                })
            };
            let right_plain = plain.clone();
            let text = text.on_right_text_hit(move |offset| Message::RightClickWord {
                block,
                offset,
                plain: right_plain.clone(),
            });
            text.on_selection(move |range| {
                Message::TextSelected(
                    plain
                        .get(range.clone())
                        .filter(|text| !text.is_empty())
                        .map(|text| chrome::Selection {
                            block,
                            range,
                            text: text.to_owned(),
                        }),
                )
            })
        } else {
            text
        };
        let text = links::pointing(text);
        if self.interactive && has_links {
            // Keep the text at the same place in the widget tree. A hover can
            // arrive with mouse-down; wrapping the text then loses the press
            // before mouse-up. The passive hint never handles the click.
            let layer = iced::widget::stack![text];
            match hovered {
                Some((_, url)) => layer.push(link_hover_tooltip(url)),
                None => layer,
            }
            .into()
        } else {
            text
        }
    }
}

impl<'a> markdown::Viewer<'a, Message> for Viewer<'a> {
    fn on_link_click(url: markdown::Uri) -> Message {
        Message::LinkClicked(url)
    }

    fn heading(
        &self,
        settings: markdown::Settings,
        level: &'a markdown::HeadingLevel,
        text: &'a markdown::Text,
        index: usize,
    ) -> Element<'a, Message> {
        use markdown::HeadingLevel::{H1, H2, H3, H4, H5, H6};
        let size = match level {
            H1 => settings.h1_size,
            H2 => settings.h2_size,
            H3 => settings.h3_size,
            H4 => settings.h4_size,
            H5 => settings.h5_size,
            H6 => settings.h6_size,
        };
        let (top, bottom, weight) = match level {
            H1 => (0., 12., iced::font::Weight::Bold),
            H2 => (22., 8., iced::font::Weight::Semibold),
            _ => (18., 6., iced::font::Weight::Semibold),
        };
        let top = if index == 0 {
            0.
        } else {
            (top * self.zoom - settings.spacing.0).max(0.)
        };
        let heading = Self {
            foreground: self.title,
            ..self.clone()
        };
        container(heading.text(text.spans(settings.style), size, Some(weight)))
            .padding(
                iced::Padding::default()
                    .top(top)
                    .bottom((bottom * self.zoom - settings.spacing.0).max(0.)),
            )
            .into()
    }

    fn paragraph(
        &self,
        settings: markdown::Settings,
        text: &markdown::Text,
    ) -> Element<'a, Message> {
        self.text(
            text.spans(settings.style),
            settings.text_size,
            self.table_header.then_some(iced::font::Weight::Semibold),
        )
    }

    fn code_block(
        &self,
        settings: markdown::Settings,
        language: Option<&'a str>,
        code: &'a str,
        _lines: &'a [markdown::Text],
    ) -> Element<'a, Message> {
        let index = self.code_index.get();
        self.code_index.set(index + 1);
        if rich::is_mermaid_lang(language) {
            return self.mermaid_block(settings, code, index);
        }
        if rich::is_math_fence(language, code) {
            return self.render_display_math(code);
        }
        if !self.interactive {
            return self.ordinary_code(settings, language, code, index);
        }
        let first = self.finder.count();
        let hovered = self.code_hover == Some(index);
        let key = (
            index,
            language,
            code,
            self.dark,
            self.font_size,
            hovered,
            hovered && self.copied,
            self.finder.code_key(code),
        );
        let viewer = self.clone();
        iced::widget::lazy(key, move |_| {
            let count = Cell::new(first);
            let replay = Viewer {
                finder: viewer.finder.replay(&count),
                ..viewer.clone()
            };
            replay.ordinary_code(settings, language, code, index)
        })
        .into()
    }

    fn display_math(&self, _settings: markdown::Settings, source: &'a str) -> Element<'a, Message> {
        self.render_display_math(source)
    }

    fn quote(
        &self,
        settings: markdown::Settings,
        contents: &'a [markdown::Item],
    ) -> Element<'a, Message> {
        let quote = Self {
            foreground: self.quote_ink,
            ..self.clone()
        };
        iced::widget::stack![
            container(markdown::items(&quote, settings, contents)).padding(padding::left(19)),
            container(iced::widget::space().height(Fill))
                .width(3)
                .style(|theme| container::Style::default()
                    .background(bar::accent(theme))
                    .border(iced::border::rounded(1.5))),
        ]
        .into()
    }

    fn unordered_list(
        &self,
        settings: markdown::Settings,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, Message> {
        column(bullets.iter().map(|bullet| {
            let marker: Element<'a, Message> = match bullet {
                markdown::Bullet::Point { .. } => text("•")
                    .size(settings.text_size)
                    .line_height(PROSE_LINE)
                    .into(),
                markdown::Bullet::Task { done, .. } => {
                    let press = self.tasks.as_ref().map(|next| {
                        let index = next.replace(next.get() + 1);
                        Message::ToggleTask { index, done: *done }
                    });
                    tasks::marker(*done, self.zoom, press)
                }
            };
            let (markdown::Bullet::Point { items } | markdown::Bullet::Task { items, .. }) = bullet;
            iced::widget::row![marker, markdown::items(self, settings, items)]
                .spacing(10)
                .into()
        }))
        .spacing(5. * self.zoom)
        .into()
    }

    fn ordered_list(
        &self,
        settings: markdown::Settings,
        start: u64,
        bullets: &'a [markdown::Bullet],
    ) -> Element<'a, Message> {
        let digits = ((start + bullets.len() as u64).max(1) as f32)
            .log10()
            .ceil();
        let width = settings.text_size * ((digits / 2.).ceil() + 1.);
        let inner = markdown::Settings {
            spacing: settings.spacing * 0.6,
            ..settings
        };
        column((start..).zip(bullets).map(|(number, bullet)| {
            let words = match bullet {
                markdown::Bullet::Point { items } => markdown::items(self, inner, items),
                markdown::Bullet::Task { items, done } => iced::widget::row![
                    tasks::marker(*done, self.zoom, None),
                    markdown::items(self, inner, items)
                ]
                .spacing(10)
                .into(),
            };
            iced::widget::row![
                text(format!("{number}."))
                    .size(settings.text_size)
                    .line_height(PROSE_LINE)
                    .align_x(iced::alignment::Horizontal::Right)
                    .width(width),
                words
            ]
            .spacing(settings.spacing)
            .into()
        }))
        .spacing(settings.spacing * 0.75)
        .into()
    }

    fn rule(&self, _: markdown::Settings) -> Element<'a, Message> {
        container(chrome_style::divider()).padding([12, 0]).into()
    }

    fn table(
        &self,
        settings: markdown::Settings,
        columns: &'a [markdown::Column],
        rows: &'a [markdown::Row],
    ) -> Element<'a, Message> {
        use iced::widget::table;
        let min_width = columns.len() as f32 * 86.;
        let fit = if self.is_output() {
            (self.table_width / min_width).clamp(0.4, 1.)
        } else {
            1.
        };
        let settings = markdown::Settings {
            text_size: iced::Pixels(15. * self.zoom * fit),
            ..settings
        };
        let table = table(
            columns.iter().enumerate().map(|(i, column)| {
                let headings = Self {
                    foreground: self.title,
                    table_header: true,
                    ..self.clone()
                };
                let header = markdown::items(&headings, settings, &column.header);
                let viewer = self.clone();
                table::column(header, move |row: &'a markdown::Row| {
                    row.cells().get(i).map_or_else(
                        || text("").into(),
                        |cells| markdown::items(&viewer, settings, cells),
                    )
                })
                .width(
                    if column.alignment == markdown::Alignment::Right && fit == 1. {
                        iced::Length::Shrink
                    } else if i == 0 {
                        iced::Length::FillPortion(3)
                    } else {
                        iced::Length::FillPortion(4)
                    },
                )
                .align_x(match column.alignment {
                    markdown::Alignment::Center => iced::alignment::Horizontal::Center,
                    markdown::Alignment::Right => iced::alignment::Horizontal::Right,
                    _ => iced::alignment::Horizontal::Left,
                })
            }),
            rows,
        )
        .width(Fill)
        .padding_x(12. * fit)
        .padding_y(7)
        .separator_x(0)
        .separator_y(1)
        .style(|theme| table::Style {
            header: Some(bar::field(theme).into()),
            separator_x: iced::Color::TRANSPARENT.into(),
            separator_y: chrome_style::content_rule(theme).into(),
        });
        if self.is_output() || min_width <= self.table_width {
            return container(table).width(Fill).into();
        }
        let table = container(table).width(min_width).padding(Padding {
            top: 0.,
            right: 0.,
            bottom: 8.,
            left: 0.,
        });
        let scroller = ui::reading::reading_scroll::styled(table)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new()
                    .width(6)
                    .scroller_width(6)
                    .spacing(0),
            ))
            .style(|theme, status| {
                let mut style = ui::reading::reading_scroll::style(theme, status);
                let active = matches!(
                    status,
                    scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. }
                );
                if !active {
                    style.horizontal_rail.background = None;
                    style.horizontal_rail.scroller.background = iced::Color::TRANSPARENT.into();
                }
                style
            });
        laser::inside(scroller, 6., self.bars.clone())
    }

    fn image(
        &self,
        settings: markdown::Settings,
        url: &'a markdown::Uri,
        _title: &'a str,
        alt: &markdown::Text,
    ) -> Element<'a, Message> {
        match self.images.get(url) {
            // At its own size, grown with the text, and no wider than the
            // page.
            Some(picture) => container(picture.view(self.extra_rich.is_none(), None))
                .id(PICTURE)
                .max_width(picture.width * self.zoom)
                .into(),
            None if alt.plain_text().trim().is_empty() => container(
                text(crate::fl!("markdown-picture"))
                    .size(12. * self.zoom)
                    .style(|theme| text::Style {
                        color: Some(bar::paper_hint(theme)),
                    }),
            )
            .padding(settings.spacing.0)
            .into(),
            None => {
                container(rich_text(alt.spans(settings.style)).on_link_click(Message::LinkClicked))
                    .padding(settings.spacing.0)
                    .into()
            }
        }
    }
}

/// Subtle non-invasive hover tooltip for Markdown links:
/// external links (`http://`, `https://`, `mailto:`) show a tiny 9 pt `↗` arrow
/// in `primary` inside the overlay tooltip (zero text reflow!) + clean domain +
/// middle-truncated monospace path. Long local names wrap inside the card.
#[allow(
    clippy::disallowed_methods,
    reason = "Cove’s Markdown link preview follows the pointer"
)]
fn link_hover_tooltip<'a>(url: &str) -> Element<'a, Message> {
    use iced::widget::{column, container, row, text, tooltip};

    let lower = url.to_ascii_lowercase();
    let is_web = lower.starts_with("http://") || lower.starts_with("https://");
    let is_mail = lower.starts_with("mailto:");

    let card: Element<'a, Message> =
        if is_web || is_mail {
            let lead_label = if is_mail {
                crate::fl!("link-opens-mail")
            } else {
                crate::fl!("link-opens-browser")
            };
            let (domain, path_part) = if is_mail {
                let addr = url.get(7..).unwrap_or("").split('?').next().unwrap_or("");
                (addr.to_owned(), String::new())
            } else {
                let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
                let (host, rest) = match after_scheme.find(['/', '?', '#', '\\']) {
                    Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
                    None => (after_scheme, ""),
                };
                let host = host.rsplit_once('@').map_or(host, |(_, domain)| domain);
                let clean_host = host
                    .strip_prefix("www.")
                    .or_else(|| host.strip_prefix("WWW."))
                    .unwrap_or(host);
                let clean_path = if rest == "/" { "" } else { rest };
                (clean_host.to_owned(), middle_truncate(clean_path, 44))
            };
            let mut lines = column![
                row![
                    text(lead_label).size(11).style(|t| text::Style {
                        color: Some(bar::paper_hint(t)),
                    }),
                    bar::sf_symbol(
                        "arrow.up.right",
                        Icon::OpenInNew,
                        9.0,
                        11,
                        true,
                        bar::SymbolTint::Active,
                    ),
                ]
                .spacing(4)
                .align_y(iced::Center),
                text(domain)
                    .size(12.5)
                    .font(iced::Font {
                        weight: iced::font::Weight::Semibold,
                        ..ui::font::TEXT
                    })
                    .style(|t| text::Style {
                        color: Some(bar::title(t)),
                    }),
            ]
            .spacing(2);
            if !path_part.is_empty() {
                lines = lines.push(text(path_part).size(11).font(iced::Font::MONOSPACE).style(
                    |t| text::Style {
                        color: Some(bar::ink(t)),
                    },
                ));
            }
            container(lines)
                .max_width(320)
                .padding([8, 10])
                .style(bar::menu_surface)
                .into()
        } else {
            let hint = if let Some(anchor) = url.strip_prefix('#') {
                let target = anchor.replace('-', " ");
                crate::fl!("link-go-to", target = target)
            } else {
                let file = Path::new(url.split('#').next().unwrap_or(url))
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(url);
                crate::fl!("link-open-file", file = file)
            };
            container(
                text(hint)
                    .size(11.5)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .style(|t| text::Style {
                        color: Some(bar::title(t)),
                    }),
            )
            .max_width(320)
            .padding([6, 10])
            .style(bar::menu_surface)
            .into()
        };

    let target = iced::widget::space().width(Fill).height(Fill);
    tooltip(target, card, tooltip::Position::FollowCursor)
        .gap(8)
        .delay(bar::TIP_DELAY)
        .into()
}

fn middle_truncate(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars || max_chars < 5 {
        return s.to_owned();
    }
    let keep_left = (max_chars - 1) / 2;
    let keep_right = max_chars - 1 - keep_left;
    let left: String = chars[..keep_left].iter().collect();
    let right: String = chars[chars.len() - keep_right..].iter().collect();
    format!("{left}…{right}")
}

#[cfg(test)]
thread_local! {
    pub(super) static TEXT_BUILDS: Cell<usize> = const { Cell::new(0) };
}
