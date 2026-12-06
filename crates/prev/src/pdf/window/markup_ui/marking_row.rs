//! The PDF's marking strip. The image editor keeps its existing toolbar.
//! A narrow strip moves the same controls into More marking tools.
use super::*;
use super::{arranging, capsules, options};
use crate::ui::reading as bar;
use iced::widget::{Column, Row, button as action, text};
use prev_store::settings::MarkupItem as Item;

pub(super) struct Menus {
    pub shapes: Vec<Entry<Message>>,
    pub signatures: Vec<Entry<Message>>,
    pub line: Vec<Entry<Message>>,
    pub stroke: Vec<Entry<Message>>,
    pub fill: Vec<Entry<Message>>,
    pub text: Vec<Entry<Message>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mark {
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
    pub(super) fn from_item(item: Item) -> Option<Self> {
        Some(match item {
            Item::Pen => Pen,
            Item::Eraser => Eraser,
            Item::Highlight => Highlight,
            Item::Text => Text,
            Item::Shape => Shape,
            Item::Note => Note,
            Item::Sign => Sign,
            Item::Redact => Redact,
            _ => return None,
        })
    }

    pub(super) fn active(self, viewer: &PdfViewer) -> bool {
        matches!(
            (self, viewer.edit.tool),
            (Pen, Tool::Sketch) | (Highlight, Tool::Highlight(_)) | (Shape, Tool::Shape(_))
        ) || self.tool(viewer) == Some(viewer.edit.tool)
    }

    pub(super) fn label(self) -> String {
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
    pub(super) fn glyph(self) -> bar::MarkGlyph {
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
    pub(super) fn options(self) -> Option<Menu> {
        match self {
            Pen => Some(Menu::PenOptions),
            Eraser => Some(Menu::EraserOptions),
            Highlight => Some(Menu::HighlightOptions),
            Text => Some(Menu::TextOptions),
            Note => Some(Menu::NoteOptions),
            Redact => Some(Menu::RedactOptions),
            Shape | Sign => None,
        }
    }

    fn tool(self, viewer: &PdfViewer) -> Option<Tool> {
        match self {
            Pen => Some(Tool::Draw),
            Highlight => Some(Tool::Highlight(viewer.edit.highlight_style())),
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
        let fit = arranging::Fit::new(&self.markup_layout, width);
        let mut shape_items = Some(menus.shapes);
        let mut sign_items = Some(menus.signatures);
        let mut mark = |item: Item, named, in_more, width| {
            let legacy = match item {
                Item::Shape => shape_items.take().map(|items| (Menu::Shapes, items)),
                Item::Sign => sign_items.take().map(|items| (Menu::Signatures, items)),
                _ => None,
            };
            self.mark_button(viewer, item, named, in_more, width, legacy)
        };
        let mut row = Row::new().align_y(Center).spacing(2);
        let mut slots = fit.slots.iter().peekable();
        while let Some(slot) = slots.next() {
            let item = slot.item;
            if item == Item::QuickColors {
                row = row.push(quick_colors(viewer));
            } else if item.parent().is_some() {
                row = row.push(capsules::capsule(
                    self,
                    viewer,
                    item,
                    slot.compact,
                    false,
                    false,
                ));
            } else {
                let tool = mark(item, fit.named, false, slot.width);
                if slots.peek().is_some_and(|next| next.docked) {
                    let mut group = Row::new().align_y(Center).spacing(1).push(tool);
                    while slots.peek().is_some_and(|next| next.docked) {
                        let next = slots.next().unwrap();
                        group = group.push(capsules::capsule(
                            self,
                            viewer,
                            next.item,
                            next.compact,
                            true,
                            false,
                        ));
                    }
                    row = row.push(
                        container(group)
                            .height(30)
                            .align_y(Center)
                            .style(|theme| capsules::outline(theme, 9.0, true)),
                    );
                } else {
                    row = row.push(tool);
                }
            }
        }
        let mut extra = Column::new()
            .width(224)
            .spacing(2)
            .push(options::heading(crate::fl!("markup-more-tools"), 10.0));
        let mut tools = Row::new().align_y(Center).spacing(4);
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
            let label = text(name.clone()).size(10).align_x(Center).width(Fill);
            let face = iced::widget::column![
                icon::icon(glyph, 16),
                container(label).width(Fill).height(24.0)
            ]
            .spacing(3)
            .align_x(Center);
            tools = tools.push(bar::hover(
                options::choice(
                    face,
                    72.0,
                    48.0,
                    viewer.edit.tool == tool,
                    edit(EditMessage::SetTool(tool)),
                ),
                name,
            ));
        }
        extra = extra.push(tools).push(super::super::tips::rule());
        let hidden: Vec<_> = fit
            .hidden
            .iter()
            .copied()
            .chain(
                Item::TOOLS
                    .into_iter()
                    .filter(|item| !self.markup_layout.items.contains(item)),
            )
            .collect();
        if !hidden.is_empty() {
            extra = extra.push(options::heading(crate::fl!("markup-more-hidden"), 10.0));
            for item in hidden {
                if item == Item::QuickColors {
                    extra = extra
                        .push(options::heading(capsules::label(item), 10.0))
                        .push(quick_colors(viewer));
                } else if item.parent().is_some() {
                    extra = extra.push(
                        Row::new()
                            .align_y(Center)
                            .spacing(4)
                            .push(capsules::capsule(self, viewer, item, false, false, true))
                            .push(text(capsules::label(item)).size(10)),
                    );
                } else {
                    extra = extra.push(mark(item, true, true, 197.0));
                }
            }
            extra = extra.push(super::super::tips::rule());
        }
        extra = extra.push(options::heading(crate::fl!("markup-more-extras"), 10.0));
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
            let open = self.menu == Some(menu);
            let control = action(
                Row::new()
                    .align_y(Center)
                    .spacing(6)
                    .push(text(name).size(11))
                    .push(iced::widget::space::horizontal())
                    .push(options::Glyph::Caret.view(open, 12.0, 16.0)),
            )
            .height(24)
            .padding([0, 6])
            .width(Fill)
            .style(move |theme, status| bar::menu_row_style(theme, status, open))
            .on_press(Message::Menu((!open).then_some(menu)));
            extra = extra.push(control);
            if open {
                extra = extra.push(extras(items));
            }
        }
        extra = extra
            .push(super::super::tips::rule())
            .push(options::heading(crate::fl!("markup-more-actions"), 10.0));
        extra = extra.push(menu_action(
            Icon::Delete,
            crate::fl!("markup-delete"),
            viewer
                .edit
                .selected
                .is_some()
                .then(|| edit(EditMessage::Delete)),
        ));
        if self.redaction_count() > 0 {
            extra = extra.push(menu_action(
                Icon::RemoveSelection,
                crate::fl!("markup-apply-redactions"),
                Some(Message::ConfirmRedactions(true)),
            ));
        }
        extra = extra.push(super::super::tips::rule()).push(menu_action(
            Icon::Tune,
            crate::fl!("markup-customize-menu"),
            Some(Message::ArrangeMarkup(arranging::Change::Open)),
        ));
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
        row = row
            .push(iced::widget::space::horizontal())
            .push(ui::popover::popover(
                more,
                open.then(|| {
                    let panel = container(iced::widget::scrollable(extra).height(Length::Shrink))
                        .width(236.0)
                        .max_height(480)
                        .padding(6)
                        .style(bar::menu_surface);
                    container(panel).padding([0, 8]).into()
                }),
                Message::Overflow(None),
            ));
        container(row)
            .width(Fill)
            .height(Fill)
            .align_y(Center)
            .padding([0, 8])
            .into()
    }
    fn mark_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        item: Item,
        named: bool,
        in_more: bool,
        width: f32,
        legacy: Option<(Menu, Vec<Entry<Message>>)>,
    ) -> Element<'a, Message> {
        let mark = Mark::from_item(item).unwrap();
        let selected = mark.active(viewer);
        let label = mark.label();
        let options = mark.options();
        let mut face = Row::new()
            .align_y(Center)
            .spacing(5)
            .push(mark.glyph().image());
        if named {
            face = face.push(text(label.clone()).size(11).wrapping(text::Wrapping::None));
        }
        let message = if let Some((menu, _)) = &legacy {
            Message::Menu((self.menu != Some(*menu)).then_some(*menu))
        } else if let Some(menu) = options.filter(|_| selected && !in_more) {
            Message::MarkupOption(item, menu, false)
        } else {
            edit(EditMessage::SetTool(mark.tool(viewer).unwrap()))
        };
        let control = action(container(face).height(28).align_y(Center))
            .width(width)
            .height(28)
            .padding([0, 7])
            .on_press(message)
            .style(move |theme, status| {
                if in_more {
                    bar::menu_row_style(theme, status, selected)
                } else {
                    bar::choice_style(theme, status, selected)
                }
            });
        let control = if let Some(menu) = options.filter(|_| !in_more) {
            options::corner_caret(
                control.into(),
                selected,
                width,
                Message::MarkupOption(item, menu, false),
            )
        } else {
            control.into()
        };
        let control = bar::hover(
            ui::bound::Bound::new(mark, control),
            if selected && options.is_some() {
                crate::fl!("markup-options", tool = label)
            } else {
                label
            },
        );
        if let Some((menu, items)) = legacy {
            return ui::popover::popover(
                control,
                (self.menu == Some(menu)).then(|| {
                    dropdown::surface(
                        items,
                        if menu == Menu::Signatures {
                            300.0
                        } else {
                            140.0
                        },
                    )
                }),
                Message::Menu(None),
            )
            .into();
        }
        let Some(menu) = options else { return control };
        let open = self.menu == Some(menu)
            && self.markup_option_anchor == Some(item)
            && self.markup_option_in_more == in_more;
        let content = || open.then(|| options::popover(menu, &viewer.edit));
        if in_more {
            let caret = options::choice(
                options::Glyph::Caret.view(open, 12.0, 16.0),
                24.,
                28.,
                false,
                Message::MarkupOption(item, menu, true),
            );
            let caret = ui::popover::popover(caret, content(), Message::Menu(None));
            Row::new().align_y(Center).push(control).push(caret).into()
        } else {
            ui::popover::popover(control, content(), Message::Menu(None)).into()
        }
    }
}

