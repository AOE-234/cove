//! Markdown widgets can parse and display Markdown.
//!
//! Only the variants of [`Item`] are currently supported.
//!
//! # Example
//! ```no_run
//! # mod iced { pub mod widget { pub use iced_widget::*; } pub use iced_widget::Renderer; pub use iced_widget::core::*; }
//! # pub type Element<'a, Message> = iced_widget::core::Element<'a, Message, iced_widget::Theme, iced_widget::Renderer>;
//! #
//! use iced::widget::markdown;
//! use iced::Theme;
//!
//! struct State {
//!    markdown: Vec<markdown::Item>,
//! }
//!
//! enum Message {
//!     LinkClicked(markdown::Uri),
//! }
//!
//! impl State {
//!     pub fn new() -> Self {
//!         Self {
//!             markdown: markdown::parse("This is some **Markdown**!").collect(),
//!         }
//!     }
//!
//!     fn view(&self) -> Element<'_, Message> {
//!         markdown::view(&self.markdown, Theme::TokyoNight)
//!             .map(Message::LinkClicked)
//!             .into()
//!     }
//!
//!     fn update(state: &mut State, message: Message) {
//!         match message {
//!             Message::LinkClicked(url) => {
//!                 println!("The following url was clicked: {url}");
//!             }
//!         }
//!     }
//! }
//! ```
use crate::core::alignment;
use crate::core::border;
use crate::core::font::{self, Font};
use crate::core::padding;
use crate::core::theme;
use crate::core::{
    self, Color, Element, Length, Padding, Pixels, Theme, color,
};
use crate::{
    checkbox, column, container, rich_text, row, rule, scrollable, span, text,
};

use pulldown_cmark::{CodeBlockKind, Event, MetadataBlockKind, Options, Parser, Tag, TagEnd};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use core::text::Highlight;
pub use pulldown_cmark::{Alignment, HeadingLevel};

/// A [`String`] representing a [URI] in a Markdown document
///
/// [URI]: https://en.wikipedia.org/wiki/Uniform_Resource_Identifier
pub type Uri = String;

/// Markdown that can arrive bit by bit, such as an answer being written.
#[derive(Debug, Default)]
pub struct Content {
    source: String,
    items: Vec<Item>,
    /// How much of `source`, and how many of `items`, more text cannot
    /// change: everything before the last two blocks. A `2` below a list is
    /// a paragraph until its dot arrives and makes it part of the list.
    settled: (usize, usize),
    references: HashMap<String, String>,
    /// Every reference a link asked for that was not defined with it.
    asked: HashSet<String>,
}

impl Content {
    /// Creates a new empty [`Content`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates some new [`Content`] by parsing the given Markdown.
    pub fn parse(markdown: &str) -> Self {
        let mut content = Self::new();
        content.push_str(markdown);
        content
    }

    /// Adds more Markdown at the end. Only the last blocks are read again.
    pub fn push_str(&mut self, markdown: &str) {
        self.source.push_str(markdown);

        if self.read_on() {
            // A link further up points to something defined only now.
            self.settled = (0, 0);
            let _ = self.read_on();
        }
    }

    /// Reads from the settled part on. Returns whether a definition changed
    /// that a link asked for.
    fn read_on(&mut self) -> bool {
        let (mut from, items) = self.settled;
        self.items.truncate(items);
        if from == 0 {
            from = front_matter(&self.source);
        }

        let unread = &self.source[from..];
        let asked = Rc::default();
        let reader = Reader::new(
            unread,
            Links {
                known: self.references.clone(),
                asked: Rc::clone(&asked),
            },
        );

        let mut defined = Vec::new();
        for (name, definition) in reader.events.reference_definitions().iter() {
            if self.references.get(name).map(String::as_str) != Some(&*definition.dest) {
                defined.push((name.to_owned(), definition.dest.to_string()));
            }
        }

        let mut last = self.settled;
        for (item, block) in reader {
            if from + block != last.0 {
                self.settled = last;
                last = (from + block, self.items.len());
            }
            self.items.push(item);
        }

        self.asked.extend(asked.take());
        let changed = defined.iter().any(|(name, _)| self.asked.contains(name));
        self.references.extend(defined);
        changed
    }

    /// Returns the Markdown items, ready to be rendered.
    ///
    /// You can use [`view`] to turn them into an [`Element`].
    pub fn items(&self) -> &[Item] {
        &self.items
    }
}

/// A Markdown item.
#[derive(Debug, Clone)]
pub enum Item {
    /// A heading.
    Heading(pulldown_cmark::HeadingLevel, Text),
    /// A paragraph.
    Paragraph(Text),
    /// A code block.
    CodeBlock {
        /// The language of the code block, if any. Empty for lines that are
        /// only indented, which are as often writing as code.
        language: Option<String>,
        /// The raw code of the code block.
        code: String,
        /// The styled lines of text in the code block.
        lines: Vec<Text>,
    },
    /// A list.
    List {
        /// The first number of the list, if it is ordered.
        start: Option<u64>,
        /// The items of the list.
        bullets: Vec<Bullet>,
    },
    /// An image.
    Image {
        /// The destination URL of the image.
        url: Uri,
        /// The title of the image.
        title: String,
        /// The alternative text of the image.
        alt: Text,
    },
    /// A quote.
    Quote(Vec<Item>),
    /// A horizontal separator.
    Rule,
    /// A table.
    Table {
        /// The columns of the table.
        columns: Vec<Column>,
        /// The rows of the table.
        rows: Vec<Row>,
    },
    /// A display math equation (`$$…$$`).
    DisplayMath(String),
}

/// The column of a table.
#[derive(Debug, Clone)]
pub struct Column {
    /// The header of the column.
    pub header: Vec<Item>,
    /// The alignment of the column.
    pub alignment: pulldown_cmark::Alignment,
}

/// The row of a table.
#[derive(Debug, Clone)]
pub struct Row {
    /// The cells of the row.
    cells: Vec<Vec<Item>>,
}

impl Row {
    /// Parsed content of each cell, in column order.
    pub fn cells(&self) -> &[Vec<Item>] {
        &self.cells
    }
}

/// A bunch of parsed Markdown text.
#[derive(Debug, Clone)]
pub struct Text {
    spans: Vec<Span>,
    last_style: Cell<Option<Style>>,
    last_styled_spans: RefCell<Arc<[text::Span<'static, Uri>]>>,
}

impl Text {
    fn new(spans: Vec<Span>) -> Self {
        Self {
            spans,
            last_style: Cell::default(),
            last_styled_spans: RefCell::default(),
        }
    }

    /// The displayed text, without link destinations or formatting delimiters.
    pub fn plain_text(&self) -> String {
        self.spans
            .iter()
            .map(|span| match span {
                Span::Standard { text, .. } | Span::Math { text, .. } => text.as_str(),
            })
            .collect()
    }

    /// Returns the [`rich_text()`] spans ready to be used for the given style.
    ///
    /// This method performs caching for you. It will only reallocate if the [`Style`]
    /// provided changes.
    pub fn spans(&self, style: Style) -> Arc<[text::Span<'static, Uri>]> {
        if Some(style) != self.last_style.get() {
            *self.last_styled_spans.borrow_mut() =
                self.spans.iter().map(|span| span.view(&style)).collect();

            self.last_style.set(Some(style));
        }

        self.last_styled_spans.borrow().clone()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MathStyle {
    Italic,
    Upright,
    SubscriptCharter,
    SubscriptTimes,
    SubscriptSmallItalic,
    SubscriptSmallUpright,
}

#[derive(Debug, Clone)]
enum Span {
    Standard {
        text: String,
        strikethrough: bool,
        link: Option<Uri>,
        strong: bool,
        emphasis: bool,
        code: bool,
    },
    Math {
        text: String,
        strikethrough: bool,
        link: Option<Uri>,
        strong: bool,
        math_style: MathStyle,
    },
}

impl Span {
    fn text(&self) -> &str {
        let (Span::Standard { text, .. } | Span::Math { text, .. }) = self;
        text
    }

    /// The same span with other letters, those with a style of their own in
    /// the font a formula has for them.
    fn with_letters(&self, letters: Vec<(char, Option<MathStyle>)>) -> Vec<Span> {
        letters
            .chunk_by(|(_, a), (_, b)| a == b)
            .map(|run| {
                let letters: String = run.iter().map(|(c, _)| c).collect();
                let mut span = self.clone();
                match (&mut span, run[0].1) {
                    (
                        Span::Standard {
                            strikethrough,
                            link,
                            strong,
                            ..
                        },
                        Some(math_style),
                    ) => Span::Math {
                        text: letters,
                        strikethrough: *strikethrough,
                        link: link.take(),
                        strong: *strong,
                        math_style,
                    },
                    (Span::Standard { text, .. } | Span::Math { text, .. }, _) => {
                        *text = letters;
                        span
                    }
                }
            })
            .collect()
    }

    fn view(&self, style: &Style) -> text::Span<'static, Uri> {
        match self {
            Span::Standard {
                text,
                strikethrough,
                link,
                strong,
                emphasis,
                code,
            } => {
                let span = span(text.clone()).strikethrough(*strikethrough);

                let span = if *code {
                    span.font(style.inline_code_font)
                        .color(style.inline_code_color)
                        .background(style.inline_code_highlight.background)
                        .border(style.inline_code_highlight.border)
                        .padding(style.inline_code_padding)
                } else if *strong || *emphasis {
                    span.font(Font {
                        weight: if *strong {
                            font::Weight::Bold
                        } else {
                            font::Weight::Normal
                        },
                        style: if *emphasis {
                            font::Style::Italic
                        } else {
                            font::Style::Normal
                        },
                        ..style.font
                    })
                } else {
                    span.font(style.font)
                };

                if let Some(link) = link.as_ref() {
                    span.color(style.link_color).link(link.clone())
                } else {
                    span
                }
            }
            Span::Math {
                text,
                strikethrough,
                link,
                strong,
                math_style,
            } => {
                let italic = matches!(
                    math_style,
                    MathStyle::Italic | MathStyle::SubscriptSmallItalic
                );
                let small = matches!(
                    math_style,
                    MathStyle::SubscriptSmallItalic | MathStyle::SubscriptSmallUpright
                );
                let base_font = match math_style {
                    MathStyle::Italic | MathStyle::SubscriptSmallItalic => {
                        Font::with_name("STIX Two Text")
                    }
                    MathStyle::Upright | MathStyle::SubscriptSmallUpright => {
                        Font::with_name("STIX Two Math")
                    }
                    MathStyle::SubscriptCharter => Font::with_name("Charter"),
                    MathStyle::SubscriptTimes => Font::with_name("Times New Roman"),
                };

                let font = Font {
                    weight: if *strong {
                        font::Weight::Bold
                    } else {
                        font::Weight::Normal
                    },
                    style: if italic {
                        font::Style::Italic
                    } else {
                        font::Style::Normal
                    },
                    ..base_font
                };
                let mut span = span(text.clone()).strikethrough(*strikethrough).font(font);
                if small {
                    span = span.size(Pixels(11.0));
                }
                if let Some(link) = link.as_ref() {
                    span.color(style.link_color).link(link.clone())
                } else {
                    span
                }
            }
        }
    }
}

/// The item of a list.
#[derive(Debug, Clone)]
pub enum Bullet {
    /// A simple bullet point.
    Point {
        /// The contents of the bullet point.
        items: Vec<Item>,
    },
    /// A task.
    Task {
        /// The contents of the task.
        items: Vec<Item>,
        /// Whether the task is done or not.
        done: bool,
    },
}

impl Bullet {
    fn items(&self) -> &[Item] {
        match self {
            Bullet::Point { items } | Bullet::Task { items, .. } => items,
        }
    }

