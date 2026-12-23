//! Reads Markdown into pieces and lays them out.
use crate::core::alignment;
use crate::core::border;
use crate::core::font::{self, Font};
use crate::core::padding;
use crate::core::{Color, Length, Padding, Pixels, color};
use crate::{
    Renderer, Theme, checkbox, column, container, rich_text, row, rule,
    scrollable, span, text,
};

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::mem;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

pub use crate::core::text::Highlight;
pub use pulldown_cmark::{Alignment, HeadingLevel};

/// Where a link or a picture points.
pub type Uri = String;

type Element<'a, Message> = crate::core::Element<'a, Message, Theme, Renderer>;

/// Markdown that arrives bit by bit, such as an answer being written.
#[derive(Debug, Default)]
pub struct Content {
    source: String,
    items: Vec<Item>,
    /// How much of `source`, and how many of `items`, more text cannot
    /// change: everything before the last two blocks. A `2` below a list is
    /// a paragraph until its dot arrives and makes it part of the list.
    settled: (usize, usize),
    references: HashMap<String, String>,
    /// Every reference a link asked for that was not defined above it.
    asked: HashSet<String>,
}

impl Content {
    /// Reads the given Markdown.
    pub fn parse(markdown: &str) -> Self {
        let mut content = Self::default();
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
        let (from, items) = self.settled;
        self.items.truncate(items);

        // The first bar of a table row that is still being written.
        let unread = &self.source[from..];
        let unread = if unread.trim_end().ends_with('|') {
            unread.trim_end().trim_end_matches('|')
        } else {
            unread
        };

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
            if self.references.get(name) != Some(&definition.dest.to_string()) {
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

    /// Everything read so far, ready for [`view`].
    pub fn items(&self) -> &[Item] {
        &self.items
    }
}

/// A piece of Markdown.
#[derive(Debug, Clone)]
pub enum Item {
    /// A heading.
    Heading(HeadingLevel, Text),
    /// A paragraph.
    Paragraph(Text),
    /// A code block.
    CodeBlock {
        /// The language it names, if any. Lines that are only indented have
        /// an empty one.
        language: Option<String>,
        /// The code itself.
        code: String,
    },
    /// A list.
    List {
        /// The first number of the list, if it is ordered.
        start: Option<u64>,
        /// The items of the list.
        bullets: Vec<Bullet>,
    },
    /// A picture.
    Image {
        /// Where the picture is.
        url: Uri,
        /// Its title.
        title: String,
        /// The words to show in its place.
        alt: Text,
    },
    /// A quote.
    Quote(Vec<Item>),
    /// A line across the page.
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
    pub alignment: Alignment,
}

/// The row of a table.
#[derive(Debug, Clone)]
pub struct Row {
    cells: Vec<Vec<Item>>,
}

impl Row {
    /// Parsed content of each cell, in column order.
    pub fn cells(&self) -> &[Vec<Item>] {
        &self.cells
    }
}

/// Words with their formatting.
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
        self.spans.iter().map(|span| span.text.as_str()).collect()
    }

