//! Bundled fonts and the M3 type scale.

use std::borrow::Cow;

use iced::font::{Family, Weight};
use iced::widget::text::LineHeight;
use iced::widget::{Text, text};
use iced::{Font, Pixels};

pub const TEXT: Font = Font {
    family: Family::Name("Roboto Flex"),
    ..Font::DEFAULT
};
pub const ICONS: Font = Font::with_name("Material Symbols Rounded");
pub const ICONS_FILLED: Font = Font::with_name("Material Symbols Rounded Filled");

pub(crate) const ICONS_OUTLINED_BYTES: &[u8] =
    include_bytes!("../assets/fonts/MaterialSymbolsRounded.ttf");
pub(crate) const ICONS_FILLED_BYTES: &[u8] =
    include_bytes!("../assets/fonts/MaterialSymbolsRoundedFilled.ttf");

/// Font files to load at startup.
pub const FILES: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/RobotoFlex.ttf"),
    // Bold text finds Roboto Flex only at a weight a face registers.
    include_bytes!("../assets/fonts/RobotoFlexBold.ttf"),
    ICONS_OUTLINED_BYTES,
    ICONS_FILLED_BYTES,
];

pub fn files() -> impl Iterator<Item = Cow<'static, [u8]>> {
    FILES.into_iter().map(Cow::Borrowed)
}

/// Body medium, the size of most interface text.
pub const DEFAULT_SIZE: f32 = 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    DisplayLarge,
    DisplayMedium,
    DisplaySmall,
    HeadlineLarge,
    HeadlineMedium,
    HeadlineSmall,
    TitleLarge,
    TitleMedium,
    TitleSmall,
    BodyLarge,
    BodyMedium,
    BodySmall,
    LabelLarge,
    LabelMedium,
    LabelSmall,
}

impl Type {
    /// Size and line height in pixels.
    pub fn metrics(self) -> (f32, f32) {
        match self {
            Type::DisplayLarge => (57.0, 64.0),
            Type::DisplayMedium => (45.0, 52.0),
            Type::DisplaySmall => (36.0, 44.0),
            Type::HeadlineLarge => (32.0, 40.0),
            Type::HeadlineMedium => (28.0, 36.0),
            Type::HeadlineSmall => (24.0, 32.0),
            Type::TitleLarge => (22.0, 28.0),
            Type::TitleMedium => (16.0, 24.0),
            Type::TitleSmall => (14.0, 20.0),
            Type::BodyLarge => (16.0, 24.0),
            Type::BodyMedium => (14.0, 20.0),
            Type::BodySmall => (12.0, 16.0),
            Type::LabelLarge => (14.0, 20.0),
            Type::LabelMedium => (12.0, 16.0),
            Type::LabelSmall => (11.0, 16.0),
        }
    }

    pub fn weight(self, emphasized: bool) -> Weight {
        use Type::*;
        match (self, emphasized) {
            (TitleMedium | TitleSmall | LabelLarge | LabelMedium | LabelSmall, false) => {
                Weight::Medium
            }
            (TitleMedium | TitleSmall | LabelLarge | LabelMedium | LabelSmall, true) => {
                Weight::Bold
            }
            (_, false) => Weight::Normal,
            (_, true) => Weight::Medium,
        }
    }

    pub fn size(self) -> Pixels {
        Pixels(self.metrics().0)
    }

    pub fn font(self, emphasized: bool) -> Font {
        Font {
            weight: self.weight(emphasized),
            ..TEXT
        }
    }

    fn apply<'a>(self, text: Text<'a>, emphasized: bool) -> Text<'a> {
        let (size, line_height) = self.metrics();
        text.size(size)
            .line_height(LineHeight::Absolute(Pixels(line_height)))
            .font(self.font(emphasized))
    }
}

/// How wide `content` is in `style`, laid out as the interface lays it
/// out, for layouts that must know before drawing, such as a toolbar
/// deciding what fits. Measures with the fonts of every script, so it holds
/// in any language.
pub fn measure(content: &str, style: Type) -> f32 {
    let (size, line_height) = style.metrics();
    measure_line(
        content,
        size,
        style.font(false),
        LineHeight::Absolute(Pixels(line_height)),
    )
}

/// Width of a single unwrapped line in an arbitrary font.
pub fn measure_at(content: &str, size: f32, font: iced::Font) -> f32 {
    measure_line(content, size, font, LineHeight::default())
}

fn measure_line(content: &str, size: f32, font: iced::Font, line_height: LineHeight) -> f32 {
    use iced::advanced::graphics::text::{Paragraph, Version, font_system};
    use iced::advanced::text::{self, Paragraph as _};
    use std::{cell::RefCell, collections::HashMap};
    type Key = (Version, u32, u32, iced::Font);
    #[derive(Default)]
    struct Widths {
        groups: HashMap<Key, HashMap<String, f32>>,
        count: usize,
    }
    thread_local! { static CACHE: RefCell<Widths> = RefCell::default(); }
    let version = font_system().read().expect("read font version").version();
    let key = (
        version,
        size.to_bits(),
        line_height.to_absolute(Pixels(size)).0.to_bits(),
        font,
    );
    if let Some(width) = CACHE.with_borrow(|cache| cache.groups.get(&key)?.get(content).copied()) {
        return width;
    }
    let width = Paragraph::with_text(text::Text {
        content,
        bounds: iced::Size::INFINITE,
        size: Pixels(size),
        line_height,
        font,
        align_x: text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width();
    if content.len() <= 4096 {
        CACHE.with_borrow_mut(|cache| {
            if cache.count >= 2048 {
                *cache = Widths::default();
            }
            cache
                .groups
                .entry(key)
                .or_default()
                .insert(content.to_owned(), width);
            cache.count += 1;
        });
    }
    width
}

/// Text in one of the M3 type styles.
pub fn styled<'a>(content: impl text::IntoFragment<'a>, style: Type) -> Text<'a> {
    style.apply(text(content), false)
}

