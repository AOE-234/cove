use iced::Task;
use prev_pdf::annotation::{Kind, Rgb, Style, TextMarkup};
use prev_store::settings::{CircleSize, EraserMode, HighlightStyle, MarkupTools, RedactFill};

use super::{EditMessage, Editing, PdfMessage, PdfViewer, Request, StyleChange, Tool, fit_text};

/// A single control change, so Settings can merge it with changes made in
/// other windows before refreshing their tool defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolSetting {
    PenColor(Rgb),
    PenWidth(f32),
    HighlightStyle(TextMarkup),
    HighlightColor(TextMarkup, Rgb),
    TextColor(Rgb),
    TextSize(f32),
    NoteColor(Rgb),
    EraseHighlights(bool),
    EraserMode(EraserMode),
    EraserSize(CircleSize),
    RedactFill(RedactFill),
}

pub fn markup_style(style: HighlightStyle) -> TextMarkup {
    match style {
        HighlightStyle::Highlight => TextMarkup::Highlight,
        HighlightStyle::Underline => TextMarkup::Underline,
        HighlightStyle::Strikethrough => TextMarkup::StrikeOut,
        HighlightStyle::Squiggly => TextMarkup::Squiggly,
    }
}

fn stored_highlight(style: TextMarkup) -> HighlightStyle {
    match style {
        TextMarkup::Highlight => HighlightStyle::Highlight,
        TextMarkup::Underline => HighlightStyle::Underline,
        TextMarkup::StrikeOut => HighlightStyle::Strikethrough,
        TextMarkup::Squiggly => HighlightStyle::Squiggly,
    }
}

impl ToolSetting {
    pub fn apply(self, tools: &mut MarkupTools) {
        match self {
            Self::PenColor(color) => tools.pen_color = color.channels(),
            Self::PenWidth(width) => tools.pen_width = width,
            Self::HighlightStyle(style) => tools.highlight_style = stored_highlight(style),
            Self::HighlightColor(TextMarkup::Highlight, color) => {
                tools.highlight_color = color.channels();
            }
            Self::HighlightColor(_, color) => tools.line_color = color.channels(),
            Self::TextColor(color) => tools.text_color = color.channels(),
            Self::TextSize(size) => tools.text_size = size,
            Self::NoteColor(color) => tools.note_color = color.channels(),
            Self::EraseHighlights(enabled) => tools.erase_highlights = enabled,
            Self::EraserMode(mode) => tools.eraser_mode = mode,
            Self::EraserSize(size) => tools.eraser_size = size,
            Self::RedactFill(fill) => tools.redact_fill = fill,
        }
    }

    fn style(self, kind: &Kind) -> Option<StyleChange> {
        match (self, kind) {
            (Self::PenColor(color), Kind::Ink(_))
            | (Self::NoteColor(color), Kind::Note)
            | (Self::HighlightColor(_, color), Kind::Markup { .. }) => {
                Some(StyleChange::Color(Some(color)))
            }
            (Self::PenWidth(width), Kind::Ink(_)) => Some(StyleChange::LineWidth(width)),
            (Self::TextColor(color), Kind::FreeText) => Some(StyleChange::TextColor(color)),
            (Self::TextSize(size), Kind::FreeText) => Some(StyleChange::FontSize(size)),
            _ => None,
        }
    }

    fn tool(self, edit: &Editing) -> Tool {
        match self {
            Self::PenColor(_) | Self::PenWidth(_) => match edit.tool {
                Tool::Sketch => Tool::Sketch,
                _ => Tool::Draw,
            },
            Self::HighlightStyle(style) => Tool::Highlight(style),
            Self::HighlightColor(_, _) => Tool::Highlight(edit.highlight_style()),
            Self::TextColor(_) | Self::TextSize(_) => Tool::TextBox,
            Self::NoteColor(_) => Tool::Note,
            Self::EraserMode(_) | Self::EraserSize(_) | Self::EraseHighlights(_) => Tool::Eraser,
            Self::RedactFill(_) => Tool::Redact,
        }
    }
}

pub fn redact_color(fill: RedactFill) -> Option<Rgb> {
    match fill {
        RedactFill::Black => None,
        RedactFill::Charcoal => Some(Rgb::from_rgb8(43, 43, 43)),
        RedactFill::White => Some(Rgb::WHITE),
    }
}

impl Editing {
    pub fn set_tools(&mut self, tools: MarkupTools) {
        if self.tools.text_color != tools.text_color {
            self.text_style.text_color = Rgb::from_channels(tools.text_color);
        }
        if self.tools.text_size != tools.text_size {
            self.text_style.font_size = tools.text_size;
        }
        self.tools = tools;
    }

    pub fn pen_style(&self) -> Style {
        if self.image_mode {
            return self.style;
        }
        Style {
            color: Some(Rgb::from_channels(self.tools.pen_color)),
            line_width: self.tools.pen_width,
            ..Style::default()
        }
    }

    pub fn highlight_style(&self) -> TextMarkup {
        markup_style(self.tools.highlight_style)
    }

    pub fn highlight_color(&self, style: TextMarkup) -> Rgb {
        Rgb::from_channels(if style == TextMarkup::Highlight {
            self.tools.highlight_color
        } else {
            self.tools.line_color
        })
    }

    pub fn note_color(&self) -> Rgb {
        Rgb::from_channels(self.tools.note_color)
    }
}

impl PdfViewer {
    pub(super) fn set_tool_setting(
        &mut self,
        setting: ToolSetting,
        activate: bool,
    ) -> Task<PdfMessage> {
        let mut tools = self.edit.tools;
        setting.apply(&mut tools);
        if tools != self.edit.tools {
            self.edit.set_tools(tools);
            self.requests.push(Request::MarkupSettingChanged(setting));
        }
        if self.edit.tool == Tool::Select
            && self.edit.text.is_none()
            && let Some((page, before)) = self.selected_annotation()
            && let Some(change) = setting.style(&before.kind)
        {
            let before = before.clone();
            let mut after = before.clone();
            change.apply(&mut after.style);
            if before.style == after.style {
                return Task::none();
            }
            if after.kind == Kind::FreeText {
                after.rect = fit_text(&after);
            }
            return self.change(page, before, after, None, None);
        }
        let tool = setting.tool(&self.edit);
        if matches!(setting, ToolSetting::HighlightStyle(_))
            && matches!(self.edit.tool, Tool::Highlight(_))
        {
            self.edit.tool = tool;
        } else if activate && self.edit.tool != tool {
            return self.editing(EditMessage::SetTool(tool));
        }
        Task::none()
    }
}