    /// The spans [`rich_text()`] draws, kept until the [`Style`] changes.
    pub fn spans(&self, style: Style) -> Arc<[text::Span<'static, Uri>]> {
        if Some(style) != self.last_style.get() {
            *self.last_styled_spans.borrow_mut() =
                self.spans.iter().map(|span| span.view(&style)).collect();

            self.last_style.set(Some(style));
        }

        self.last_styled_spans.borrow().clone()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Span {
    text: String,
    look: Look,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    strong: bool,
    emphasis: bool,
    strikethrough: bool,
    code: bool,
    /// Part of a formula.
    math: bool,
    /// A subscript in letters that have no lowered form.
    small: bool,
    link: Option<Uri>,
}

/// The letters of formulas: Windows' own, and Word's for its equations.
const MATH_FAMILY: font::Family = font::Family::Name("Cambria");

impl Span {
    fn view(&self, style: &Style) -> text::Span<'static, Uri> {
        let look = &self.look;
        let span = span(self.text.clone()).strikethrough(look.strikethrough);

        let span = if look.code {
            span.font(style.inline_code_font)
                .color(style.inline_code_color)
                .background(style.inline_code_highlight.background)
                .border(style.inline_code_highlight.border)
                .padding(style.inline_code_padding)
        } else if look.strong || look.emphasis || look.math {
            span.font(Font {
                family: if look.math {
                    MATH_FAMILY
                } else {
                    style.font.family
                },
                weight: match style.font.weight {
                    _ if look.strong => font::Weight::Bold,
                    // Cambria is regular or bold, with nothing between.
                    font::Weight::Semibold if look.math => font::Weight::Bold,
                    weight => weight,
                },
                style: if look.emphasis {
                    font::Style::Italic
                } else {
                    font::Style::Normal
                },
                ..style.font
            })
        } else {
            span.font(style.font)
        };

        let span = if look.small {
            span.size(style.subscript_size)
        } else {
            span
        };

        match &look.link {
            Some(link) => span.color(style.link_color).link(link.clone()),
            None => span,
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

/// Reads the given Markdown.
pub fn parse(markdown: &str) -> impl Iterator<Item = Item> + '_ {
    Reader::new(markdown, Links::default()).map(|(item, _)| item)
}

/// How deep quotes and lists go into one another before the rest stays at
/// that depth. Each level takes a share of the window thread's stack, which
/// is one megabyte, and a file can hold a line of a thousand `>`.
const DEEPEST: usize = 24;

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

/// Gives each finished piece with the place where its block starts.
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
    strong: usize,
    emphasis: usize,
    strikethrough: usize,
    link: Option<Uri>,
    image: Option<(Uri, String)>,
    code: Option<(Option<String>, String)>,
    html: Option<String>,
    metadata: bool,
}

impl<'a> Reader<'a> {
    fn new(markdown: &'a str, links: Links) -> Self {
        Self {
            markdown,
            events: Parser::new_with_broken_link_callback(
                markdown,
                Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
                    | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
                    | Options::ENABLE_TABLES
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
            strong: 0,
            emphasis: 0,
            strikethrough: 0,
            link: None,
            image: None,
            code: None,
            html: None,
            metadata: false,
        }
    }

    fn read(&mut self, event: Event<'a>, source: Range<usize>) {
        if self.block.1 == 0 {
            // With the spaces before it, which mean something.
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
                } else if !self.metadata {
                    self.write(&text);
                }
            }
            Event::Code(code) => self.spans.push(Span {
                text: code.into_string(),
                look: Look {
                    code: true,
                    ..self.look()
                },
            }),
            Event::SoftBreak => self.write(" "),
            Event::HardBreak => self.write("\n"),
            Event::Html(html) => {
                if let Some(block) = &mut self.html {
                    block.push_str(&html);
                }
            }
            Event::InlineHtml(tag) => {
                let name = tag.trim_start_matches('<').trim_end_matches('>');
                let name = name.trim_end_matches('/').trim_end();
                if name.eq_ignore_ascii_case("br") {
                    self.write("\n");
                }
            }
            Event::DisplayMath(latex) => {
                let latex = latex.trim();
                if !latex.is_empty() {
                    self.finish_paragraph();
                    self.produce(Item::DisplayMath(latex.to_owned()));
                }
            }
            Event::InlineMath(latex) => {
                if is_real_inline_math(self.markdown, &source, &latex) {
                    self.write_math(&latex);
                } else {
                    let markdown = self.markdown;
                    self.write(&markdown[source]);
                }
            }
            Event::Rule => self.produce(Item::Rule),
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
        match tag {
            Tag::Strong => self.strong += 1,
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strikethrough => self.strikethrough += 1,
            Tag::Link { dest_url, .. } => {
                self.link = Some(dest_url.into_string());
            }
            Tag::Image {
                dest_url, title, ..
            } => {
                // The words before a picture are not its description.
                self.finish_paragraph();
                self.image =
                    Some((dest_url.into_string(), title.into_string()));
            }
            Tag::List(start) => {
                self.finish_paragraph();
                self.enter(Scope::List {
                    start,
                    bullets: Vec::new(),
                });
            }
            Tag::Item => {
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut()
                {
                    bullets.push(Bullet::Point { items: Vec::new() });
                }
            }
            Tag::BlockQuote(_) => {
                self.finish_paragraph();
                self.enter(Scope::Quote(Vec::new()));
            }
            Tag::CodeBlock(kind) => {
                self.finish_paragraph();
                let language = match kind {
                    CodeBlockKind::Fenced(language) => {
                        (!language.is_empty()).then(|| language.into_string())
                    }
                    CodeBlockKind::Indented => Some(String::new()),
                };
                self.code = Some((language, String::new()));
            }
            Tag::HtmlBlock => {
                self.finish_paragraph();
                self.html = Some(String::new());
            }
            Tag::MetadataBlock(_) => self.metadata = true,
            Tag::Table(alignment) => {
                self.finish_paragraph();
                self.stack.push(Scope::Table {
                    columns: Vec::with_capacity(alignment.len()),
                    alignment,
                    current: Vec::new(),
                    rows: Vec::new(),
                });
            }
            Tag::TableHead => self.strong += 1,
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
            TagEnd::Strong => self.strong -= 1,
            TagEnd::Emphasis => self.emphasis -= 1,
            TagEnd::Strikethrough => self.strikethrough -= 1,
            TagEnd::Link => self.link = None,
            TagEnd::Heading(level) => {
                let text = Text::new(mem::take(&mut self.spans));
                self.produce(Item::Heading(level, text));
            }
            TagEnd::Paragraph | TagEnd::Item => self.finish_paragraph(),
            TagEnd::Image => {
                let alt = Text::new(mem::take(&mut self.spans));
                if let Some((url, title)) = self.image.take() {
                    self.produce(Item::Image { url, title, alt });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, code)) = self.code.take() {
                    self.produce(Item::CodeBlock { language, code });
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html.take() {
                    self.write(&words(&html));
                    self.finish_paragraph();
                }
            }
            TagEnd::MetadataBlock(_) => self.metadata = false,
            TagEnd::List(_) | TagEnd::BlockQuote(_) if self.deeper > 0 => {
                self.deeper -= 1;
            }
            TagEnd::List(_) | TagEnd::BlockQuote(_) | TagEnd::Table => {
                match self.stack.pop() {
                    Some(Scope::List { start, bullets }) => {
                        self.produce(Item::List { start, bullets });
                    }
                    Some(Scope::Quote(items)) => {
                        self.produce(Item::Quote(items));
                    }
                    Some(Scope::Table { columns, rows, .. }) => {
                        self.produce(Item::Table { columns, rows });
                    }
                    None => {}
                }
            }
            TagEnd::TableHead => self.strong -= 1,
            TagEnd::TableCell => {
                self.finish_paragraph();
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

    fn finish_paragraph(&mut self) {
        let spans = mem::take(&mut self.spans);
        if spans.iter().any(|span| !span.text.trim().is_empty()) {
            self.produce(Item::Paragraph(Text::new(spans)));
        }
    }

    fn look(&self) -> Look {
        Look {
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strikethrough: self.strikethrough > 0,
            code: false,
            math: false,
            small: false,
            link: self.link.clone(),
        }
    }

    fn write(&mut self, text: &str) {
        self.write_as(text, self.look());
    }

    fn write_as(&mut self, text: &str, look: Look) {
        if text.is_empty() {
            return;
        }
        match self.spans.last_mut() {
            Some(last) if last.look == look => last.text.push_str(text),
            _ => self.spans.push(Span {
                text: text.to_owned(),
                look,
            }),
        }
    }

    fn write_math(&mut self, latex: &str) {
        match convert_inline_latex(latex, 0) {
            Some(segments) if !segments.list.is_empty() => {
                for (text, style) in segments.list {
                    let look = self.look();
                    self.write_as(
                        &text,
                        Look {
                            emphasis: style.italic
                                || (look.emphasis && !style.small),
                            math: true,
                            small: style.small,
                            ..look
                        },
                    );
                }
            }
            _ => self.spans.push(Span {
                text: latex.trim().to_owned(),
                look: Look {
                    code: true,
                    ..self.look()
                },
            }),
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

/// The words in a block of HTML, a line for each line that has any. The
/// tags, the comments and what a page hides are left out.
fn words(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        text.push_str(&rest[..at]);
        rest = &rest[at..];

        let hidden = ["script", "style"].into_iter().find(|name| {
            rest.get(1..=name.len())
                .is_some_and(|tag| tag.eq_ignore_ascii_case(name))
        });
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map_or(rest.len(), |at| at + 3)
        } else if let Some(name) = hidden {
            rest.to_ascii_lowercase()
                .find(&format!("</{name}"))
                .unwrap_or(rest.len())
        } else if rest[1..].starts_with(|c: char| {
            c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?')
        }) {
            rest.find('>').map_or(rest.len(), |at| at + 1)
        } else {
            text.push('<');
            1
        };
        rest = &rest[end..];
    }
    text.push_str(rest);

    for (name, letter) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ] {
        text = text.replace(name, letter);
    }

    let lines: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("\n")
}

/// Conservative guard that distinguishes genuine inline LaTeX math from
/// everyday dollar amounts (`$5 and $10`, `$5–$10`, `US$5`) and shell
/// variables (`$HOME and $PATH`).
fn is_real_inline_math(
    markdown: &str,
    source: &Range<usize>,
    content: &str,
) -> bool {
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
    let has_math_cue = trimmed.chars().any(|c| {
        matches!(
            c,
            '\\' | '^' | '_' | '=' | '+' | '*' | '<' | '>' | '{' | '}' | '|'
        )
    });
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
        '-' => '⁻',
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
        '−' => '⁻',
        '∘' | '°' => '°',
        '\'' | '′' => '′',
        '*' | '†' | '‡' | ' ' | '\u{2009}' => ch,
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
        "ast" => ("*", false),
        "dagger" => ("†", false),
        "ddagger" => ("‡", false),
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
        // One character, or one command such as `\circ`.
        let start = *idx;
        *idx += 1;
        if chars[start] == '\\' {
            while chars.get(*idx).is_some_and(char::is_ascii_alphabetic) {
                *idx += 1;
            }
        }
        Some(chars[start..*idx].iter().collect())
    }
}

/// Letters that have a lowered form of their own.
fn subscript_letter(ch: char) -> Option<char> {
    Some(match ch {
        'i' => 'ᵢ',
        'a' => 'ₐ',
        'e' => 'ₑ',
        'o' => 'ₒ',
        'x' => 'ₓ',
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct MathStyle {
    italic: bool,
    small: bool,
}

const UPRIGHT: MathStyle = MathStyle {
    italic: false,
    small: false,
};

const ITALIC: MathStyle = MathStyle {
    italic: true,
    small: false,
};

#[derive(Default)]
struct Segments {
    list: Vec<(String, MathStyle)>,
    after_fraction: bool,
}

impl Segments {
    fn push(&mut self, text: &str, style: MathStyle) {
        // A number or letter right beside `1⁄2` would read as part of it.
        if mem::take(&mut self.after_fraction)
            && text.starts_with(char::is_alphanumeric)
        {
            self.join("\u{2009}", UPRIGHT);
        }
        self.join(text, style);
    }

    fn join(&mut self, text: &str, style: MathStyle) {
        if text.is_empty() {
            return;
        }
        match self.list.last_mut() {
            Some((last, last_style)) if *last_style == style => {
                last.push_str(text);
            }
            _ => self.list.push((text.to_owned(), style)),
        }
    }

    fn extend(&mut self, other: Self) {
        for (text, style) in other.list {
            self.push(&text, style);
        }
    }

    fn plain(&self) -> String {
        self.list.iter().map(|(text, _)| text.as_str()).collect()
    }
}

/// Writes simple inline LaTeX in ordinary characters. `None` for what they
/// cannot show, so the reader gets the formula itself, as code.
fn convert_inline_latex(src: &str, depth: usize) -> Option<Segments> {
    if depth > 8
        || src.contains("\\begin")
        || src.contains("\\overset")
        || src.contains("\\underset")
    {
        return None;
    }
    let chars: Vec<char> = src.trim().chars().collect();
    let mut out = Segments::default();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '\\' => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if start == i {
                    let symbol = *chars.get(i)?;
                    i += 1;
                    match symbol {
                        ',' | ';' | ':' | ' ' => {
                            out.push("\u{2009}", UPRIGHT);
                        }
                        '!' => {}
                        '{' | '}' | '%' | '$' | '_' | '#' => {
                            out.push(&symbol.to_string(), UPRIGHT);
                        }
                        _ => return None,
                    }
                    continue;
                }
                let command: String = chars[start..i].iter().collect();
                let group = |i: &mut usize| read_brace_group(&chars, i);
                match command.as_str() {
                    "frac" => {
                        let above = group(&mut i)?;
                        let below = group(&mut i)?;
                        if above.contains("\\frac") || below.contains("\\frac")
                        {
                            return None;
                        }
                        let above = convert_inline_latex(&above, depth + 1)?;
                        let below = convert_inline_latex(&below, depth + 1)?;
                        let short =
                            |part: &Segments| part.plain().chars().count() <= 2;
                        if short(&above) && short(&below) {
                            if out.plain().ends_with(char::is_alphanumeric) {
                                out.push("\u{2009}", UPRIGHT);
                            }
                            out.extend(above);
                            out.push("⁄", UPRIGHT);
                            out.extend(below);
                            out.after_fraction = true;
                        } else {
                            out.push("(", UPRIGHT);
                            out.extend(above);
                            out.push(")/(", UPRIGHT);
                            out.extend(below);
                            out.push(")", UPRIGHT);
                        }
                    }
                    "sqrt" => {
                        let inner = group(&mut i)?;
                        let inner = convert_inline_latex(&inner, depth + 1)?;
                        out.push("√", UPRIGHT);
                        if inner.plain().chars().count() <= 1 {
                            out.extend(inner);
                        } else {
                            out.push("(", UPRIGHT);
                            out.extend(inner);
                            out.push(")", UPRIGHT);
                        }
                    }
                    "mathbb" => {
                        for ch in group(&mut i)?.chars() {
                            out.push(
                                match ch {
                                    'R' => "ℝ",
                                    'N' => "ℕ",
                                    'Z' => "ℤ",
                                    'Q' => "ℚ",
                                    'C' => "ℂ",
                                    'P' => "ℙ",
                                    'E' => "𝔼",
                                    _ => return None,
                                },
                                UPRIGHT,
                            );
                        }
                    }
                    "text" | "mathrm" | "operatorname" => {
                        out.push(&group(&mut i)?, UPRIGHT);
                    }
                    _ => {
                        let (text, italic) = latex_symbol(&command)?;
                        out.push(text, if italic { ITALIC } else { UPRIGHT });
                    }
                }
            }
            '^' | '_' => {
                let group = read_brace_group(&chars, &mut i)?;
                let inner = convert_inline_latex(&group, depth + 1)?;
                let plain = inner.plain();
                if c == '^' {
                    let raised: Option<String> =
                        plain.chars().map(superscript_char).collect();
                    match raised {
                        Some(raised) if !raised.is_empty() => {
                            out.push(&raised, UPRIGHT);
                        }
                        _ => {
                            out.push("^(", UPRIGHT);
                            out.extend(inner);
                            out.push(")", UPRIGHT);
                        }
                    }
                } else {
                    let lowered: Option<String> = plain
                        .chars()
                        .map(|ch| {
                            subscript_digit_char(ch)
                                .or_else(|| subscript_letter(ch))
                        })
                        .collect();
                    match lowered {
                        Some(lowered) if !lowered.is_empty() => {
                            out.push(&lowered, UPRIGHT);
                        }
                        _ => {
                            for (text, style) in inner.list {
                                out.push(
                                    &text,
                                    MathStyle {
                                        small: true,
                                        ..style
                                    },
                                );
                            }
                        }
                    }
                }
            }
            '{' | '}' => {}
            '-' => out.push("−", UPRIGHT),
            _ if c.is_ascii_alphabetic() => out.push(&c.to_string(), ITALIC),
            _ => out.push(&c.to_string(), UPRIGHT),
        }
    }
    Some(out)
}

/// The sizes and spacing a document is shown with.
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    /// The size of ordinary text.
    pub text_size: Pixels,
    /// The size of a level 1 heading.
    pub h1_size: Pixels,
    /// The size of a level 2 heading.
    pub h2_size: Pixels,
    /// The size of a level 3 heading.
    pub h3_size: Pixels,
    /// The size of a level 4 heading.
    pub h4_size: Pixels,
    /// The size of a level 5 heading.
    pub h5_size: Pixels,
    /// The size of a level 6 heading.
    pub h6_size: Pixels,
    /// The text size used in code blocks.
    pub code_size: Pixels,
    /// The space between pieces.
    pub spacing: Pixels,
    /// The fonts and colors.
    pub style: Style,
}

impl Settings {
    /// Fits the headings, code and spacing to the given size of ordinary
    /// text.
    pub fn with_text_size(text_size: impl Into<Pixels>, style: Style) -> Self {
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
            style,
        }
    }
}

/// The fonts and colors of a document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// The [`Font`] of ordinary text.
    pub font: Font,
    /// The [`Highlight`] behind code in a line of text.
    pub inline_code_highlight: Highlight,
    /// The [`Padding`] of that highlight.
    pub inline_code_padding: Padding,
    /// The [`Color`] of code in a line of text.
    pub inline_code_color: Color,
    /// The [`Font`] of code in a line of text.
    pub inline_code_font: Font,
    /// The [`Font`] of code blocks.
    pub code_block_font: Font,
    /// The [`Color`] of links.
    pub link_color: Color,
    /// The size of subscripts such as the letters of `k_{cat}`.
    pub subscript_size: Pixels,
}

impl From<&Theme> for Style {
    fn from(theme: &Theme) -> Self {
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
            link_color: theme.palette().primary,
            subscript_size: Pixels(11.0),
        }
    }
}

