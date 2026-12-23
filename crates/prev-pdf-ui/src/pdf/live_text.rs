//! A text box's words drawn by Cove itself, where MuPDF will put them on the
//! page. They keep up with the pointer, which a render of the page cannot.

use iced::widget::canvas::{Frame, Text};
use iced::{Color, Font, Pixels, font};
use prev_pdf::annotation::{self, Annotation, Rgb};
use prev_pdf::geometry::Point;

use super::PaperMode;
use super::overlay::Mapping;

/// The spacing of a text box's lines, in sizes, as MuPDF lays them out.
pub(super) const LINE_HEIGHT: f32 = 1.2;

/// Where MuPDF puts a plain text box's first baseline, in sizes below the
/// top of its text.
const MUPDF_PLAIN_BASELINE: f32 = 0.8;

/// The same for rich text, which it lays out as HTML.
const MUPDF_RICH_BASELINE: f32 = 0.897;

/// The system font a text box is typed in, matching the one the page is
/// drawn in, and how far below the top of a line its baseline is, in sizes.
pub(super) struct Face {
    pub font: Font,
    pub baseline: f32,
}

/// The page fonts' look-alikes on this system.
pub(super) fn page_face(font: annotation::Font) -> Face {
    // Their ascents, and half of what a line has over them.
    let (name, baseline) = match font {
        annotation::Font::Helvetica => ("Arial", 0.947),
        annotation::Font::Times => ("Times New Roman", 0.937),
        annotation::Font::Courier => ("Courier New", 0.866),
    };
    Face {
        font: Font::with_name(name),
        baseline,
    }
}

/// How far below the top of the box its first line starts, in sizes, for
/// the words to stand where the page has them. Above it for plain text.
pub(super) fn drop(text: &Annotation) -> f32 {
    let baseline = if prev_pdf::rich::is_styled(&text.runs) {
        MUPDF_RICH_BASELINE
    } else {
        MUPDF_PLAIN_BASELINE
    };
    baseline - page_face(text.style.font).baseline
}

/// A box's ink on the paper shown.
pub(super) fn ink(color: Rgb, paper: PaperMode) -> Color {
    super::overlay::color(super::paper::pen(color, paper), 1.)
}

/// `base` as bold and italic as a run is.
pub(super) fn styled(base: Font, bold: bool, italic: bool) -> Font {
    Font {
        weight: if bold {
            font::Weight::Bold
        } else {
            base.weight
        },
        style: if italic {
            font::Style::Italic
        } else {
            base.style
        },
        ..base
    }
}

/// Whether [`paint`] draws all there is to `text`: no border or underline,
/// which other apps give theirs.
pub(super) fn paints(text: &Annotation) -> bool {
    text.kind == annotation::Kind::FreeText
        && text.style.color.is_none()
        && !text.runs.iter().any(|run| run.underline)
}

/// Draws the words of `text`, each where the page will have it.
pub(super) fn paint(frame: &mut Frame, text: &Annotation, mapping: &Mapping, paper: PaperMode) {
    let style = &text.style;
    let letters = text.placed_text();
    let size = style.font_size * mapping.scale;
    let base = page_face(style.font).font;
    let top = text.rect.y0 + drop(text) * style.font_size;
    let mut runs = text.runs.iter();
    let mut run = runs.next();
    let mut run_end = run.map_or(usize::MAX, |run| run.text.len());
    for row in letters.chunk_by(|a, b| a.row == b.row) {
        let mut rest = row;
        while let Some(first) = rest.first() {
            while first.at >= run_end {
                run = runs.next();
                run_end = run.map_or(usize::MAX, |run| run_end + run.text.len());
            }
            let count = rest
                .iter()
                .take_while(|l| !l.letter.is_whitespace() && l.at < run_end)
                .count();
            let (word, later) = rest.split_at(count.max(1));
            rest = later;
            if count == 0 {
                continue;
            }
            let color = run.and_then(|run| run.color).unwrap_or(style.text_color);
            frame.fill_text(Text {
                content: word.iter().map(|l| l.letter).collect(),
                position: mapping.point(Point::new(
                    text.rect.x0 + first.x,
                    top + first.row as f32 * LINE_HEIGHT * style.font_size,
                )),
                color: ink(color, paper),
                size: Pixels(size),
                line_height: iced::widget::text::LineHeight::Relative(LINE_HEIGHT),
                font: styled(
                    base,
                    run.is_some_and(|run| run.bold),
                    run.is_some_and(|run| run.italic),
                ),
                ..Text::default()
            });
        }
    }
}