/// `text` in the width it is given, at its start: on the right in right to
/// left languages. For titles, labels beside controls and descriptions that
/// may wrap. The text keeps its default alignment, which lines up the lines
/// of a paragraph with its own direction, and the container places it;
/// iced's right alignment misplaces text laid out wider than itself.
pub fn aligned<'a, Message: 'a>(text: Text<'a>) -> iced::Element<'a, Message> {
    aligned_to(text, iced::Fill)
}

/// [`aligned`] in a column `width` wide, such as labels in front of values,
/// so they all start at the same edge.
pub fn aligned_to<'a, Message: 'a>(
    text: Text<'a>,
    width: impl Into<iced::Length>,
) -> iced::Element<'a, Message> {
    iced::widget::container(text)
        .width(width)
        .align_x(super::dir::horizontal_start())
        .into()
}

#[cfg(test)]
mod cursor_tests {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};

    fn paragraph(content: &str) -> Paragraph {
        aligned_paragraph(content, text::Alignment::Default)
    }

    fn aligned_paragraph(content: &str, align_x: text::Alignment) -> Paragraph {
        Paragraph::with_text(text::Text {
            content,
            bounds: iced::Size::INFINITE,
            size: iced::Pixels(16.0),
            line_height: text::LineHeight::default(),
            font: iced::Font::DEFAULT,
            align_x,
            align_y: iced::alignment::Vertical::Top,
            shaping: text::Shaping::Advanced,
            wrapping: text::Wrapping::None,
        })
    }

    fn cursor_x(paragraph: &Paragraph, index: usize) -> f32 {
        paragraph.grapheme_position(0, index).unwrap().x
    }

    /// The vendored iced_graphics places the cursor by the character's
    /// own direction (vendor/PATCHES.md).
    #[test]
    fn cursor_follows_the_text_direction() {
        let english = paragraph("abc");
        assert_eq!(cursor_x(&english, 0), 0.0);
        assert!(cursor_x(&english, 1) < cursor_x(&english, 2));
        assert!(cursor_x(&english, 2) < cursor_x(&english, 3));

        // Right to left text, in any right to left script: the start is
        // on the right, and each character further in is further left.
        // Arabic letters join, which must not change that.
        for sample in ["שלום", "سلام", "ܫܠܡܐ"] {
            let right_to_left = paragraph(sample);
            let count = sample.chars().count();
            let positions: Vec<f32> = (0..=count)
                .map(|index| cursor_x(&right_to_left, index))
                .collect();
            assert!(
                positions.windows(2).all(|pair| pair[0] > pair[1]),
                "{sample}: {positions:?}"
            );
            assert!(
                positions[count].abs() < 0.5,
                "{sample}: the end is at the left edge: {positions:?}"
            );
        }
    }

    /// Roboto Flex has no slanted letters of its own.
    #[test]
    fn emphasized_letters_lean() {
        use iced::advanced::graphics::text::{cosmic_text, font_system};

        let mut fonts = font_system().write().unwrap();
        super::files().for_each(|file| fonts.load_font(file));
        drop(fonts);

        // How far the top of a letter l stands to the right of its foot.
        let lean = |style| {
            let letter = Paragraph::with_text(text::Text {
                content: "l",
                bounds: iced::Size::INFINITE,
                size: iced::Pixels(64.0),
                line_height: text::LineHeight::default(),
                font: iced::Font {
                    style,
                    ..super::TEXT
                },
                align_x: text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            });
            let glyph =
                letter.buffer().layout_runs().next().unwrap().glyphs[0].physical((0.0, 0.0), 1.0);
            let image = cosmic_text::SwashCache::new()
                .get_image_uncached(font_system().write().unwrap().raw(), glyph.cache_key)
                .unwrap();
            let first_ink = |row: &[u8]| row.iter().position(|ink| *ink > 127);
            let mut rows = image.data.chunks(image.placement.width as usize);
            let top = rows.find_map(first_ink).unwrap();
            let foot = rows.rev().find_map(first_ink).unwrap();
            top as i32 - foot as i32
        };

        assert_eq!(lean(iced::font::Style::Normal), 0);
        assert!(lean(iced::font::Style::Italic) > 5);
    }

    /// Right to left text in unbounded width, as a canvas draws it, keeps
    /// its glyphs within its own width however it is aligned
    /// (vendor/PATCHES.md).
    #[test]
    fn right_to_left_text_stays_within_its_width() {
        for align_x in [
            text::Alignment::Default,
            text::Alignment::Left,
            text::Alignment::Center,
            text::Alignment::Right,
        ] {
            let paragraph = aligned_paragraph("שלום", align_x);
            let width = paragraph.min_width();
            for index in 0..=4 {
                let x = cursor_x(&paragraph, index);
                assert!(
                    x.is_finite() && (-0.5..=width + 0.5).contains(&x),
                    "{align_x:?}: {x} outside 0 to {width}"
                );
            }
        }
    }
}