    fn push(&mut self, item: Item) {
        let (Bullet::Point { items } | Bullet::Task { items, .. }) = self;

        items.push(item);
    }
}

/// Parse the given Markdown content.
///
/// # Example
/// ```no_run
/// # mod iced { pub mod widget { pub use iced_widget::*; } pub use iced_widget::Renderer; pub use iced_widget::core::*; }
/// # pub type Element<'a, Message> = iced_widget::core::Element<'a, Message, iced_widget::Theme, iced_widget::Renderer>;
/// #
/// use iced::widget::markdown;
/// use iced::Theme;
///
/// struct State {
///    markdown: Vec<markdown::Item>,
/// }
///
/// enum Message {
///     LinkClicked(markdown::Uri),
/// }
///
/// impl State {
///     pub fn new() -> Self {
///         Self {
///             markdown: markdown::parse("This is some **Markdown**!").collect(),
///         }
///     }
///
///     fn view(&self) -> Element<'_, Message> {
///         markdown::view(&self.markdown, Theme::TokyoNight)
///             .map(Message::LinkClicked)
///             .into()
///     }
///
///     fn update(state: &mut State, message: Message) {
///         match message {
///             Message::LinkClicked(url) => {
///                 println!("The following url was clicked: {url}");
///             }
///         }
///     }
/// }
/// ```
pub fn parse(markdown: &str) -> impl Iterator<Item = Item> + '_ {
    let start = front_matter(markdown);
    Reader::new(&markdown[start..], Links::default()).map(|(item, _)| item)
}

/// Where the information about a document that it may begin with ends: lines
/// between two `---` or `+++`, which are not shown. Further down such lines
/// are dividers and words like any other, and so they are around anything but
/// information: a person's own words are never left out.
pub fn front_matter(markdown: &str) -> usize {
    if !markdown.starts_with("---") && !markdown.starts_with("+++") {
        return 0;
    }
    let options = Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS;
    match Parser::new_ext(markdown, options).into_offset_iter().next() {
        Some((Event::Start(Tag::MetadataBlock(kind)), block))
            if is_information(&markdown[block.clone()], kind) =>
        {
            block.end
        }
        _ => 0,
    }
}

/// Whether the lines between the first and the last are all like `name: value`,
/// or like `name = value` between `+++`.
fn is_information(block: &str, kind: MetadataBlockKind) -> bool {
    let count = block.trim_end().lines().count();
    let mut named = false;
    block.lines().take(count - 1).skip(1).all(|line| {
        let is_name = |name: &str| {
            let words = name.split_whitespace().count();
            (1..=3).contains(&words) && name.chars().count() <= 40
        };
        let name = match kind {
            MetadataBlockKind::YamlStyle => (line.split_once(": ").map(|(name, _)| name))
                .or_else(|| line.trim_end().strip_suffix(':')),
            MetadataBlockKind::PlusesStyle => line.split_once('=').map(|(name, _)| name),
        };
        if line.trim().is_empty() || line.starts_with(['#', '[']) {
            true
        } else if line.starts_with([' ', '\t']) || line.starts_with("- ") {
            named
        } else {
            named = name.is_some_and(is_name);
            named
        }
    })
}

/// What the parser asks about a link to a name it has not seen defined.
#[derive(Default)]
struct Links {
    known: HashMap<String, String>,
    asked: Rc<RefCell<HashSet<String>>>,
}

impl<'a> pulldown_cmark::BrokenLinkCallback<'a> for Links {
    fn handle_broken_link(
        &mut self,
        link: pulldown_cmark::BrokenLink<'a>,
    ) -> Option<(pulldown_cmark::CowStr<'a>, pulldown_cmark::CowStr<'a>)> {
        let url = self.known.get(link.reference.as_ref()).cloned();
        let _ = self.asked.borrow_mut().insert(link.reference.to_string());

        Some((url?.into(), "".into()))
    }
}

enum Scope {
    List {
        start: Option<u64>,
        bullets: Vec<Bullet>,
    },
    Quote(Vec<Item>),
    Table {
        alignment: Vec<Alignment>,
        columns: Vec<Column>,
        rows: Vec<Row>,
        current: Vec<Item>,
    },
}

/// How deep quotes and lists go into one another before the rest stays at
/// that depth. Each level takes a share of the window thread's stack, and a
/// file can hold a line of a thousand `>`.
const DEEPEST: usize = 24;

/// How many `<sup>`, `<sub>` and `<del>` go into one another before the next
/// is shown as it is written. Closing one reads everything inside it again.
const DEEPEST_SHIFT: usize = 8;

/// Gives each finished item with the place where its outermost block starts.
struct Reader<'a> {
    markdown: &'a str,
    events: pulldown_cmark::OffsetIter<'a, Links>,
    ready: VecDeque<(Item, usize)>,
    /// The start of the outermost block being read, and how deep in it.
    block: (usize, usize),
    stack: Vec<Scope>,
    /// Quotes and lists begun beyond [`DEEPEST`].
    deeper: usize,
    spans: Vec<Span>,
    /// Each `<sup>`, `<sub>`, `<del>`, `<s>` or `<strike>` still open, and the
    /// first of its spans.
    open: Vec<(String, usize)>,
    /// Each `<ul>` or `<ol>` still open, and the next number of an `<ol>`.
    lists: Vec<Option<u64>>,
    heading: Option<HeadingLevel>,
    strong: usize,
    emphasis: usize,
    strikethrough: usize,
    link: Option<Uri>,
    image: Option<(Uri, String)>,
    code: Option<(Option<String>, String)>,
    html: String,
}

impl<'a> Reader<'a> {
    fn new(markdown: &'a str, links: Links) -> Self {
        Self {
            markdown,
            events: Parser::new_with_broken_link_callback(
                markdown,
                Options::ENABLE_TABLES
                    | Options::ENABLE_STRIKETHROUGH
                    | Options::ENABLE_TASKLISTS
                    | Options::ENABLE_MATH,
                Some(links),
            )
            .into_offset_iter(),
            ready: VecDeque::new(),
            block: (0, 0),
            stack: Vec::new(),
            deeper: 0,
            spans: Vec::new(),
            open: Vec::new(),
            lists: Vec::new(),
            heading: None,
            strong: 0,
            emphasis: 0,
            strikethrough: 0,
            link: None,
            image: None,
            code: None,
            html: String::new(),
        }
    }

