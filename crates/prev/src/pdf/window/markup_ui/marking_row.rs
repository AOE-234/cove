//! The PDF's marking strip. The image editor keeps its existing toolbar.
//! A narrow strip moves the same controls into More marking tools.
use super::*;
use crate::ui::reading as bar;
use iced::widget::{button as action, text};

pub(super) struct Menus {
    pub shapes: Vec<Entry<Message>>,
    pub highlight: Vec<Entry<Message>>,
    pub signatures: Vec<Entry<Message>>,
    pub line: Vec<Entry<Message>>,
    pub stroke: Vec<Entry<Message>>,
    pub fill: Vec<Entry<Message>>,
    pub text: Vec<Entry<Message>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mark {
    Pen,
    Eraser,
    Highlight,
    Text,
    Shape,
    Note,
    Sign,
    Redact,
}
use Mark::*;
impl Mark {
    fn label(self) -> String {
        match self {
            Pen => crate::fl!("reading-pen"),
            Eraser => crate::fl!("markup-tool-eraser"),
            Highlight => crate::fl!("markup-tool-highlight"),
            Text => crate::fl!("reading-text"),
            Shape => crate::fl!("reading-shape"),
            Note => crate::fl!("markup-tool-note"),
            Sign => crate::fl!("markup-tool-sign"),
            Redact => crate::fl!("markup-tool-redact"),
        }
    }
    fn glyph(self) -> bar::MarkGlyph {
        match self {
            Pen => bar::MarkGlyph::Pen,
            Eraser => bar::MarkGlyph::Eraser,
            Highlight => bar::MarkGlyph::Highlight,
            Text => bar::MarkGlyph::Text,
            Shape => bar::MarkGlyph::Shape,
            Note => bar::MarkGlyph::Note,
            Sign => bar::MarkGlyph::Sign,
            Redact => bar::MarkGlyph::Redact,
        }
    }
    fn tool(self) -> Option<Tool> {
        match self {
            Pen => Some(Tool::Draw),
            Eraser => Some(Tool::Eraser),
            Text => Some(Tool::TextBox),
            Note => Some(Tool::Note),
            Redact => Some(Tool::Redact),
            _ => None,
        }
    }
}

impl PdfWindow {
    pub(super) fn reading_marking_row<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        menus: Menus,
    ) -> Element<'a, Message> {
        let tool = viewer.edit.tool;
        let buttons = [
            (Pen, None),
            (Eraser, None),
            (Highlight, Some((Menu::Highlight, menus.highlight))),
            (Text, None),
            (Shape, Some((Menu::Shapes, menus.shapes))),
            (Note, None),
            (Sign, Some((Menu::Signatures, menus.signatures))),
            (Redact, None),
        ];
        let mut row = iced::widget::Row::new().align_y(Center).spacing(2);
        let mut extra = iced::widget::Column::new().width(220).spacing(2);
        // Size translated labels from the actual text. Drop names before
        // dropping tools; in More, every hidden control regains its name.
        let name_width: f32 = buttons
            .iter()
            .map(|(m, _)| ui::font::measure(&m.label(), Type::LabelSmall) + 38.)
            .sum();
        let dots_width = if tool.has_markup_colors() { 70. } else { 0. };
        let named = width >= name_width + dots_width + 64.;
        let capacity = ((width - dots_width - 52.) / 32.).floor().clamp(0., 8.) as usize;
        for (index, (mark, menu)) in buttons.into_iter().enumerate() {
            let hidden = !named && index >= capacity;
            let label = mark.label();
            let selected = matches!(
                (mark, tool),
                (Highlight, Tool::Highlight(_)) | (Shape, Tool::Shape(_))
            ) || mark.tool() == Some(tool);
            let mut face = iced::widget::row![mark.glyph().image()]
                .align_y(Center)
                .spacing(5);
            if named || hidden {
                face = face.push(text(label.clone()).size(11));
            }
            let msg = menu.as_ref().map_or_else(
                || edit(EditMessage::SetTool(mark.tool().unwrap())),
                |(menu, _)| Message::Menu((self.menu != Some(*menu)).then_some(*menu)),
            );
            let b = bar::hover(
                ui::bound::Bound::new(
                    mark,
                    action(container(face).height(28).align_y(Center))
                        .height(28)
                        .padding([0, 7])
                        .on_press(msg)
                        .style(move |t, s| bar::choice_style(t, s, selected)),
                ),
                label,
            );
            let entry = match menu {
                Some((menu, items)) => ui::popover::popover(
                    b,
                    (self.menu == Some(menu)).then(|| {
                        dropdown::surface(items, if menu == Menu::Signatures { 300. } else { 140. })
                    }),
                    Message::Menu(None),
                )
                .into(),
                None => b,
            };
            if hidden {
                extra = extra.push(entry);
            } else {
                row = row.push(entry);
            }
        }
        if tool.has_markup_colors() {
            let selected = viewer.selected_annotation().map(|(_, a)| a);
            let current = match tool {
                Tool::Highlight(_) => Some(viewer.edit.markup_color),
                Tool::TextBox => Some(
                    selected
                        .filter(|a| a.kind == Kind::FreeText)
                        .map_or(viewer.edit.text_style, |a| a.style)
                        .text_color,
                ),
                _ => selected.map_or(viewer.edit.style, |a| a.style).color,
            };
            let mut dots = iced::widget::Row::new().align_y(Center).spacing(5);
            let palette = if matches!(tool, Tool::Highlight(_)) {
                [
                    HIGHLIGHT_COLORS[0],
                    HIGHLIGHT_COLORS[1],
                    HIGHLIGHT_COLORS[2],
                ]
            } else {
                [SWATCHES[3], SWATCHES[7], SWATCHES[0]]
            };
            for (color, label) in palette {
                let msg = match tool {
                    Tool::Highlight(_) => EditMessage::MarkupColor(color),
                    Tool::TextBox => EditMessage::Style(StyleChange::TextColor(color)),
                    _ => EditMessage::Style(StyleChange::Color(Some(color))),
                };
                let selected = current == Some(color);
                let dot = container(iced::widget::space())
                    .width(13)
                    .height(13)
                    .style(move |_| {
                        container::Style::default()
                            .background(to_color(color))
                            .border(iced::border::rounded(7))
                    });
                dots = dots.push(bar::hover(
                    action(dot)
                        .padding(2)
                        .style(move |t, s| {
                            let mut style = bar::choice_style(t, s, false);
                            style.border = iced::border::rounded(10)
                                .width(if selected { 1.5 } else { 0. })
                                .color(to_color(color));
                            style
                        })
                        .on_press(edit(msg)),
                    label.into(),
                ));
            }
            if width > 145. {
                row = row.push(dots);
            } else {
                extra = extra.push(dots);
            }
        }
        let plain = |glyph, name: String, msg: Option<Message>| {
            action(
                iced::widget::row![icon::icon(glyph, 14), text(name).size(12)]
                    .spacing(6)
                    .align_y(Center),
            )
            .padding([4, 6])
            .width(Fill)
            .style(|t, s| bar::choice_style(t, s, false))
            .on_press_maybe(msg)
        };
        for (glyph, name, tool) in [
            (
                Icon::ArrowSelector,
                crate::fl!("markup-tool-select"),
                Tool::Select,
            ),
            (
                Icon::HighlightAlt,
                crate::fl!("markup-tool-area"),
                Tool::Area,
            ),
            (
                Icon::Gesture,
                crate::fl!("markup-tool-sketch"),
                Tool::Sketch,
            ),
        ] {
            extra = extra.push(plain(glyph, name, Some(edit(EditMessage::SetTool(tool)))));
        }
        for (name, menu, items) in [
            (
                crate::fl!("markup-shape-style"),
                Menu::LineStyle,
                menus.line,
            ),
            (
                crate::fl!("markup-border-color"),
                Menu::BorderColor,
                menus.stroke,
            ),
            (crate::fl!("markup-fill-color"), Menu::FillColor, menus.fill),
            (crate::fl!("markup-text-style"), Menu::TextStyle, menus.text),
        ] {
            extra = extra.push(
                dropdown::menu(name, items).open(self.menu == Some(menu), move |on| {
                    Message::Menu(on.then_some(menu))
                }),
            );
        }
        extra = extra.push(plain(
            Icon::Delete,
            crate::fl!("markup-delete"),
            viewer
                .edit
                .selected
                .is_some()
                .then(|| edit(EditMessage::Delete)),
        ));
        if self.redaction_count() > 0 {
            extra = extra.push(plain(
                Icon::RemoveSelection,
                crate::fl!("markup-apply-redactions"),
                Some(Message::ConfirmRedactions(true)),
            ));
        }
        let open = self.overflow == Some(super::super::Bar::Markup);
        let more = bar::glyph_button(
            bar::Glyph::More,
            crate::fl!("reading-more-marks"),
            Some(Message::Overflow(
                (!open).then_some(super::super::Bar::Markup),
            )),
            false,
            17.,
        );
        row = row.push(ui::popover::popover(
            more,
            open.then(|| ui::popover::surface(iced::widget::scrollable(extra))),
            Message::Overflow(None),
        ));
        container(row)
            .width(Fill)
            .height(Fill)
            .align_y(Center)
            .padding([0, 8])
            .into()
    }
}