/// Shows a document. The message is the address of a link pressed in it.
pub fn view<'a>(
    items: impl IntoIterator<Item = &'a Item>,
    settings: Settings,
) -> Element<'a, Uri> {
    view_with(items, settings, &DefaultViewer)
}

/// Shows a document the way the given [`Viewer`] shows its pieces.
pub fn view_with<'a, Message: 'a>(
    items: impl IntoIterator<Item = &'a Item>,
    settings: Settings,
    viewer: &impl Viewer<'a, Message>,
) -> Element<'a, Message> {
    let blocks = items
        .into_iter()
        .enumerate()
        .map(|(i, item_)| item(viewer, settings, item_, i));

    column(blocks).spacing(settings.spacing).into()
}

/// Shows one piece, the `index`th beside the others.
pub fn item<'a, Message: 'a>(
    viewer: &impl Viewer<'a, Message>,
    settings: Settings,
    item: &'a Item,
    index: usize,
) -> Element<'a, Message> {
    match item {
        Item::Image { url, title, alt } => {
            viewer.image(settings, url, title, alt)
        }
        Item::Heading(level, text) => {
            viewer.heading(settings, level, text, index)
        }
        Item::Paragraph(text) => viewer.paragraph(settings, text),
        Item::CodeBlock { language, code } => {
            viewer.code_block(settings, language.as_deref(), code)
        }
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

/// Shows the pieces inside another one, such as a quote or a table's cell.
pub fn items<'a, Message: 'a>(
    viewer: &impl Viewer<'a, Message>,
    settings: Settings,
    items: &'a [Item],
) -> Element<'a, Message> {
    view_with(items, settings, viewer)
}