    fn read(&mut self, event: Event<'a>, source: Range<usize>) {
        if self.block.1 == 0 {
            // From the start of the line: the spaces before a block count.
            let line = self.markdown[..source.start].rfind('\n');
            self.block.0 = line.map_or(0, |at| at + 1);
        }

        match event {
            Event::Start(tag) => {
                self.block.1 += 1;
                self.start(tag);
            }
            Event::End(tag) => {
                self.block.1 -= 1;
                self.end(tag);
            }
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.write(text.into_string());
                }
            }
            Event::Code(code) => {
                let span = self.standard(code.into_string(), true);
                self.spans.push(span);
            }
            // The line has already ended when a `<br>` stands before it.
            Event::SoftBreak
                if matches!(self.spans.last(),
                    Some(Span::Standard { text, .. }) if text.ends_with('\n')) => {}
            Event::SoftBreak => self.write(" ".to_owned()),
            Event::HardBreak => self.write("\n".to_owned()),
            Event::Html(html) => self.html.push_str(&html),
            Event::InlineHtml(tag) if !is_html(&tag) => self.write(tag.into_string()),
            Event::InlineHtml(tag) => match tag_name(&tag).to_ascii_lowercase().as_str() {
                "br" => self.write("\n".to_owned()),
                name => self.read_tag(name, &tag),
            },
            Event::DisplayMath(latex) => {
                let latex = latex.trim();
                if !latex.is_empty() {
                    self.finish_text();
                    self.produce(Item::DisplayMath(latex.to_owned()));
                }
            }
            Event::InlineMath(latex) => {
                if is_real_inline_math(self.markdown, &source, &latex) {
                    push_inline_math_spans(
                        &mut self.spans,
                        &latex,
                        self.strong > 0,
                        self.emphasis > 0,
                        self.strikethrough > 0,
                        &self.link,
                    );
                } else {
                    self.write(self.markdown[source].to_owned());
                }
            }
            Event::Rule => {
                self.finish_text();
                self.produce(Item::Rule);
            }
            Event::TaskListMarker(done) => {
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut()
                    && let Some(bullet) = bullets.last_mut()
                    && let Bullet::Point { items } = bullet
                {
                    *bullet = Bullet::Task {
                        items: mem::take(items),
                        done,
                    };
                }
            }
            Event::FootnoteReference(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'a>) {
        // The words before a picture or a new block are not part of it.
        if matches!(
            tag,
            Tag::Image { .. }
                | Tag::Heading { .. }
                | Tag::List(_)
                | Tag::BlockQuote(_)
                | Tag::CodeBlock(_)
                | Tag::HtmlBlock
                | Tag::Table(_)
        ) {
            self.finish_text();
        }

        match tag {
            Tag::Heading { level, .. } => self.heading = Some(level),
            Tag::Strong | Tag::TableHead => self.strong += 1,
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strikethrough => self.strikethrough += 1,
            Tag::Link { dest_url, .. } => {
                self.link = Some(dest_url.into_string());
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                self.image = Some((dest_url.into_string(), title.into_string()));
            }
            Tag::List(start) => self.enter(Scope::List {
                start,
                bullets: Vec::new(),
            }),
            Tag::Item => {
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut() {
                    bullets.push(Bullet::Point { items: Vec::new() });
                }
            }
            Tag::BlockQuote(_) => self.enter(Scope::Quote(Vec::new())),
            Tag::CodeBlock(kind) => {
                let language = match kind {
                    CodeBlockKind::Fenced(language) => {
                        (!language.is_empty()).then(|| language.into_string())
                    }
                    CodeBlockKind::Indented => Some(String::new()),
                };
                self.code = Some((language, String::new()));
            }
            Tag::Table(alignment) => self.stack.push(Scope::Table {
                columns: Vec::with_capacity(alignment.len()),
                alignment,
                current: Vec::new(),
                rows: Vec::new(),
            }),
            Tag::TableRow => {
                if let Some(Scope::Table { rows, .. }) = self.stack.last_mut() {
                    rows.push(Row { cells: Vec::new() });
                }
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Strong | TagEnd::TableHead => self.strong -= 1,
            TagEnd::Emphasis => self.emphasis -= 1,
            TagEnd::Strikethrough => self.strikethrough -= 1,
            TagEnd::Link => self.link = None,
            TagEnd::Paragraph | TagEnd::Item => self.finish_text(),
            TagEnd::Heading(_) => {
                self.finish_text();
                self.heading = None;
            }
            TagEnd::Image => {
                self.show_unclosed();
                let alt = Text::new(mem::take(&mut self.spans));
                if let Some((url, title)) = self.image.take() {
                    self.produce(Item::Image { url, title, alt });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, code)) = self.code.take() {
                    let lines = code
                        .lines()
                        .map(|line| Text::new(vec![self.standard(line.to_owned(), false)]))
                        .collect();
                    self.produce(Item::CodeBlock {
                        language,
                        code,
                        lines,
                    });
                }
            }
            TagEnd::HtmlBlock => {
                let html = mem::take(&mut self.html);
                self.read_html(&html);
                self.finish_text();
            }
            TagEnd::List(_) | TagEnd::BlockQuote(_) if self.deeper > 0 => {
                self.deeper -= 1;
            }
            TagEnd::List(_) | TagEnd::BlockQuote(_) | TagEnd::Table => {
                match self.stack.pop() {
                    Some(Scope::List { start, bullets }) => {
                        self.produce(Item::List { start, bullets });
                    }
                    Some(Scope::Quote(items)) => self.produce(Item::Quote(items)),
                    Some(Scope::Table { columns, rows, .. }) => {
                        self.produce(Item::Table { columns, rows });
                    }
                    None => {}
                }
            }
            TagEnd::TableCell => {
                self.finish_text();
                if let Some(Scope::Table {
                    alignment,
                    columns,
                    rows,
                    current,
                }) = self.stack.last_mut()
                {
                    let cell = mem::take(current);
                    if let Some(alignment) = alignment.get(columns.len()) {
                        columns.push(Column {
                            header: cell,
                            alignment: *alignment,
                        });
                    } else if let Some(row) = rows.last_mut() {
                        row.cells.push(cell);
                    }
                }
            }
            _ => {}
        }
    }

    fn enter(&mut self, scope: Scope) {
        if self.stack.len() < DEEPEST {
            self.stack.push(scope);
        } else {
            self.deeper += 1;
        }
    }

    fn produce(&mut self, item: Item) {
        match self.stack.last_mut() {
            Some(Scope::List { bullets, .. }) => {
                if let Some(bullet) = bullets.last_mut() {
                    bullet.push(item);
                }
            }
            Some(Scope::Quote(items)) => items.push(item),
            Some(Scope::Table { current, .. }) => current.push(item),
            None => self.ready.push_back((item, self.block.0)),
        }
    }

    /// Writes the tags that nothing has closed before the spans they are for
    /// are taken.
    fn show_unclosed(&mut self) {
        for (name, start) in mem::take(&mut self.open).into_iter().rev() {
            // Never closed: the tag is as likely part of the words. What it
            // strikes out may be further down.
            if start < self.spans.len() || !matches!(name.as_str(), "sup" | "sub") {
                let tag = self.standard(format!("<{name}>"), false);
                self.spans.insert(start, tag);
            }
        }
    }

    /// Ends the paragraph or heading being read, without the spaces and line
    /// breaks a picture or a `<br>` leaves at either end.
    fn finish_text(&mut self) {
        const BLANK: [char; 2] = [' ', '\n'];
        self.show_unclosed();
        let mut spans = mem::take(&mut self.spans);
        while let Some(Span::Standard {
            text, code: false, ..
        }) = spans.first_mut()
        {
            let blank = text.len() - text.trim_start_matches(BLANK).len();
            let _ = text.drain(..blank);
            if !text.is_empty() {
                break;
            }
            let _ = spans.remove(0);
        }
        while let Some(Span::Standard {
            text, code: false, ..
        }) = spans.last_mut()
        {
            text.truncate(text.trim_end_matches(BLANK).len());
            if !text.is_empty() {
                break;
            }
            let _ = spans.pop();
        }
        if !spans.is_empty() {
            let text = Text::new(spans);
            self.produce(match self.heading {
                Some(level) => Item::Heading(level, text),
                None => Item::Paragraph(text),
            });
        }
    }

    fn standard(&self, text: String, code: bool) -> Span {
        Span::Standard {
            text,
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strikethrough: self.strikethrough > 0,
            link: self.link.clone(),
            code,
        }
    }

    fn write(&mut self, text: String) {
        let span = self.standard(text, false);
        self.spans.push(span);
    }

    /// Reads the words in a block of HTML, a line for each line that has any.
    /// The tags, the comments and what a page hides are left out.
    fn read_html(&mut self, html: &str) {
        // The spaces and line ends since the last word.
        let mut gap = String::new();
        let mut rest = html;
        while let Some(at) = rest.find('<') {
            self.write_html(&rest[..at], &mut gap);
            rest = &rest[at..];

            let name = tag_name(rest).to_ascii_lowercase();
            let opening = !rest.starts_with("</");
            let tag = tag_end(rest);
            let end = if rest.starts_with("<!--") {
                rest.find("-->").map_or(rest.len(), |at| at + 3)
            } else if opening
                && matches!(name.as_str(), "script" | "style")
                && !tag.is_some_and(|tag| rest[..tag].ends_with("/>"))
            {
                rest.match_indices("</")
                    .find(|(i, _)| tag_name(&rest[*i..]).eq_ignore_ascii_case(&name))
                    .map_or(rest.len(), |(i, _)| i)
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                rest.find('>').map_or(rest.len(), |at| at + 1)
            } else if let Some(tag) = tag
                && !name.is_empty()
                && is_html(&rest[..tag])
            {
                match name.as_str() {
                    "li" if opening => gap = self.list_mark(),
                    "ul" | "ol" => self.read_tag(&name, &rest[..tag]),
                    "br" | "p" | "div" | "li" | "tr" | "dt" | "dd" | "summary" | "h1" | "h2"
                    | "h3" | "h4" | "h5" | "h6" => self.write_html("\n", &mut gap),
                    "td" | "th" if opening => self.write_html(" ", &mut gap),
                    "sup" | "sub" | "del" | "s" | "strike" | "img" | "input" => {
                        // What stands before the words is not part of them.
                        if opening && !gap.is_empty() {
                            self.write(mem::take(&mut gap));
                        }
                        self.read_tag(&name, &rest[..tag]);
                    }
                    _ => {}
                }
                tag
            } else {
                self.write_html("<", &mut gap);
                1
            };
            rest = &rest[end..];
        }
        self.write_html(rest, &mut gap);
    }

