//! The markup toolbar and its menus, text and form editors over the page,
//! the notes sidebar, and the signature library and its dialog.

mod note_color;
mod notes_sidebar;
mod page_editors;
mod signatures;
mod update;

pub(in crate::pdf) use notes_sidebar::note_delete_label;
pub(super) use notes_sidebar::{NoteCardMode, note_entry, note_kind};
use signatures::load_signatures;

#[cfg(test)]
use notes_sidebar::{
    FADE, MORE_GAP, collapsed_note, fade_words, note_pin_color, note_row_tint, note_width,
};
#[cfg(test)]
use page_editors::{TEXT_RUN_BAR_HEIGHT, TEXT_RUN_BAR_MARGIN, text_run_bar_position};

use std::sync::Arc;
pub(super) mod arranging;
pub(super) mod capsules;
pub(super) mod favorites;
mod marking_row;
pub(super) mod options;
pub(in crate::pdf) mod palette;

use crate::ui::dir::{column, row};
use crate::{column, row};
use iced::widget::image::Handle as ImageHandle;
use iced::widget::{
    container, image, mouse_area, opaque, pin, responsive, space, stack, text, text_editor,
    text_input,
};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};
use prev_pdf::annotation::{Align, Annotation, FieldKind, Font, Kind, Rgb, Style, TextMarkup};
use prev_pdf::engine::Bitmap;
use prev_pdf::rich::RunChange;
use prev_store::signatures::{Signature, SignatureStore};

use super::{Bar, Message, PdfWindow, Sidebar, State, note_folders_ui, sidebar_cards};
use crate::bg::spawn;
use crate::dialog;
use crate::i18n::Describe;
use crate::pdf::layout;
use crate::pdf::markup::{Shape, Tool};
use crate::pdf::signature;
use crate::pdf::signature_pad::signature_pad;
use crate::pdf::viewer::PdfMessage;
use crate::pdf::viewer::PdfViewer;
use crate::pdf::viewer::editing::{EditMessage, StyleChange, ToolSetting};
use crate::shortcuts::Action;
use crate::ui::button::Kind as ButtonKind;
use crate::ui::component::{self, Backdrop};
use crate::ui::dropdown::{self, Entry};
use crate::ui::reading as bar;
use crate::ui::{self, Icon, Scheme, Type, icon, shape, style};
use iced::widget::{Id, operation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPalette {
    Pen,
    Highlight,
    Line,
    Text,
    Note,
}

impl ColorPalette {
    pub fn key(self) -> &'static str {
        match self {
            Self::Pen => "pen.v2",
            Self::Highlight => "highlight.v2",
            Self::Line => "line.v2",
            Self::Text => "text.v2",
            Self::Note => "note",
        }
    }

    /// Pre-v0.10 key used by existing saved standalone custom swatches.
    pub fn legacy_key(self) -> &'static str {
        match self {
            Self::Pen => "pen",
            Self::Highlight => "highlight",
            Self::Line => "line",
            Self::Text => "text",
            Self::Note => "note",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorPrefs {
    pub recent_colors: Vec<String>,
    pub custom_swatches: std::collections::BTreeMap<String, String>,
    pub palette_overrides:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl ColorPrefs {
    pub fn push_recent(&mut self, hex: String) {
        self.recent_colors
            .retain(|entry| !entry.eq_ignore_ascii_case(&hex));
        self.recent_colors.insert(0, hex);
        self.recent_colors.truncate(8);
    }

    pub fn resolved(&self, palette: ColorPalette, index: usize, default: Rgb) -> Rgb {
        self.palette_overrides
            .get(palette.key())
            .and_then(|map| map.get(&index.to_string()))
            .and_then(|hex| crate::ui::color_picker::parse_hex(hex))
            .map_or(default, Rgb::from_channels)
    }

    pub fn custom(&self, palette: ColorPalette) -> Option<Rgb> {
        self.custom_swatches
            .get(palette.key())
            .or_else(|| self.custom_swatches.get(palette.legacy_key()))
            .and_then(|hex| crate::ui::color_picker::parse_hex(hex))
            .map(Rgb::from_channels)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Pages,
    Shapes,
    Signatures,
    LineStyle,
    TextStyle,
    PenOptions,
    EraserOptions,
    HighlightOptions,
    TextOptions,
    NoteOptions,
    RedactOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureTab {
    Draw,
    Type,
    Image,
}

#[derive(Debug, Clone)]
pub struct LoadedSignature {
    pub signature: Signature,
    pub bitmap: Arc<Bitmap>,
    pub handle: ImageHandle,
}

pub struct SignatureDialog {
    tab: SignatureTab,
    strokes: Vec<Vec<(f32, f32)>>,
    typed: String,
    /// An imported image, already turned into a transparent PNG.
    image: Option<(Vec<u8>, ImageHandle)>,
    description: String,
    pub(super) error: Option<String>,
    saving: bool,
    /// Pen width in pad pixels, for drawn signatures.
    pen_width: f32,
    /// Ink for drawn and typed signatures.
    ink: [u8; 3],
    /// Labels the dialog lends to widgets that borrow their text.
    text: DialogText,
}

/// The dialog's text that widgets borrow rather than own, looked up when
/// the dialog opens.
struct DialogText {
    draw: String,
    type_: String,
    image: String,
    your_name: String,
    description: String,
}

impl DialogText {
    fn new() -> Self {
        Self {
            draw: crate::fl!("signature-tab-draw"),
            type_: crate::fl!("signature-tab-type"),
            image: crate::fl!("signature-tab-image"),
            your_name: crate::fl!("signature-your-name"),
            description: crate::fl!("signature-description"),
        }
    }
}

/// The markup bar's height over an image, for what stands in its place.
pub const IMAGE_MARKUP_BAR_HEIGHT: f32 = arranging::HEIGHT;

const PAD: iced::Size = iced::Size::new(460.0, 170.0);

#[cfg(test)]
use palette::HIGHLIGHTS as HIGHLIGHT_COLORS;
use palette::INK as SWATCHES;

const LINE_WIDTHS: [f32; 6] = [0.5, 1.0, 2.0, 3.0, 5.0, 8.0];

fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb(rgb.red, rgb.green, rgb.blue)
}

fn shape_icon(shape: Shape) -> Icon {
    match shape {
        Shape::Rectangle => Icon::Rectangle,
        Shape::RoundedRectangle => Icon::RoundedCorner,
        Shape::Oval => Icon::Circle,
        Shape::Line => Icon::HorizontalRule,
        Shape::Arrow => Icon::ArrowRightAlt,
        Shape::Star => Icon::Star,
        Shape::Polygon => Icon::Hexagon,
        Shape::SpeechBubble => Icon::ChatBubble,
        Shape::Loupe => Icon::Loupe,
        Shape::Mask => Icon::Vignette,
    }
}

fn markup_label(style: TextMarkup) -> (String, Icon) {
    let label = match style {
        TextMarkup::Highlight => crate::fl!("markup-style-highlight"),
        TextMarkup::Underline => crate::fl!("markup-style-underline"),
        TextMarkup::StrikeOut => crate::fl!("markup-style-strikethrough"),
        TextMarkup::Squiggly => crate::fl!("markup-style-squiggly"),
    };
    (label, markup_icon(style))
}

fn markup_icon(style: TextMarkup) -> Icon {
    match style {
        TextMarkup::Highlight => Icon::InkHighlighter,
        TextMarkup::Underline | TextMarkup::Squiggly => Icon::FormatUnderlined,
        TextMarkup::StrikeOut => Icon::FormatStrikethrough,
    }
}

fn edit(message: EditMessage) -> Message {
    Message::Edit(message)
}

pub(super) fn hint_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(bar::paper_hint(theme)),
    }
}

pub(super) fn title_style(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(bar::title(theme)),
    }
}

pub(super) fn semibold() -> iced::Font {
    super::reading_bar::semibold()
}

pub(super) fn medium() -> iced::Font {
    iced::Font {
        weight: iced::font::Weight::Medium,
        ..ui::font::TEXT
    }
}

pub(super) fn hairline_v(height: f32) -> Element<'static, Message> {
    container(space())
        .width(1.0)
        .height(height)
        .style(|theme| container::Style::default().background(options::hairline(theme)))
        .into()
}

