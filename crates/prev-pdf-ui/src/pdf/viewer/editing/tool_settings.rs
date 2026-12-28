use iced::Task;
use prev_pdf::annotation::{Font, Kind, Rgb, Style, TextMarkup};
use prev_store::settings::{
    CircleSize, EraserMode, FavoriteFont, HighlightStyle, MarkupTools, RedactFill,
};

use super::{EditMessage, Editing, PdfMessage, PdfViewer, Request, StyleChange, Tool};

/// A single control change, so Settings can merge it with changes made in
/// other windows before refreshing their tool defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolSetting {
    PenColor(Rgb),
    PenWidth(f32),
    HighlightStyle(TextMarkup),
    HighlightColor(TextMarkup, Rgb),
    TextColor(Rgb),
    TextFont(Font),
    TextSize(f32),
    NoteColor(Rgb),
    EraseHighlights(bool),
    EraseTextBoxes(bool),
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
            Self::TextFont(font) => {
                tools.text_font = match font {
                    Font::Helvetica => FavoriteFont::Helvetica,
                    Font::Times => FavoriteFont::Times,
                    Font::Courier => FavoriteFont::Courier,
                };
            }
            Self::TextSize(size) => tools.text_size = size,
            Self::NoteColor(color) => tools.note_color = color.channels(),
            Self::EraseHighlights(enabled) => tools.erase_highlights = enabled,
            Self::EraseTextBoxes(enabled) => tools.erase_text_boxes = enabled,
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
            (Self::TextFont(font), Kind::FreeText) => Some(StyleChange::Font(font)),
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
            Self::TextColor(_) | Self::TextFont(_) | Self::TextSize(_) => Tool::TextBox,
            Self::NoteColor(_) => Tool::Note,
            Self::EraserMode(_)
            | Self::EraserSize(_)
            | Self::EraseHighlights(_)
            | Self::EraseTextBoxes(_) => Tool::Eraser,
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
        // An already active highlighter must draw the style its controls show.
        // Don't replay SetTool here: it also commits drafts and marks selections.
        if self.tools.highlight_style != tools.highlight_style
            && matches!(self.tool, Tool::Highlight(_))
        {
            self.tool = Tool::Highlight(markup_style(tools.highlight_style));
        }
        if self.tools.text_color != tools.text_color {
            self.text_style.text_color = Rgb::from_channels(tools.text_color);
        }
        if self.tools.text_size != tools.text_size {
            self.text_style.font_size = tools.text_size;
        }
        if !self.image_mode && self.tools.text_font != tools.text_font {
            self.text_style.font = match tools.text_font {
                FavoriteFont::Helvetica => Font::Helvetica,
                FavoriteFont::Times => Font::Times,
                FavoriteFont::Courier => Font::Courier,
            };
        }
        self.pen_color_chosen |= self.tools.pen_color != tools.pen_color;
        self.tools = tools;
    }

    pub fn pen_style(&self) -> Style {
        Style {
            color: Some(if self.image_mode && !self.pen_color_chosen {
                super::RED
            } else {
                Rgb::from_channels(self.tools.pen_color)
            }),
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
        preview: bool,
    ) -> Task<PdfMessage> {
        self.edit.previewed = preview.then_some(setting);
        self.edit.pen_color_chosen |= matches!(setting, ToolSetting::PenColor(_));
        let mut tools = self.edit.tools;
        setting.apply(&mut tools);
        if tools != self.edit.tools {
            self.edit.set_tools(tools);
            self.requests.push(Request::MarkupSettingChanged(setting));
        }
        if self.edit.tool == Tool::Select
            && self.edit.text.is_none()
            && let Some((_, selected)) = self.selected_annotation()
            && let Some(change) = setting.style(&selected.kind)
        {
            if preview {
                return Task::none();
            }
            return self.restyle_selected(change);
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

    /// Gives the selected mark the changed style, but for a stamp, which has
    /// none.
    pub(super) fn restyle_selected(&mut self, change: StyleChange) -> Task<PdfMessage> {
        let Some((page, before)) = self.selected_annotation() else {
            return Task::none();
        };
        let before = before.clone();
        let mut after = before.clone();
        change.apply(&mut after.style);
        if before.kind == Kind::Stamp || before.style == after.style || self.marks_wait() {
            return Task::none();
        }
        if after.kind == Kind::FreeText {
            self.refitted(page, &mut after, before.has_spare_height());
        }
        self.change(page, before, after, None, None)
    }
}

impl Editing {
    /// Seed only the editor that the explicit page click just created.
    /// Keep the original empty snapshot, so the normal dirty/commit checks
    /// can tell the template from an untouched blank annotation.
    pub(super) fn prefill_favorite(&mut self) {
        if let Some(value) = self.favorite_text.as_deref()
            && let Some(edit) = &mut self.text
            && edit.fresh
            && edit.content.text().trim().is_empty()
        {
            use iced::widget::text_editor::{Action, Content, Motion};
            edit.content = Content::with_text(value);
            edit.content.perform(Action::Move(Motion::DocumentEnd));
        }
    }

    /// Prepare *new* marks before SetTool handles any selected text. Applying
    /// ordinary ToolSettings here could restyle an existing selected grade.
    pub(in crate::pdf) fn prepare_favorite(
        &mut self,
        favorite: &prev_store::settings::Favorite,
        tools: &mut MarkupTools,
    ) -> Tool {
        use prev_store::settings::FavoriteStyle;
        let color = favorite.color;
        let tool = match &favorite.style {
            FavoriteStyle::Pen { width } => {
                tools.pen_color = color;
                tools.pen_width = *width;
                Tool::Draw
            }
            FavoriteStyle::Highlight { style } => {
                tools.highlight_style = *style;
                if *style == HighlightStyle::Highlight {
                    tools.highlight_color = color;
                } else {
                    tools.line_color = color;
                }
                Tool::Highlight(markup_style(*style))
            }
            FavoriteStyle::Text { font, size, .. } => {
                tools.text_color = color;
                tools.text_size = *size;
                tools.text_font = *font;
                Tool::TextBox
            }
            FavoriteStyle::Note { .. } => {
                tools.note_color = color;
                Tool::Note
            }
        };
        self.set_tools(*tools);
        tool
    }
}