    /// Writes words from a block of HTML with the `gap` before them, and keeps
    /// the one after them for the next. A line has none at its ends.
    fn write_html(&mut self, words: &str, gap: &mut String) {
        let mut text = String::new();
        let last = self.spans.last();
        let mut begins = gap.is_empty() && last.is_none_or(|span| span.text().ends_with('\n'));
        for c in with_letters(words).chars() {
            if !c.is_whitespace() {
                text.push_str(&mem::take(gap));
                text.push(c);
                begins = false;
            } else if begins || gap.contains('\n') {
                // The line has no words yet.
            } else if c == '\n' {
                *gap = "\n".to_owned();
            } else {
                gap.push(c);
            }
        }
        if !text.is_empty() {
            self.write(text);
        }
    }

    /// Reads a tag that changes what the words mean, and no other.
    fn read_tag(&mut self, name: &str, tag: &str) {
        let opening = !tag.starts_with("</");
        match name {
            "sup" | "sub" | "del" | "s" | "strike" => {}
            "img" if opening => {
                let Some(url) = attribute(tag, "src") else {
                    return self.write(tag.to_owned());
                };
                self.finish_text();
                let title = attribute(tag, "title").unwrap_or_default();
                let alt = attribute(tag, "alt").unwrap_or_default();
                let alt = Text::new(vec![self.standard(alt, false)]);
                return self.produce(Item::Image { url, title, alt });
            }
            "input" if opening => {
                let kind = attribute(tag, "type").unwrap_or_default();
                if kind.eq_ignore_ascii_case("checkbox") {
                    let done = attribute(tag, "checked").is_some();
                    let mark = if done { '☑' } else { '☐' };
                    // The font of the formulas has both.
                    let mark = [mark, '\u{2009}'].map(|c| (c, Some(MathStyle::Upright)));
                    let marks = self.standard(String::new(), false);
                    self.spans.extend(marks.with_letters(mark.to_vec()));
                }
                return;
            }
            "ul" | "ol" if !opening => {
                let _ = self.lists.pop();
                return;
            }
            "ul" | "ol" => {
                let start = attribute(tag, "start").and_then(|start| start.parse().ok());
                // Letters have no number to show.
                let counts = name == "ol" && attribute(tag, "type").is_none_or(|t| t == "1");
                return self.lists.push(counts.then(|| start.unwrap_or(1)));
            }
            "li" if opening => {
                let mark = self.list_mark();
                return self.write(mark);
            }
            _ => return,
        }
        let strikes = !matches!(name, "sup" | "sub");
        if opening {
            if self.open.len() < DEEPEST_SHIFT {
                self.open.push((name.to_owned(), self.spans.len()));
            } else {
                self.write(tag.to_owned());
            }
            return;
        }
        match self.open.pop_if(|(open, _)| open == name) {
            Some((_, start)) if strikes => {
                for span in &mut self.spans[start..] {
                    let (Span::Standard { strikethrough, .. } | Span::Math { strikethrough, .. }) =
                        span;
                    *strikethrough = true;
                }
            }
            Some((_, start)) => self.shift(name == "sup", start),
            None if strikes => self.write(tag.to_owned()),
            None => {}
        }
    }

    /// A new line with what stands before the next item of the innermost list.
    fn list_mark(&mut self) -> String {
        let inset = "  ".repeat(self.lists.len().clamp(1, DEEPEST_SHIFT) - 1);
        let Some(Some(next)) = self.lists.last_mut() else {
            return format!("\n{inset}• ");
        };
        let number = *next;
        *next = number.saturating_add(1);
        format!("\n{inset}{number}. ")
    }

    /// Ends what a `<sup>` before the span at `start` raises or a `<sub>`
    /// lowers.
    fn shift(&mut self, raised: bool, start: usize) {
        let small: Option<Vec<Span>> = self.spans[start..]
            .iter()
            .map(|span| Some(span.with_letters(shifted(span.text(), raised)?)))
            .collect::<Option<Vec<_>>>()
            .map(|spans| spans.concat());
        // `pK<sub>b</sub>` as a formula writes it, whose `b` is only smaller.
        let small = small.or_else(|| {
            let lower = |c| (c, Some(MathStyle::SubscriptSmallUpright));
            let spans = self.spans[start..].iter();
            let spans = spans.flat_map(|s| s.with_letters(s.text().chars().map(lower).collect()));
            (!raised).then(|| spans.collect())
        });
        let before = self.spans[..start].last().map_or("", Span::text);
        let words: String = self.spans[start..].iter().map(Span::text).collect();
        let is_line = is_small_print(before, &words);
        if let Some(small) = small {
            self.spans.truncate(start);
            self.spans.extend(small);
        } else if !is_line {
            let open = self.standard("^(".to_owned(), false);
            self.spans.insert(start, open);
            self.write(")".to_owned());
        }
    }
}

impl Iterator for Reader<'_> {
    type Item = (Item, usize);

    fn next(&mut self) -> Option<Self::Item> {
        while self.ready.is_empty() {
            let (event, source) = self.events.next()?;
            self.read(event, source);
        }
        self.ready.pop_front()
    }
}

/// The name in an HTML tag such as `<br/>` or `</p>`, empty for anything else.
fn tag_name(tag: &str) -> &str {
    let tag = tag.trim_start_matches('<');
    let tag = tag.strip_prefix('/').unwrap_or(tag);
    if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return "";
    }
    let end = tag.find(|c: char| !c.is_ascii_alphanumeric());
    &tag[..end.unwrap_or(tag.len())]
}

/// Where the tag that `html` begins with ends. A quoted value can hold any
/// letter. `None` when it is no tag, such as the `<` in `a < b`.
fn tag_end(html: &str) -> Option<usize> {
    let mut quote = None;
    let mut before = ' ';
    for (at, c) in html.char_indices().skip(1) {
        match (quote, c) {
            (Some(open), _) if open == c => quote = None,
            (Some(_), _) => {}
            (None, '>') => return Some(at + 1),
            (None, '<') => return None,
            (None, '"' | '\'') if before == '=' => quote = Some(c),
            _ => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    // The quote never ended, so it is a letter like any other.
    let at = 1 + html[1..].find(['<', '>'])?;
    html[at..].starts_with('>').then_some(at + 1)
}

/// What an opening tag gives for `name`, which is empty for a bare `checked`.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag[1 + tag_name(tag).len()..].trim_end_matches(['>', '/']);
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        let end = rest.find(|c: char| c.is_whitespace() || c == '=');
        let (found, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after.trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.strip_prefix(['"', '\'']) {
                Some(quoted) => quoted.split_once(&after[..1])?,
                None => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
            };
        }
        if found.eq_ignore_ascii_case(name) {
            return Some(with_letters(value));
        }
    }
    None
}

/// Whether a tag inside the words is HTML, which is not shown. `x<y and y>z`
/// has the form of a tag too, and there the words are what was meant.
fn is_html(tag: &str) -> bool {
    let name = tag_name(tag).to_ascii_lowercase();
    let is_in = |names: &str| names.split(' ').any(|known| known == name);
    let closes = tag.starts_with("</");
    let rest = tag.get(1 + usize::from(closes) + name.len()..);
    let rest = rest.unwrap_or("");
    if name.is_empty() || rest.starts_with(':') {
        return true;
    }
    if closes {
        return is_in(HTML) || is_in(SVG);
    }
    is_in(HTML) && (name.len() > 1 || has_only_values(rest)) || is_in(SVG) && rest.contains('=')
}

/// Whether what follows the name in a tag is nothing but `name=value` and
/// words that HTML knows without a value.
fn has_only_values(attributes: &str) -> bool {
    let mut bare = String::new();
    let mut quote = None;
    for c in attributes.trim_end_matches(['>', '/']).chars() {
        match quote {
            Some(open) if open == c => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => {
                quote = Some(c);
                bare.push('v');
            }
            None if c == '=' => bare.push_str(" = "),
            None => bare.push(c),
        }
    }
    let mut words = bare.split_whitespace().peekable();
    while let Some(name) = words.next() {
        let whole = match words.next_if_eq(&"=") {
            Some(_) => name != "=" && words.next().is_some_and(|value| value != "="),
            None => ["download", "hidden", "href", "id", "name"]
                .iter()
                .any(|known| name.eq_ignore_ascii_case(known)),
        };
        if !whole {
            return false;
        }
    }
    true
}

const HTML: &str = "\
    a abbr acronym address article aside audio b base bdi bdo big blink blockquote body br \
    button canvas caption center cite code col colgroup data datalist dd del details dfn dialog \
    dir div dl dt em embed fieldset figcaption figure font footer form frame frameset h1 h2 h3 \
    h4 h5 h6 head header hgroup hr html i iframe img input ins kbd label legend li link main map \
    mark marquee menu meta meter nav nobr noscript object ol optgroup option output p param \
    picture pre progress q rp rt ruby s samp script search section select slot small source span \
    strike strong style sub summary sup svg table tbody td template textarea tfoot th thead time \
    title tr track tt u ul var video wbr math mfrac mi mn mo mover mrow mspace msqrt mstyle msub \
    msubsup msup mtable mtd mtext mtr munder munderover semantics annotation";

/// Parts of a drawing, which are words to fill in as well: `<path>`.
const SVG: &str = "\
    g path rect circle ellipse line polyline polygon text tspan textpath defs use symbol marker \
    mask pattern clippath lineargradient radialgradient stop filter image foreignobject desc \
    animate animatetransform";