fn quick_colors<'a>(viewer: &PdfViewer) -> Element<'a, Message> {
    let tool = viewer.edit.tool;
    if !tool.has_markup_colors() {
        return iced::widget::space().width(67.0).height(28.0).into();
    }
    let selected = viewer
        .selected_annotation()
        .map(|(_, annotation)| annotation);
    let current = match tool {
        Tool::Highlight(style) => Some(viewer.edit.highlight_color(style)),
        Tool::Draw | Tool::Sketch => viewer.edit.pen_style().color,
        Tool::Note => Some(viewer.edit.note_color()),
        Tool::TextBox => Some(viewer.edit.text_style.text_color),
        _ => {
            selected
                .map_or(viewer.edit.style, |annotation| annotation.style)
                .color
        }
    };
    let swatches = match tool {
        Tool::Highlight(TextMarkup::Highlight) => [
            HIGHLIGHT_COLORS[0],
            HIGHLIGHT_COLORS[1],
            HIGHLIGHT_COLORS[3],
        ],
        Tool::TextBox => [SWATCHES[8], SWATCHES[0], SWATCHES[4]],
        Tool::Note => [palette::NOTES[0], palette::NOTES[3], palette::NOTES[2]],
        _ => [SWATCHES[0], SWATCHES[4], SWATCHES[8]],
    };
    Row::with_children(swatches.into_iter().map(|(color, label)| {
        let setting = match tool {
            Tool::Draw | Tool::Sketch => Some(ToolSetting::PenColor(color)),
            Tool::Highlight(style) => Some(ToolSetting::HighlightColor(style, color)),
            Tool::TextBox => Some(ToolSetting::TextColor(color)),
            Tool::Note => Some(ToolSetting::NoteColor(color)),
            _ => None,
        };
        let msg = setting.map_or(
            EditMessage::Style(StyleChange::Color(Some(color))),
            |setting| EditMessage::ToolSetting(setting, false),
        );
        palette::dot(
            color,
            current == Some(color),
            13.0,
            19.0,
            1.5,
            edit(msg),
            label.into(),
        )
    }))
    .align_y(Center)
    .spacing(5)
    .width(67.0)
    .into()
}