pub(super) fn hairline_h(color: fn(&Theme) -> Color) -> Element<'static, Message> {
    container(space().width(Fill).height(1))
        .style(move |theme| container::Style::default().background(color(theme)))
        .into()
}

pub(super) fn menu_scroll<'a>(
    content: impl Into<Element<'a, Message>>,
) -> iced::widget::Scrollable<'a, Message> {
    use iced::widget::scrollable::{Direction, Scrollbar};
    super::reading_scroll::styled(content).direction(Direction::Vertical(
        Scrollbar::new().width(3).scroller_width(3).margin(3),
    ))
}

/// A size as typed. Half the shipped languages write a half as 12,5.
fn typed_size(typed: &str) -> Option<f32> {
    typed.trim().replace(',', ".").parse().ok()
}

/// The Notes sidebar's one utility row and the 28-point controls in it.
pub(super) const NOTE_UTILITY_ROW: f32 = 32.0;
pub(super) const NOTE_ACTION_SIZE: f32 = 28.0;

#[cfg(test)]
mod note_card_tests;

impl PdfWindow {
    fn apply_palette_color(
        &mut self,
        palette: ColorPalette,
        color: Rgb,
        preview: bool,
    ) -> Task<Message> {
        let setting = match palette {
            ColorPalette::Pen => ToolSetting::PenColor(color),
            ColorPalette::Highlight => ToolSetting::HighlightColor(TextMarkup::Highlight, color),
            ColorPalette::Line => {
                let style = self
                    .viewer()
                    .map(|v| v.edit.highlight_style())
                    .filter(|s| *s != TextMarkup::Highlight)
                    .unwrap_or(TextMarkup::Underline);
                ToolSetting::HighlightColor(style, color)
            }
            ColorPalette::Text => ToolSetting::TextColor(color),
            ColorPalette::Note => ToolSetting::NoteColor(color),
        };
        self.viewer_update(PdfMessage::Editing(if preview {
            EditMessage::PreviewToolSetting(setting, false)
        } else {
            EditMessage::ToolSetting(setting, false)
        }))
    }
}