/// The words with the letters that HTML writes as names.
fn with_letters(words: &str) -> String {
    let mut text = words.to_owned();
    for (name, letter) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ] {
        text = text.replace(name, letter);
    }
    text
}

/// Whether the words of a `<sup>` or `<sub>` are a line set small and not the
/// power or index of what stands `before` them.
fn is_small_print(before: &str, words: &str) -> bool {
    words.trim().contains(char::is_whitespace)
        && before.chars().next_back().is_none_or(char::is_whitespace)
}

/// The words of a `<sup>` or `<sub>` in small letters, unless one has none.
/// Those that few fonts have come with the style that formulas use for them.
fn shifted(words: &str, raised: bool) -> Option<Vec<(char, Option<MathStyle>)>> {
    words
        .chars()
        .map(|c| match c {
            ' ' | '\n' | ',' | '.' | '[' | ']' | '–' => Some((c, None)),
            '*' | '†' | '‡' | '′' | '°' | '®' | '™' if raised => Some((c, None)),
            _ if raised => {
                let style = c.is_ascii_alphabetic().then_some(match c {
                    'i' | 'n' => MathStyle::Upright,
                    // The font of the formulas has not all of the others.
                    _ => MathStyle::SubscriptTimes,
                });
                Some((superscript_char(c)?, style))
            }
            _ => subscript_digit_char(c).map(|c| (c, None)).or_else(|| {
                let (c, style) = subscript_serif_char(c)?;
                Some((c, Some(style)))
            }),
        })
        .collect()
}

/// Conservative guard that distinguishes genuine inline LaTeX math from
/// everyday dollar amounts (`$5 and $10`, `$5–$10`, `US$5`) and shell
/// variables (`$HOME and $PATH`).
fn is_real_inline_math(markdown: &str, source: &Range<usize>, content: &str) -> bool {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return false;
    }
    let bytes = markdown.as_bytes();
    // Opening `$` immediately preceded by a letter/digit (e.g. `US$5`).
    if source.start > 0 && bytes[source.start - 1].is_ascii_alphanumeric() {
        return false;
    }
    // Closing `$` immediately followed by a digit (e.g. `$5–$10`, `$5.00/$10.00`).
    if bytes.get(source.end).is_some_and(u8::is_ascii_digit) {
        return false;
    }
    // Purely numeric/punctuation content (e.g. `$5$`, `$1,200.00$`).
    if trimmed
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' '))
    {
        return false;
    }
    let has_math_cue = trimmed
        .chars()
        .any(|c| matches!(c, '\\' | '^' | '_' | '=' | '+' | '*' | '<' | '>' | '{' | '}' | '|'));
    if !has_math_cue {
        // Currency phrases like `$5 and $10` or `$5–$10`.
        if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        // Env-var phrases like `$HOME and $PATH` (multi-word prose without operators).
        if trimmed.contains(char::is_whitespace) {
            return false;
        }
    }
    true
}

fn superscript_char(ch: char) -> Option<char> {
    Some(match ch {
        '0' => '⁰',
        '1' => '¹',
        '2' => '²',
        '3' => '³',
        '4' => '⁴',
        '5' => '⁵',
        '6' => '⁶',
        '7' => '⁷',
        '8' => '⁸',
        '9' => '⁹',
        '+' => '⁺',
        '-' | '−' => '⁻',
        '=' => '⁼',
        '(' => '⁽',
        ')' => '⁾',
        'n' => 'ⁿ',
        'i' => 'ⁱ',
        'a' => 'ᵃ',
        'b' => 'ᵇ',
        'c' => 'ᶜ',
        'd' => 'ᵈ',
        'e' => 'ᵉ',
        'f' => 'ᶠ',
        'g' => 'ᵍ',
        'h' => 'ʰ',
        'j' => 'ʲ',
        'k' => 'ᵏ',
        'l' => 'ˡ',
        'm' => 'ᵐ',
        'o' => 'ᵒ',
        'p' => 'ᵖ',
        'r' => 'ʳ',
        's' => 'ˢ',
        't' => 'ᵗ',
        'u' => 'ᵘ',
        'v' => 'ᵛ',
        'w' => 'ʷ',
        'x' => 'ˣ',
        'y' => 'ʸ',
        'z' => 'ᶻ',
        _ => return None,
    })
}

fn subscript_digit_char(ch: char) -> Option<char> {
    Some(match ch {
        '0' => '₀',
        '1' => '₁',
        '2' => '₂',
        '3' => '₃',
        '4' => '₄',
        '5' => '₅',
        '6' => '₆',
        '7' => '₇',
        '8' => '₈',
        '9' => '₉',
        '+' => '₊',
        '-' | '−' => '₋',
        '=' => '₌',
        '(' => '₍',
        ')' => '₎',
        _ => return None,
    })
}

fn latex_symbol(cmd: &str) -> Option<(&'static str, bool)> {
    // Returns (unicode_text, is_italic_variable)
    Some(match cmd {
        // Lowercase Greek (italic in TeX)
        "alpha" => ("α", true),
        "beta" => ("β", true),
        "gamma" => ("γ", true),
        "delta" => ("δ", true),
        "epsilon" | "varepsilon" => ("ε", true),
        "zeta" => ("ζ", true),
        "eta" => ("η", true),
        "theta" | "vartheta" => ("θ", true),
        "iota" => ("ι", true),
        "kappa" => ("κ", true),
        "lambda" => ("λ", true),
        "mu" => ("μ", true),
        "nu" => ("ν", true),
        "xi" => ("ξ", true),
        "pi" | "varpi" => ("π", true),
        "rho" | "varrho" => ("ρ", true),
        "sigma" | "varsigma" => ("σ", true),
        "tau" => ("τ", true),
        "upsilon" => ("υ", true),
        "phi" | "varphi" => ("φ", true),
        "chi" => ("χ", true),
        "psi" => ("ψ", true),
        "omega" => ("ω", true),
        // Uppercase Greek (upright in TeX)
        "Gamma" => ("Γ", false),
        "Delta" => ("Δ", false),
        "Theta" => ("Θ", false),
        "Lambda" => ("Λ", false),
        "Xi" => ("Ξ", false),
        "Pi" => ("Π", false),
        "Sigma" => ("Σ", false),
        "Upsilon" => ("Υ", false),
        "Phi" => ("Φ", false),
        "Psi" => ("Ψ", false),
        "Omega" => ("Ω", false),
        // Relations, operators & symbols
        "le" | "leq" => (" ≤ ", false),
        "ge" | "geq" => (" ≥ ", false),
        "ne" | "neq" => (" ≠ ", false),
        "approx" => (" ≈ ", false),
        "equiv" => (" ≡ ", false),
        "sim" => (" ∼ ", false),
        "times" => (" × ", false),
        "cdot" => (" · ", false),
        "div" => (" ÷ ", false),
        "pm" => (" ± ", false),
        "mp" => (" ∓ ", false),
        "to" | "rightarrow" => (" → ", false),
        "leftarrow" => (" ← ", false),
        "leftrightarrow" => (" ↔ ", false),
        "Rightarrow" | "implies" => (" ⇒ ", false),
        "Leftarrow" => (" ⇐ ", false),
        "Leftrightarrow" | "iff" => (" ⇔ ", false),
        "mapsto" => (" ↦ ", false),
        "infty" => ("∞", false),
        "sum" => ("∑", false),
        "prod" => ("∏", false),
        "int" => ("∫", false),
        "partial" => ("∂", false),
        "nabla" => ("∇", false),
        "in" => (" ∈ ", false),
        "notin" => (" ∉ ", false),
        "subset" => (" ⊂ ", false),
        "subseteq" => (" ⊆ ", false),
        "supset" => (" ⊃ ", false),
        "supseteq" => (" ⊇ ", false),
        "cup" => (" ∪ ", false),
        "cap" => (" ∩ ", false),
        "forall" => ("∀", false),
        "exists" => ("∃", false),
        "neg" | "lnot" => ("¬", false),
        "land" | "wedge" => (" ∧ ", false),
        "lor" | "vee" => (" ∨ ", false),
        "circ" => ("∘", false),
        "degree" => ("°", false),
        "prime" => ("′", false),
        "dots" | "ldots" => ("…", false),
        "cdots" => ("⋯", false),
        "ell" => ("ℓ", true),
        "hbar" => ("ℏ", false),
        "emptyset" | "varnothing" => ("∅", false),
        "propto" => (" ∝ ", false),
        // Upright functions
        "sin" => ("sin", false),
        "cos" => ("cos", false),
        "tan" => ("tan", false),
        "cot" => ("cot", false),
        "sec" => ("sec", false),
        "csc" => ("csc", false),
        "arcsin" => ("arcsin", false),
        "arccos" => ("arccos", false),
        "arctan" => ("arctan", false),
        "sinh" => ("sinh", false),
        "cosh" => ("cosh", false),
        "tanh" => ("tanh", false),
        "log" => ("log", false),
        "ln" => ("ln", false),
        "exp" => ("exp", false),
        "lim" => ("lim", false),
        "max" => ("max", false),
        "min" => ("min", false),
        "sup" => ("sup", false),
        "inf" => ("inf", false),
        "det" => ("det", false),
        "dim" => ("dim", false),
        "gcd" => ("gcd", false),
        "mod" | "bmod" | "pmod" => (" mod ", false),
        // Spacing & sizing no-ops
        "left" | "right" | "big" | "Big" | "bigg" | "Bigg" => ("", false),
        "," | ";" | ":" | "!" | "quad" | "qquad" => (" ", false),
        _ => return None,
    })
}