fn menu_action<'a>(glyph: Icon, label: String, message: Option<Message>) -> Element<'a, Message> {
    action(
        iced::widget::row![icon::icon(glyph, 14), text(label).size(11)]
            .spacing(6)
            .align_y(Center),
    )
    .height(27)
    .padding([0, 6])
    .width(Fill)
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press_maybe(message)
    .into()
}

fn extras<'a>(items: Vec<Entry<Message>>) -> Element<'a, Message> {
    let mut column = Column::new().spacing(2).padding([1, 4]);
    for entry in items {
        column = match entry {
            Entry::Item {
                icon: glyph,
                label,
                message,
                checked,
                ..
            } => {
                let mut face = Row::new().align_y(Center).spacing(6);
                if let Some(glyph) = glyph {
                    face = face.push(icon::icon(glyph, 12));
                }
                face = face.push(text(label).size(11));
                column.push(
                    action(face)
                        .height(23)
                        .padding([0, 6])
                        .width(Fill)
                        .on_press(message)
                        .style(move |theme, status| bar::choice_style(theme, status, checked)),
                )
            }
            Entry::Swatches {
                swatches, columns, ..
            } => {
                for group in swatches.chunks(columns) {
                    let mut row = Row::new().spacing(3);
                    for swatch in group {
                        let (fill, label) = match swatch.color {
                            Some(color) => {
                                let rgb = Rgb::new(color.r, color.g, color.b);
                                let label = palette::INK
                                    .iter()
                                    .find(|(value, _)| *value == rgb)
                                    .map_or(String::new(), |(_, name)| (*name).into());
                                (rgb, label)
                            }
                            None => (Rgb::WHITE, crate::fl!("markup-no-color")),
                        };
                        if swatch.color.is_some() {
                            row = row.push(palette::dot(
                                fill,
                                swatch.selected,
                                14.0,
                                21.0,
                                1.5,
                                swatch.message.clone(),
                                label,
                            ));
                        } else {
                            row = row.push(bar::hover(
                                options::choice(
                                    icon::icon(Icon::HorizontalRule, 14),
                                    21.0,
                                    21.0,
                                    swatch.selected,
                                    swatch.message.clone(),
                                ),
                                label,
                            ));
                        }
                    }
                    column = column.push(row);
                }
                column
            }
            Entry::Segments { segments, .. } => {
                column.push(Row::with_children(segments.into_iter().map(|segment| {
                    let face: Element<'a, Message> = segment.icon.map_or_else(
                        || text(segment.label).size(10).into(),
                        |glyph| icon::icon(glyph, 14).into(),
                    );
                    options::choice(face, 27.0, 23.0, segment.selected, segment.message)
                })))
            }
            Entry::Heading(label) => column.push(options::heading(label, 10.0)),
            _ => column,
        };
    }
    column.into()
}