/// How each kind of [`Item`] looks.
pub trait Viewer<'a, Message: 'a>
where
    Self: Sized + 'a,
{
    /// The message for a link that was pressed.
    fn on_link_click(url: Uri) -> Message;

    /// Shows the words that describe a picture.
    fn image(
        &self,
        settings: Settings,
        _url: &'a Uri,
        _title: &'a str,
        alt: &Text,
    ) -> Element<'a, Message> {
        container(
            rich_text(alt.spans(settings.style))
                .on_link_click(Self::on_link_click),
        )
        .padding(settings.spacing.0)
        .style(container::dark)
        .into()
    }

    /// Shows a heading.
    fn heading(
        &self,
        settings: Settings,
        level: &'a HeadingLevel,
        text: &'a Text,
        index: usize,
    ) -> Element<'a, Message> {
        container(
            rich_text(text.spans(settings.style))
                .on_link_click(Self::on_link_click)
                .size(match level {
                    HeadingLevel::H1 => settings.h1_size,
                    HeadingLevel::H2 => settings.h2_size,
                    HeadingLevel::H3 => settings.h3_size,
                    HeadingLevel::H4 => settings.h4_size,
                    HeadingLevel::H5 => settings.h5_size,
                    HeadingLevel::H6 => settings.h6_size,
                }),
        )
        .padding(padding::top(if index > 0 {
            settings.text_size / 2.0
        } else {
            Pixels::ZERO
        }))
        .into()
    }

    /// Shows a paragraph.
    fn paragraph(
        &self,
        settings: Settings,
        text: &Text,
    ) -> Element<'a, Message> {
        rich_text(text.spans(settings.style))
            .size(settings.text_size)
            .on_link_click(Self::on_link_click)
            .into()
    }

    /// Shows a code block, which scrolls sideways.
    fn code_block(
        &self,
        settings: Settings,
        _language: Option<&'a str>,
        code: &'a str,
    ) -> Element<'a, Message> {
        container(
            scrollable(
                container(
                    text(code.strip_suffix('\n').unwrap_or(code))
                        .font(settings.style.code_block_font)
                        .size(settings.code_size),
                )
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
        .style(container::dark)
        .into()
    }

    /// Shows a list of points or tasks.
    fn unordered_list(
        &self,
        settings: Settings,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message> {
        column(bullets.iter().map(|bullet| {
            let mark: Element<'a, Message> = match bullet {
                Bullet::Point { .. } => {
                    text("•").size(settings.text_size).into()
                }
                Bullet::Task { done, .. } => {
                    container(checkbox(*done).size(settings.text_size))
                        .center_y(
                            text::LineHeight::default()
                                .to_absolute(settings.text_size),
                        )
                        .into()
                }
            };
            row![mark, items(self, tighter(settings), bullet.items())]
                .spacing(settings.spacing)
                .into()
        }))
        .spacing(settings.spacing * 0.75)
        .padding([0.0, settings.spacing.0])
        .into()
    }

    /// Shows a numbered list.
    fn ordered_list(
        &self,
        settings: Settings,
        start: u64,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message> {
        let last = start.saturating_add(bullets.len() as u64);
        let digits = (last.max(1) as f32).log10().ceil();

        column(bullets.iter().zip(start..).map(|(bullet, number)| {
            row![
                text(format!("{number}."))
                    .size(settings.text_size)
                    .align_x(alignment::Horizontal::Right)
                    .width(settings.text_size * ((digits / 2.0).ceil() + 1.0)),
                items(self, tighter(settings), bullet.items())
            ]
            .spacing(settings.spacing)
            .into()
        }))
        .spacing(settings.spacing * 0.75)
        .into()
    }

    /// Shows a quote.
    fn quote(
        &self,
        settings: Settings,
        contents: &'a [Item],
    ) -> Element<'a, Message> {
        row![rule::vertical(4), items(self, settings, contents)]
            .height(Length::Shrink)
            .spacing(settings.spacing.0)
            .into()
    }

    /// Shows a display math equation (`$$…$$`).
    fn display_math(
        &self,
        settings: Settings,
        source: &'a str,
    ) -> Element<'a, Message> {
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

    /// Shows a line across the page.
    fn rule(&self, _settings: Settings) -> Element<'a, Message> {
        rule::horizontal(2).into()
    }

    /// Shows a table, which scrolls sideways.
    fn table(
        &self,
        settings: Settings,
        columns: &'a [Column],
        rows: &'a [Row],
    ) -> Element<'a, Message> {
        use crate::table;

        let table = table(
            columns.iter().enumerate().map(move |(i, column)| {
                table::column(
                    items(self, settings, &column.header),
                    move |row: &'a Row| match row.cells.get(i) {
                        Some(cell) => items(self, settings, cell),
                        None => text("").into(),
                    },
                )
                .align_x(match column.alignment {
                    Alignment::None | Alignment::Left => {
                        alignment::Horizontal::Left
                    }
                    Alignment::Center => alignment::Horizontal::Center,
                    Alignment::Right => alignment::Horizontal::Right,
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
}

fn tighter(settings: Settings) -> Settings {
    Settings {
        spacing: settings.spacing * 0.6,
        ..settings
    }
}

struct DefaultViewer;

impl<'a> Viewer<'a, Uri> for DefaultViewer {
    fn on_link_click(url: Uri) -> Uri {
        url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(items: &[Item]) -> String {
        let mut out = String::new();
        for item in items {
            out += &match item {
                Item::Paragraph(text) | Item::Heading(_, text) => {
                    text.plain_text()
                }
                Item::CodeBlock { code, .. } => format!("[code {code}]"),
                Item::Image { alt, .. } => {
                    format!("[picture {}]", alt.plain_text())
                }
                Item::List { bullets, .. } => bullets
                    .iter()
                    .map(|bullet| format!("[{}]", shown(bullet.items())))
                    .collect(),
                Item::Quote(items) => format!("[{}]", shown(items)),
                Item::Rule => String::from("[rule]"),
                Item::DisplayMath(latex) => format!("[math {latex}]"),
                Item::Table { columns, rows } => columns
                    .iter()
                    .map(|column| &column.header)
                    .chain(rows.iter().flat_map(Row::cells))
                    .map(|cell| format!("[{}]", shown(cell)))
                    .collect(),
            };
            out.push(' ');
        }
        out.trim_end().to_owned()
    }

    fn read(markdown: &str) -> String {
        shown(&parse(markdown).collect::<Vec<_>>())
    }

    #[test]
    fn every_word_is_shown() {
        for (markdown, expected) in [
            (
                "Before\n\n    the last answer",
                "Before [code the last answer]",
            ),
            (
                "It is 42 ![a graph](g.png) so",
                "It is 42  [picture a graph]  so",
            ),
            ("- a\n\n      b\n- c", "[a [code b\n]][c]"),
            ("<div>\nMy <b>answer</b>\n</div>\n\nNext", "My answer Next"),
            ("<!-- a note -->\n\n<style>p {}</style>", ""),
            ("| a |\n|---|\n| 1<br>2 |", "[a][1\n2]"),
        ] {
            assert_eq!(read(markdown), expected, "{markdown:?}");
        }
    }

    #[test]
    fn simple_math_is_written_out() {
        for (markdown, expected) in [
            (r"$3\frac{1}{2}x$", "3\u{2009}1⁄2\u{2009}x"),
            (r"$\text{mol}^{-1}$", "mol⁻¹"),
            (r"$\Delta G^{\circ\prime}$", "Δ G°′"),
            (r"$k_{cat} = 10^{q}$", "kcat = 10^(q)"),
            (r"$G^\circ + H_2O$", "G° + H₂O"),
            (r"$x^\ast y^\dagger 10^{-3}$", "x* y† 10⁻³"),
            ("$5 and $10", "$5 and $10"),
            ("`$x^{-1}$` and $y^{-1}$", "$x^{-1}$ and y⁻¹"),
            ("| a |\n|---|\n| $\\text{mol}^{-1}$ |", "[a][mol⁻¹]"),
        ] {
            assert_eq!(read(markdown), expected, "{markdown:?}");
        }
    }

    #[test]
    fn a_formula_is_set_in_letters_of_its_own() {
        let Some(Item::Paragraph(text)) =
            parse("a **b $x$ 2** *c* $K_m$").next()
        else {
            panic!("a paragraph");
        };
        let spans = text.spans(Style::from(&Theme::Light));
        let fonts: Vec<_> = spans
            .iter()
            .map(|span| (span.text.as_ref(), span.font.unwrap()))
            .collect();
        let body = Font::default();
        let math = Font {
            family: MATH_FAMILY,
            ..body
        };
        let bold = |font| Font {
            weight: font::Weight::Bold,
            ..font
        };
        let slanted = |font| Font {
            style: font::Style::Italic,
            ..font
        };
        assert_eq!(
            fonts,
            [
                ("a ", body),
                ("b ", bold(body)),
                ("x", slanted(bold(math))),
                (" 2", bold(body)),
                (" ", body),
                ("c", slanted(body)),
                (" ", body),
                ("K", slanted(math)),
                ("m", slanted(math)),
            ]
        );

        let heading = text.spans(Style {
            font: Font {
                weight: font::Weight::Semibold,
                ..body
            },
            ..Style::from(&Theme::Light)
        });
        let [.., word, _, _, letter] = &heading[..] else {
            panic!("the same words");
        };
        assert_eq!(word.font.unwrap().weight, font::Weight::Semibold);
        assert_eq!(letter.font, Some(slanted(bold(math))));
    }

    #[test]
    fn text_that_arrives_in_parts_reads_as_the_whole_does() {
        let markdown = "# A\n\n1. one ![p](q) two\n\n2. **three**\nfour\n\n\
            See [this] and [x](y).\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n\
            - b\n* c\n\n    code\n\n[this]: http://a.example/b\n";
        let whole = read(markdown);
        for size in 1..9 {
            let mut content = Content::default();
            for part in markdown.as_bytes().chunks(size) {
                content.push_str(str::from_utf8(part).unwrap());
            }
            assert_eq!(shown(content.items()), whole, "{size} at a time");
        }
    }

    #[test]
    fn nesting_without_end_stays_shallow() {
        fn depth(items: &[Item]) -> usize {
            items
                .iter()
                .map(|item| match item {
                    Item::Quote(items) => 1 + depth(items),
                    _ => 0,
                })
                .max()
                .unwrap_or(0)
        }
        let quotes: Vec<_> = parse(&">".repeat(9000)).collect();
        assert!(depth(&quotes) <= DEEPEST);
        let deep = ">".repeat(9000) + " deep";
        assert!(read(&deep).contains("deep"));

        let roots =
            format!("${}x{}$", r"\sqrt{".repeat(9000), "}".repeat(9000));
        assert!(read(&roots).contains("sqrt"));
    }
}