fn read_brace_group(chars: &[char], idx: &mut usize) -> Option<String> {
    while *idx < chars.len() && chars[*idx].is_whitespace() {
        *idx += 1;
    }
    if *idx >= chars.len() {
        return None;
    }
    if chars[*idx] == '{' {
        *idx += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while *idx < chars.len() {
            let c = chars[*idx];
            *idx += 1;
            if c == '{' {
                depth += 1;
                out.push(c);
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some(out);
                }
                out.push(c);
            } else {
                out.push(c);
            }
        }
        None
    } else {
        let c = chars[*idx];
        *idx += 1;
        Some(c.to_string())
    }
}

const THIN_SPACE: &str = "\u{2009}";

/// A whole number or a single letter: a part of a fraction that cannot be
/// taken for more or less than it is.
fn is_one(part: &str) -> bool {
    let mut chars = part.chars();
    match (chars.next(), chars.next()) {
        (Some(only), None) => only.is_alphanumeric(),
        (Some(_), _) => part.bytes().all(|b| b.is_ascii_digit()),
        _ => false,
    }
}

/// Whether a power or an index follows, as `^2` or as a letter that is
/// already raised: `\text{²}`.
fn has_power(rest: &[char]) -> bool {
    let start = rest.iter().take_while(|c| c.is_whitespace()).count();
    match &rest[start..] {
        ['^' | '_', ..] => true,
        ['\\', 't', 'e', 'x', 't', '{', raised, ..] => !raised.is_ascii() || *raised == '*',
        _ => false,
    }
}

/// The raised `n` of `\sqrt[n]{x}`, empty for a square root.
fn read_root_index(chars: &[char], idx: &mut usize) -> Option<String> {
    let start = *idx + chars[*idx..].iter().take_while(|c| c.is_whitespace()).count();
    if chars.get(start) != Some(&'[') {
        return Some(String::new());
    }
    let end = start + chars[start..].iter().position(|c| *c == ']')?;
    *idx = end + 1;
    chars[start + 1..end]
        .iter()
        .map(|c| superscript_char(*c))
        .collect()
}

fn subscript_serif_char(ch: char) -> Option<(char, MathStyle)> {
    Some(match ch {
        'i' => ('ᵢ', MathStyle::SubscriptCharter),
        'a' => ('ₐ', MathStyle::SubscriptTimes),
        'e' => ('ₑ', MathStyle::SubscriptTimes),
        'o' => ('ₒ', MathStyle::SubscriptTimes),
        'x' => ('ₓ', MathStyle::SubscriptTimes),
        _ => return None,
    })
}

/// Converts simple inline LaTeX into `(text, MathStyle)` segments;
/// returns `None` for complex environments/unknown commands so the caller
/// shows an honest inline-code span instead.
fn convert_inline_latex(src: &str) -> Option<Vec<(String, MathStyle)>> {
    convert_nested_latex(src, 0)
}

/// Each level of braces is another call. No formula in a note comes near
/// the limit, and one built to go deeper would use up the stack.
const DEEPEST_MATH: usize = 16;

fn convert_nested_latex(src: &str, depth: usize) -> Option<Vec<(String, MathStyle)>> {
    if depth > DEEPEST_MATH {
        return None;
    }
    if src.contains("\\begin") || src.contains("\\overset") || src.contains("\\underset") {
        return None;
    }
    let chars: Vec<char> = src.trim().chars().collect();
    let mut out: Vec<(String, MathStyle)> = Vec::new();
    // The last letter so far, and whether it ends a fraction or root that
    // what follows would seem to belong to.
    let before = Cell::new(' ');
    let apart = Cell::new(false);
    let mut push_style = |text: &str, style: MathStyle| {
        let Some(last) = text.chars().last() else {
            return;
        };
        before.set(last);
        let joins = |c: char| c.is_alphanumeric() || matches!(c, '(' | '[' | '√');
        let text = if apart.take() && text.starts_with(joins) {
            &format!("{THIN_SPACE}{text}")
        } else {
            text
        };
        if let Some(last) = out.last_mut()
            && last.1 == style
        {
            last.0.push_str(text);
        } else {
            out.push((text.to_owned(), style));
        }
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            i += 1;
            if i >= chars.len() {
                return None;
            }
            if !chars[i].is_ascii_alphabetic() {
                let sym = chars[i];
                i += 1;
                match sym {
                    ',' | ';' | ':' | ' ' => push_style(THIN_SPACE, MathStyle::Upright),
                    '!' => {}
                    '{' | '}' | '%' | '$' | '_' | '#' => {
                        push_style(&sym.to_string(), MathStyle::Upright)
                    }
                    _ => return None,
                }
                continue;
            }
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let cmd: String = chars[start..i].iter().collect();
            match cmd.as_str() {
                "frac" => {
                    let num = read_brace_group(&chars, &mut i)?;
                    let den = read_brace_group(&chars, &mut i)?;
                    if num.contains("\\frac") || den.contains("\\frac") {
                        return None;
                    }
                    let num_segs = convert_nested_latex(&num, depth + 1)?;
                    let den_segs = convert_nested_latex(&den, depth + 1)?;
                    let plain = |segs: &[(String, MathStyle)]| -> String {
                        segs.iter().map(|(s, _)| s.as_str()).collect()
                    };
                    let follows = before.get().is_alphanumeric() || before.get() == ')';
                    let num_plain = plain(&num_segs);
                    let top = num_plain.strip_prefix('−').filter(|_| !follows);
                    let short =
                        is_one(top.unwrap_or(&num_plain)) && is_one(&plain(&den_segs));
                    let (open, slash, close) = if short {
                        ("", "⁄", "")
                    } else {
                        ("(", ")/(", ")")
                    };
                    let power = has_power(&chars[i..]);
                    if power {
                        push_style("(", MathStyle::Upright);
                    } else if short && follows {
                        push_style(THIN_SPACE, MathStyle::Upright);
                    }
                    push_style(open, MathStyle::Upright);
                    for (s, st) in num_segs {
                        push_style(&s, st);
                    }
                    push_style(slash, MathStyle::Upright);
                    for (s, st) in den_segs {
                        push_style(&s, st);
                    }
                    push_style(close, MathStyle::Upright);
                    if power {
                        push_style(")", MathStyle::Upright);
                    }
                    apart.set(short && !power);
                }
                "sqrt" => {
                    let index = read_root_index(&chars, &mut i)?;
                    let inner = read_brace_group(&chars, &mut i)?;
                    let segs = convert_nested_latex(&inner, depth + 1)?;
                    let short = segs.iter().map(|(s, _)| s.chars().count()).sum::<usize>() <= 1;
                    let power = has_power(&chars[i..]);
                    if power {
                        push_style("(", MathStyle::Upright);
                    }
                    if !index.is_empty() && before.get().is_alphanumeric() {
                        push_style(THIN_SPACE, MathStyle::Upright);
                    }
                    push_style(&index, MathStyle::Upright);
                    push_style(if short { "√" } else { "√(" }, MathStyle::Upright);
                    for (s, st) in segs {
                        push_style(&s, st);
                    }
                    push_style(if short { "" } else { ")" }, MathStyle::Upright);
                    if power {
                        push_style(")", MathStyle::Upright);
                    }
                    apart.set(short && !power);
                }
                "mathbb" => {
                    let inner = read_brace_group(&chars, &mut i)?;
                    for ch in inner.chars() {
                        let mapped = match ch {
                            'R' => "ℝ",
                            'N' => "ℕ",
                            'Z' => "ℤ",
                            'Q' => "ℚ",
                            'C' => "ℂ",
                            'P' => "ℙ",
                            'E' => "𝔼",
                            _ => return None,
                        };
                        push_style(mapped, MathStyle::Upright);
                    }
                }
                "text" | "mathrm" | "operatorname" => {
                    let inner = read_brace_group(&chars, &mut i)?;
                    push_style(&inner, MathStyle::Upright);
                }
                _ => {
                    let (text, italic) = latex_symbol(&cmd)?;
                    push_style(
                        text,
                        if italic {
                            MathStyle::Italic
                        } else {
                            MathStyle::Upright
                        },
                    );
                }
            }
        } else if c == '^' || c == '_' {
            let is_sup = c == '^';
            i += 1;
            let group = read_brace_group(&chars, &mut i)?;
            let inner_segs = if group.contains('\\') {
                convert_nested_latex(&group, depth + 1)?
            } else {
                group
                    .chars()
                    .map(|ch| {
                        let txt = if ch == '-' {
                            "−".to_owned()
                        } else {
                            ch.to_string()
                        };
                        let st = if ch.is_ascii_alphabetic() {
                            MathStyle::Italic
                        } else {
                            MathStyle::Upright
                        };
                        (txt, st)
                    })
                    .collect()
            };
            let inner_plain: String = inner_segs.iter().map(|(s, _)| s.as_str()).collect();
            if is_sup {
                let mapped: Option<String> =
                    inner_plain.chars().map(superscript_char).collect();
                match mapped {
                    Some(s) if !s.is_empty() => push_style(&s, MathStyle::Upright),
                    _ => {
                        push_style("^(", MathStyle::Upright);
                        for (s, st) in inner_segs {
                            push_style(&s, st);
                        }
                        push_style(")", MathStyle::Upright);
                    }
                }
            } else {
                let lowered: Option<Vec<(char, MathStyle)>> = inner_plain
                    .chars()
                    .map(|ch| {
                        subscript_digit_char(ch)
                            .map(|c| (c, MathStyle::Upright))
                            .or_else(|| subscript_serif_char(ch))
                    })
                    .collect();
                match lowered {
                    Some(pairs) if !pairs.is_empty() => {
                        for (ch, st) in pairs {
                            push_style(&ch.to_string(), st);
                        }
                    }
                    _ => {
                        for (s, st) in inner_segs {
                            let sub_st = if st == MathStyle::Italic {
                                MathStyle::SubscriptSmallItalic
                            } else {
                                MathStyle::SubscriptSmallUpright
                            };
                            push_style(&s, sub_st);
                        }
                    }
                }
            }
        } else if c == '{' || c == '}' {
            i += 1;
        } else if c == '-' {
            i += 1;
            push_style("−", MathStyle::Upright);
        } else if c.is_ascii_alphabetic() {
            i += 1;
            push_style(&c.to_string(), MathStyle::Italic);
        } else {
            i += 1;
            push_style(&c.to_string(), MathStyle::Upright);
        }
    }
    Some(out)
}

