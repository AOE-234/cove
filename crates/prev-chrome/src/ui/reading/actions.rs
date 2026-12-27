//! Choices shared by keyboard shortcuts, menus and document windows.

use crate::ui::{self, reading as bar};
use iced::{Color, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAction {
    RotateLeft,
    RotateRight,
    Delete,
    InsertBlank,
    InsertFile,
    Copy,
    Paste,
    Crop,
    SelectAll,
    Export,
    ExportFlattened,
    /// Without highlights, notes or markup.
    ExportClean,
    /// Asks before applying redactions.
    Redact,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CanvasBackdrop {
    #[default]
    Warm,
    Light,
    Dark,
    Check,
}

impl CanvasBackdrop {
    pub const ALL: [Self; 4] = [Self::Warm, Self::Light, Self::Dark, Self::Check];

    pub fn label(self) -> String {
        match self {
            Self::Warm => crate::fl!("reading-backdrop-warm"),
            Self::Light => crate::fl!("reading-backdrop-light"),
            Self::Dark => crate::fl!("reading-backdrop-dark"),
            Self::Check => crate::fl!("reading-backdrop-check"),
        }
    }

    pub fn tip(self) -> String {
        match self {
            Self::Warm => crate::fl!("reading-backdrop-warm-tip"),
            Self::Light => crate::fl!("reading-backdrop-light-tip"),
            Self::Dark => crate::fl!("reading-backdrop-dark-tip"),
            Self::Check => crate::fl!("reading-backdrop-check-tip"),
        }
    }

    pub fn color(self, theme: &Theme) -> Color {
        match self {
            Self::Warm => ui::Scheme::of(theme).surface,
            Self::Light | Self::Check => Color::WHITE,
            Self::Dark => bar::tone(theme, 0x141517, 0x141517),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Rectangle,
    RoundedRectangle,
    Oval,
    Line,
    Arrow,
    Star,
    Polygon,
    SpeechBubble,
    Loupe,
    Mask,
}

impl Shape {
    pub const ALL: [Shape; 10] = [
        Shape::Rectangle,
        Shape::RoundedRectangle,
        Shape::Oval,
        Shape::Line,
        Shape::Arrow,
        Shape::Star,
        Shape::Polygon,
        Shape::SpeechBubble,
        Shape::Loupe,
        Shape::Mask,
    ];

    /// The shape's name in the interface.
    pub fn label(self) -> String {
        match self {
            Shape::Rectangle => crate::fl!("markup-shape-rectangle"),
            Shape::RoundedRectangle => crate::fl!("markup-shape-rounded-rectangle"),
            Shape::Oval => crate::fl!("markup-shape-oval"),
            Shape::Line => crate::fl!("markup-shape-line"),
            Shape::Arrow => crate::fl!("markup-shape-arrow"),
            Shape::Star => crate::fl!("markup-shape-star"),
            Shape::Polygon => crate::fl!("markup-shape-polygon"),
            Shape::SpeechBubble => crate::fl!("markup-shape-speech-bubble"),
            Shape::Loupe => crate::fl!("markup-shape-loupe"),
            Shape::Mask => crate::fl!("markup-shape-mask"),
        }
    }

    /// The subject saved in the file, which stays in English: prev reads
    /// it back to tell loupes and masks from other stamps.
    pub fn subject(self) -> &'static str {
        match self {
            Shape::Rectangle => "Rectangle",
            Shape::RoundedRectangle => "Rounded Rectangle",
            Shape::Oval => "Oval",
            Shape::Line => "Line",
            Shape::Arrow => "Arrow",
            Shape::Star => "Star",
            Shape::Polygon => "Polygon",
            Shape::SpeechBubble => "Speech Bubble",
            Shape::Loupe => "Loupe",
            Shape::Mask => "Mask",
        }
    }

    /// Whether dragging draws from one point to another rather than a box.
    pub fn is_line(self) -> bool {
        matches!(self, Shape::Line | Shape::Arrow)
    }
}