fn push_inline_math_spans(
    spans: &mut Vec<Span>,
    latex: &str,
    strong: bool,
    emphasis: bool,
    strikethrough: bool,
    link: &Option<Uri>,
) {
    match convert_inline_latex(latex) {
        Some(segments) if !segments.is_empty() => {
            for (text, math_style) in segments {
                let math_style = if emphasis && math_style == MathStyle::Upright {
                    MathStyle::Italic
                } else {
                    math_style
                };
                spans.push(Span::Math {
                    text,
                    strong,
                    math_style,
                    strikethrough,
                    link: link.clone(),
                });
            }
        }
        _ => {
            spans.push(Span::Standard {
                text: latex.trim().to_owned(),
                strong,
                emphasis,
                strikethrough,
                link: link.clone(),
                code: true,
            });
        }
    }
}

/// Configuration controlling Markdown rendering in [`view`].
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// The base text size.
    pub text_size: Pixels,
    /// The text size of level 1 heading.
    pub h1_size: Pixels,
    /// The text size of level 2 heading.
    pub h2_size: Pixels,
    /// The text size of level 3 heading.
    pub h3_size: Pixels,
    /// The text size of level 4 heading.
    pub h4_size: Pixels,
    /// The text size of level 5 heading.
    pub h5_size: Pixels,
    /// The text size of level 6 heading.
    pub h6_size: Pixels,
    /// The text size used in code blocks.
    pub code_size: Pixels,
    /// The spacing to be used between elements.
    pub spacing: Pixels,
    /// The styling of the Markdown.
    pub style: Style,
}

impl Settings {
    /// Creates new [`Settings`] with default text size and the given [`Style`].
    pub fn with_style(style: impl Into<Style>) -> Self {
        Self::with_text_size(16, style)
    }

    /// Creates new [`Settings`] with the given base text size in [`Pixels`].
    ///
    /// Heading levels will be adjusted automatically. Specifically,
    /// the first level will be twice the base size, and then every level
    /// after that will be 25% smaller.
    pub fn with_text_size(
        text_size: impl Into<Pixels>,
        style: impl Into<Style>,
    ) -> Self {
        let text_size = text_size.into();

        Self {
            text_size,
            h1_size: text_size * 2.0,
            h2_size: text_size * 1.75,
            h3_size: text_size * 1.5,
            h4_size: text_size * 1.25,
            h5_size: text_size,
            h6_size: text_size,
            code_size: text_size * 0.75,
            spacing: text_size * 0.875,
            style: style.into(),
        }
    }
}

impl From<&Theme> for Settings {
    fn from(theme: &Theme) -> Self {
        Self::with_style(Style::from(theme))
    }
}

impl From<Theme> for Settings {
    fn from(theme: Theme) -> Self {
        Self::with_style(Style::from(theme))
    }
}

/// The text styling of some Markdown rendering in [`view`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// The [`Font`] to be applied to basic text.
    pub font: Font,
    /// The [`Highlight`] to be applied to the background of inline code.
    pub inline_code_highlight: Highlight,
    /// The [`Padding`] to be applied to the background of inline code.
    pub inline_code_padding: Padding,
    /// The [`Color`] to be applied to inline code.
    pub inline_code_color: Color,
    /// The [`Font`] to be applied to inline code.
    pub inline_code_font: Font,
    /// The [`Font`] to be applied to code blocks.
    pub code_block_font: Font,
    /// The [`Color`] to be applied to links.
    pub link_color: Color,
}

impl Style {
    /// Creates a new [`Style`] from the given [`theme::Palette`].
    pub fn from_palette(palette: theme::Palette) -> Self {
        Self {
            font: Font::default(),
            inline_code_padding: padding::left(1).right(1),
            inline_code_highlight: Highlight {
                background: color!(0x111111).into(),
                border: border::rounded(4),
            },
            inline_code_color: Color::WHITE,
            inline_code_font: Font::MONOSPACE,
            code_block_font: Font::MONOSPACE,
            link_color: palette.primary,
        }
    }
}

impl From<theme::Palette> for Style {
    fn from(palette: theme::Palette) -> Self {
        Self::from_palette(palette)
    }
}

impl From<&Theme> for Style {
    fn from(theme: &Theme) -> Self {
        Self::from_palette(theme.palette())
    }
}

impl From<Theme> for Style {
    fn from(theme: Theme) -> Self {
        Self::from_palette(theme.palette())
    }
}

/// Display a bunch of Markdown items.
///
/// You can obtain the items with [`parse`].
///
/// # Example
/// ```no_run
/// # mod iced { pub mod widget { pub use iced_widget::*; } pub use iced_widget::Renderer; pub use iced_widget::core::*; }
/// # pub type Element<'a, Message> = iced_widget::core::Element<'a, Message, iced_widget::Theme, iced_widget::Renderer>;
/// #
/// use iced::widget::markdown;
/// use iced::Theme;
///
/// struct State {
///    markdown: Vec<markdown::Item>,
/// }
///
/// enum Message {
///     LinkClicked(markdown::Uri),
/// }
///
/// impl State {
///     pub fn new() -> Self {
///         Self {
///             markdown: markdown::parse("This is some **Markdown**!").collect(),
///         }
///     }
///
///     fn view(&self) -> Element<'_, Message> {
///         markdown::view(&self.markdown, Theme::TokyoNight)
///             .map(Message::LinkClicked)
///             .into()
///     }
///
///     fn update(state: &mut State, message: Message) {
///         match message {
///             Message::LinkClicked(url) => {
///                 println!("The following url was clicked: {url}");
///             }
///         }
///     }
/// }
/// ```
pub fn view<'a, Theme, Renderer>(
    items: impl IntoIterator<Item = &'a Item>,
    settings: impl Into<Settings>,
) -> Element<'a, Uri, Theme, Renderer>
where
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    view_with(items, settings, &DefaultViewer)
}

/// Runs [`view`] but with a custom [`Viewer`] to turn an [`Item`] into
/// an [`Element`].
///
/// This is useful if you want to customize the look of certain Markdown
/// elements.
pub fn view_with<'a, Message, Theme, Renderer>(
    items: impl IntoIterator<Item = &'a Item>,
    settings: impl Into<Settings>,
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    let settings = settings.into();

    let blocks = items
        .into_iter()
        .enumerate()
        .map(|(i, item_)| item(viewer, settings, item_, i));

    Element::new(column(blocks).spacing(settings.spacing))
}

/// Displays an [`Item`] using the given [`Viewer`].
pub fn item<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    item: &'a Item,
    index: usize,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    match item {
        Item::Image { url, title, alt } => {
            viewer.image(settings, url, title, alt)
        }
        Item::Heading(level, text) => {
            viewer.heading(settings, level, text, index)
        }
        Item::Paragraph(text) => viewer.paragraph(settings, text),
        Item::CodeBlock {
            language,
            code,
            lines,
        } => viewer.code_block(settings, language.as_deref(), code, lines),
        Item::List {
            start: None,
            bullets,
        } => viewer.unordered_list(settings, bullets),
        Item::List {
            start: Some(start),
            bullets,
        } => viewer.ordered_list(settings, *start, bullets),
        Item::Quote(quote) => viewer.quote(settings, quote),
        Item::Rule => viewer.rule(settings),
        Item::Table { columns, rows } => viewer.table(settings, columns, rows),
        Item::DisplayMath(source) => viewer.display_math(settings, source),
    }
}

/// Displays a heading using the default look.
pub fn heading<'a, Message, Theme, Renderer>(
    settings: Settings,
    level: &'a HeadingLevel,
    text: &'a Text,
    index: usize,
    on_link_click: impl Fn(Uri) -> Message + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    let Settings {
        h1_size,
        h2_size,
        h3_size,
        h4_size,
        h5_size,
        h6_size,
        text_size,
        ..
    } = settings;

    container(
        rich_text(text.spans(settings.style))
            .on_link_click(on_link_click)
            .size(match level {
                pulldown_cmark::HeadingLevel::H1 => h1_size,
                pulldown_cmark::HeadingLevel::H2 => h2_size,
                pulldown_cmark::HeadingLevel::H3 => h3_size,
                pulldown_cmark::HeadingLevel::H4 => h4_size,
                pulldown_cmark::HeadingLevel::H5 => h5_size,
                pulldown_cmark::HeadingLevel::H6 => h6_size,
            }),
    )
    .padding(padding::top(if index > 0 {
        text_size / 2.0
    } else {
        Pixels::ZERO
    }))
    .into()
}

/// Displays a paragraph using the default look.
pub fn paragraph<'a, Message, Theme, Renderer>(
    settings: Settings,
    text: &Text,
    on_link_click: impl Fn(Uri) -> Message + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    rich_text(text.spans(settings.style))
        .size(settings.text_size)
        .on_link_click(on_link_click)
        .into()
}

/// Displays an unordered list using the default look and
/// calling the [`Viewer`] for each bullet point item.
pub fn unordered_list<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    bullets: &'a [Bullet],
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    column(bullets.iter().map(|bullet| {
        row![
            match bullet {
                Bullet::Point { .. } => {
                    text("•").size(settings.text_size).into()
                }
                Bullet::Task { done, .. } => task_box(settings, *done),
            },
            view_with(
                bullet.items(),
                Settings {
                    spacing: settings.spacing * 0.6,
                    ..settings
                },
                viewer,
            )
        ]
        .spacing(settings.spacing)
        .into()
    }))
    .spacing(settings.spacing * 0.75)
    .padding([0.0, settings.spacing.0])
    .into()
}

fn task_box<'a, Message, Theme, Renderer>(
    settings: Settings,
    done: bool,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    container(checkbox(done).size(settings.text_size))
        .center_y(text::LineHeight::default().to_absolute(settings.text_size))
        .into()
}

/// Displays an ordered list using the default look and
/// calling the [`Viewer`] for each numbered item.
pub fn ordered_list<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    start: u64,
    bullets: &'a [Bullet],
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    let digits = ((start + bullets.len() as u64).max(1) as f32)
        .log10()
        .ceil();

    column(bullets.iter().enumerate().map(|(i, bullet)| {
        let words = view_with(
            bullet.items(),
            Settings {
                spacing: settings.spacing * 0.6,
                ..settings
            },
            viewer,
        );
        row![
            crate::Text::new(format!("{}.", i as u64 + start))
                .size(settings.text_size)
                .align_x(alignment::Horizontal::Right)
                .width(settings.text_size * ((digits / 2.0).ceil() + 1.0)),
            match bullet {
                Bullet::Point { .. } => words,
                Bullet::Task { done, .. } => row![task_box(settings, *done), words]
                    .spacing(settings.spacing)
                    .into(),
            }
        ]
        .spacing(settings.spacing)
        .into()
    }))
    .spacing(settings.spacing * 0.75)
    .into()
}

/// Displays a code block using the default look.
pub fn code_block<'a, Message, Theme, Renderer>(
    settings: Settings,
    lines: &'a [Text],
    on_link_click: impl Fn(Uri) -> Message + Clone + 'a,
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    container(
        scrollable(
            container(column(lines.iter().map(|line| {
                rich_text(line.spans(settings.style))
                    .on_link_click(on_link_click.clone())
                    .font(settings.style.code_block_font)
                    .size(settings.code_size)
                    .into()
            })))
            .padding(settings.code_size),
        )
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::default()
                .width(settings.code_size / 2)
                .scroller_width(settings.code_size / 2),
        )),
    )
    .width(Length::Fill)
    .padding(settings.code_size / 4)
    .class(Theme::code_block())
    .into()
}

/// Displays a quote using the default look.
pub fn quote<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    contents: &'a [Item],
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    row![
        rule::vertical(4),
        column(
            contents
                .iter()
                .enumerate()
                .map(|(i, content)| item(viewer, settings, content, i)),
        )
        .spacing(settings.spacing.0),
    ]
    .height(Length::Shrink)
    .spacing(settings.spacing.0)
    .into()
}

/// Displays a rule using the default look.
pub fn rule<'a, Message, Theme, Renderer>()
-> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    rule::horizontal(2).into()
}

/// Displays a table using the default look.
pub fn table<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    columns: &'a [Column],
    rows: &'a [Row],
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    use crate::table;

    let table = table(
        columns.iter().enumerate().map(move |(i, column)| {
            table::column(
                items(viewer, settings, &column.header),
                move |row: &Row| {
                    if let Some(cells) = row.cells.get(i) {
                        items(viewer, settings, cells)
                    } else {
                        text("").into()
                    }
                },
            )
            .align_x(match column.alignment {
                pulldown_cmark::Alignment::None
                | pulldown_cmark::Alignment::Left => {
                    alignment::Horizontal::Left
                }
                pulldown_cmark::Alignment::Center => {
                    alignment::Horizontal::Center
                }
                pulldown_cmark::Alignment::Right => {
                    alignment::Horizontal::Right
                }
            })
        }),
        rows,
    )
    .padding_x(settings.spacing.0)
    .padding_y(settings.spacing.0 / 2.0)
    .separator_x(0);

    scrollable(table)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::default(),
        ))
        .spacing(settings.spacing.0 / 2.0)
        .into()
}

/// Displays a column of items with the default look.
pub fn items<'a, Message, Theme, Renderer>(
    viewer: &impl Viewer<'a, Message, Theme, Renderer>,
    settings: Settings,
    items: &'a [Item],
) -> Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    column(
        items
            .iter()
            .enumerate()
            .map(|(i, content)| item(viewer, settings, content, i)),
    )
    .spacing(settings.spacing.0)
    .into()
}

/// A view strategy to display a Markdown [`Item`].
pub trait Viewer<'a, Message, Theme = crate::Theme, Renderer = crate::Renderer>
where
    Self: Sized + 'a,
    Message: 'a,
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    /// Produces a message when a link is clicked with the given [`Uri`].
    fn on_link_click(url: Uri) -> Message;

    /// Displays an image.
    ///
    /// By default, it will show a container with the image title.
    fn image(
        &self,
        settings: Settings,
        url: &'a Uri,
        title: &'a str,
        alt: &Text,
    ) -> Element<'a, Message, Theme, Renderer> {
        let _url = url;
        let _title = title;

        container(
            rich_text(alt.spans(settings.style))
                .on_link_click(Self::on_link_click),
        )
        .padding(settings.spacing.0)
        .class(Theme::code_block())
        .into()
    }

    /// Displays a heading.
    ///
    /// By default, it calls [`heading`].
    fn heading(
        &self,
        settings: Settings,
        level: &'a HeadingLevel,
        text: &'a Text,
        index: usize,
    ) -> Element<'a, Message, Theme, Renderer> {
        heading(settings, level, text, index, Self::on_link_click)
    }

    /// Displays a paragraph.
    ///
    /// By default, it calls [`paragraph`].
    fn paragraph(
        &self,
        settings: Settings,
        text: &Text,
    ) -> Element<'a, Message, Theme, Renderer> {
        paragraph(settings, text, Self::on_link_click)
    }

    /// Displays a code block.
    ///
    /// By default, it calls [`code_block`].
    fn code_block(
        &self,
        settings: Settings,
        language: Option<&'a str>,
        code: &'a str,
        lines: &'a [Text],
    ) -> Element<'a, Message, Theme, Renderer> {
        let _language = language;
        let _code = code;

        code_block(settings, lines, Self::on_link_click)
    }

    /// Displays an unordered list.
    ///
    /// By default, it calls [`unordered_list`].
    fn unordered_list(
        &self,
        settings: Settings,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message, Theme, Renderer> {
        unordered_list(self, settings, bullets)
    }

    /// Displays an ordered list.
    ///
    /// By default, it calls [`ordered_list`].
    fn ordered_list(
        &self,
        settings: Settings,
        start: u64,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message, Theme, Renderer> {
        ordered_list(self, settings, start, bullets)
    }

    /// Displays a quote.
    ///
    /// By default, it calls [`quote`].
    fn quote(
        &self,
        settings: Settings,
        contents: &'a [Item],
    ) -> Element<'a, Message, Theme, Renderer> {
        quote(self, settings, contents)
    }

    /// Displays a block display-math equation (`$$…$$`).
    fn display_math(
        &self,
        settings: Settings,
        source: &'a str,
    ) -> Element<'a, Message, Theme, Renderer> {
        container(
            text(source)
                .font(settings.style.code_block_font)
                .size(settings.text_size),
        )
        .width(Length::Fill)
        .align_x(alignment::Horizontal::Center)
        .padding(settings.spacing.0)
        .into()
    }

    /// Displays a rule.
    ///
    /// By default, it calls [`rule`](self::rule()).
    fn rule(
        &self,
        _settings: Settings,
    ) -> Element<'a, Message, Theme, Renderer> {
        rule()
    }

    /// Displays a table.
    ///
    /// By default, it calls [`table`].
    fn table(
        &self,
        settings: Settings,
        columns: &'a [Column],
        rows: &'a [Row],
    ) -> Element<'a, Message, Theme, Renderer> {
        table(self, settings, columns, rows)
    }
}

#[derive(Debug, Clone, Copy)]
struct DefaultViewer;

impl<'a, Theme, Renderer> Viewer<'a, Uri, Theme, Renderer> for DefaultViewer
where
    Theme: Catalog + 'a,
    Renderer: core::text::Renderer<Font = Font> + 'a,
{
    fn on_link_click(url: Uri) -> Uri {
        url
    }
}

/// The theme catalog of Markdown items.
pub trait Catalog:
    container::Catalog
    + scrollable::Catalog
    + text::Catalog
    + crate::rule::Catalog
    + checkbox::Catalog
    + crate::table::Catalog
{
    /// The styling class of a Markdown code block.
    fn code_block<'a>() -> <Self as container::Catalog>::Class<'a>;
}

impl Catalog for Theme {
    fn code_block<'a>() -> <Self as container::Catalog>::Class<'a> {
        Box::new(container::dark)
    }
}
