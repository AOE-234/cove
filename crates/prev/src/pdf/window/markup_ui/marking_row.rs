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
    pub(super) fn glyph_for(self, viewer: &PdfViewer) -> bar::MarkGlyph {
        match self {
            Eraser if viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Object => {
                bar::MarkGlyph::EraserObject
            }
            _ => self.glyph(),
        }
    }

    pub(super) fn shortcut_letter(self, viewer: &PdfViewer, image_mode: bool) -> Option<&'static str> {
        match self {
            Pen => Some("P"),
            Eraser => Some(
                if viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Object {
                    "X"
                } else {
                    "E"
                },
            ),
            Highlight if !image_mode => Some("H"),
            Text => Some("T"),
            Shape => Some("S"),
            Note if !image_mode => Some("N"),
            Redact if !image_mode => Some("R"),
            _ => None,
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
    /// The current setting an active tool's hover help names, if it has one.
    fn setting(self, viewer: &PdfViewer) -> Option<String> {
        use prev_store::settings::{CircleSize, EraserMode};
        let edit = &viewer.edit;
        match self {
            Pen => Some(options::format_pt(edit.pen_style().line_width)),
            // The style, when it is not plain highlighting ("Highlight ·
            // Underline"); "Highlight · Highlight" would say nothing.
            Highlight => (edit.highlight_style() != TextMarkup::Highlight)
                .then(|| super::markup_label(edit.highlight_style()).0),
            Eraser => (edit.tools.eraser_mode == EraserMode::Circle).then(|| {
                match edit.tools.eraser_size {
                    CircleSize::Small => "12 pt",
                    CircleSize::Medium => "24 pt",
                    CircleSize::Large => "44 pt",
                }
                .to_owned()
            }),
            Text => Some(options::format_pt(edit.text_style.font_size)),
            Redact => Some(options::redact_swatch(edit.tools.redact_fill).1),
            Note | Shape | Sign => None,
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
            if item.parent().is_some() {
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
        let mut extra = Column::new().width(260).spacing(2);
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
            extra = extra.push(
                container(options::heading(crate::fl!("markup-more-hidden"), 11.0)).padding(
                    iced::Padding {
                        top: 4.0,
                        right: 8.0,
                        bottom: 4.0,
                        left: 8.0,
                    },
                ),
            );
            for item in hidden {
                if item.parent().is_some() {
                    extra = extra.push(
                        container(
                            Row::new()
                                .align_y(Center)
                                .spacing(8)
                                .push(capsules::capsule(self, viewer, item, false, false, true))
                                .push(text(capsules::label(item)).size(12.5)),
                        )
                        .height(30)
                        .align_y(Center)
                        .padding([0, 6]),
                    );
                } else {
                    extra = extra.push(mark(item, true, true, 232.0));
                }
            }
            extra = extra.push(super::super::tips::rule());
        }
        // Quick selection tools in compact centered rows (Sketch removed per the 6 Dec review:
        // Pen already handles freehand ink cleanly without redundant clutter).
        extra = extra.push(
            container(options::heading(crate::fl!("markup-more-tools"), 11.0)).padding(
                iced::Padding {
                    top: 6.0,
                    right: 8.0,
                    bottom: 4.0,
                    left: 8.0,
                },
            ),
        );
        for (sf, fallback, name, shortcut, tool) in [
            (
                "cursorarrow",
                Icon::ArrowSelector,
                crate::fl!("markup-tool-select"),
                "V",
                Tool::Select,
            ),
            (
                "rectangle.dashed",
                Icon::HighlightAlt,
                crate::fl!("markup-tool-area"),
                "",
                Tool::Area,
            ),
        ] {
            extra = extra.push(menu_sf_row(
                sf,
                fallback,
                name,
                shortcut,
                viewer.edit.tool == tool,
                false,
                Some(edit(EditMessage::SetTool(tool))),
            ));
        }
        extra = extra.push(super::super::tips::rule());

        // Progressive disclosure: "More Shapes & Text" (height(Fill) centers vertically inside 30 pt button)
        let chevron = if self.markup_more_shapes_open {
            "chevron.down"
        } else {
            "chevron.right"
        };
        let disclosure_row = action(
            Row::new()
                .height(Fill)
                .align_y(Center)
                .spacing(10)
                .push(
                    container(bar::sf_symbol(
                        "square.on.circle",
                        Icon::Shapes,
                        14.5,
                        20,
                        false,
                        bar::SymbolTint::Ink,
                    ))
                    .center_x(20)
                    .center_y(20),
                )
                .push(text(crate::fl!("markup-more-extras")).size(13))
                .push(iced::widget::space::horizontal())
                .push(bar::sf_symbol(
                    chevron,
                    Icon::ChevronRight,
                    11.0,
                    14,
                    true,
                    bar::SymbolTint::Hint,
                )),
        )
        .height(30)
        .padding([0, 8])
        .width(Fill)
        .style(|theme, status| bar::menu_row_style(theme, status, false))
        .on_press(Message::ToggleMoreShapes);
        extra = extra.push(disclosure_row);

        if self.markup_more_shapes_open {
            use crate::pdf::markup::Shape as DrawShape;
            for (sf, fallback, title, subtitle, shape) in [
                (
                    "star",
                    Icon::Star,
                    crate::fl!("markup-shape-star"),
                    crate::fl!("markup-extra-star"),
                    DrawShape::Star,
                ),
                (
                    "pentagon",
                    Icon::Hexagon,
                    crate::fl!("markup-shape-polygon"),
                    crate::fl!("markup-extra-polygon"),
                    DrawShape::Polygon,
                ),
                (
                    "bubble.left",
                    Icon::ChatBubble,
                    crate::fl!("markup-shape-speech-bubble"),
                    crate::fl!("markup-extra-bubble"),
                    DrawShape::SpeechBubble,
                ),
                (
                    "magnifyingglass.circle",
                    Icon::Loupe,
                    crate::fl!("markup-shape-loupe"),
                    crate::fl!("markup-extra-loupe"),
                    DrawShape::Loupe,
                ),
                (
                    "circle.lefthalf.filled",
                    Icon::Vignette,
                    crate::fl!("markup-shape-mask"),
                    crate::fl!("markup-extra-mask"),
                    DrawShape::Mask,
                ),
            ] {
                extra = extra.push(menu_extra_row(
                    sf,
                    fallback,
                    title,
                    subtitle,
                    viewer.edit.tool == Tool::Shape(shape),
                    edit(EditMessage::SetTool(Tool::Shape(shape))),
                ));
            }
            let shape_style_open = matches!(
                self.menu,
                Some(Menu::LineStyle | Menu::BorderColor | Menu::FillColor)
            );
            extra = extra.push(menu_extra_row(
                "paintpalette",
                Icon::Tune,
                format!("{}…", crate::fl!("markup-shape-style")),
                crate::fl!("markup-extra-shape-style"),
                shape_style_open,
                Message::Menu((!shape_style_open).then_some(Menu::LineStyle)),
            ));
            if shape_style_open {
                extra = extra
                    .push(extras(menus.line))
                    .push(extras(menus.stroke))
                    .push(extras(menus.fill));
            }
            let text_style_open = self.menu == Some(Menu::TextStyle);
            extra = extra.push(menu_extra_row(
                "textformat",
                Icon::TextFields,
                format!("{}…", crate::fl!("markup-text-style")),
                crate::fl!("markup-extra-text-style"),
                text_style_open,
                Message::Menu((!text_style_open).then_some(Menu::TextStyle)),
            ));
            if text_style_open {
                extra = extra.push(extras(menus.text));
            }
        }

        extra = extra.push(super::super::tips::rule()).push(
            container(options::heading(crate::fl!("markup-more-actions"), 11.0)).padding(
                iced::Padding {
                    top: 6.0,
                    right: 8.0,
                    bottom: 4.0,
                    left: 8.0,
                },
            ),
        );
        let history = &viewer.edit.history;
        extra = extra.push(menu_sf_row(
            "arrow.uturn.backward",
            Icon::Undo,
            crate::fl!("markup-undo"),
            "⌘Z",
            false,
            false,
            history
                .can_undo()
                .then_some(Message::ReadingShortcut(Action::Undo)),
        ));
        extra = extra.push(menu_sf_row(
            "arrow.uturn.forward",
            Icon::Redo,
            crate::fl!("markup-redo"),
            "⇧⌘Z",
            false,
            false,
            history
                .can_redo()
                .then_some(Message::ReadingShortcut(Action::Redo)),
        ));
        if viewer.edit.selected.is_some() {
            extra = extra.push(menu_sf_row(
                "delete.left",
                Icon::Delete,
                crate::fl!("markup-delete"),
                "⌫",
                false,
                false,
                Some(edit(EditMessage::Delete)),
            ));
        }
        if self.redaction_count() > 0 {
            extra = extra.push(menu_sf_row(
                "rectangle.fill",
                Icon::RemoveSelection,
                crate::fl!("markup-apply-redactions"),
                "",
                false,
                false,
                Some(Message::ConfirmRedactions(true)),
            ));
        }
        extra = extra.push(menu_sf_row(
            "slider.horizontal.3",
            Icon::Tune,
            crate::fl!("markup-customize-menu"),
            "",
            false,
            false,
            Some(Message::ArrangeMarkup(arranging::Change::Open)),
        ));
        let has_markups = !self.image_mode
            && self
                .notes
                .iter()
                .any(|(_, notes)| notes.iter().any(Self::note_in_sidebar));
        extra = extra.push(menu_sf_row(
            "trash",
            Icon::Delete,
            crate::fl!("markup-clear-all"),
            "",
            false,
            true,
            has_markups.then_some(Message::ClearNotes),
        ));
        extra = extra.push(super::super::tips::rule()).push(menu_sf_row(
            "gearshape",
            Icon::Settings,
            crate::fl!("menu-settings"),
            "⌘,",
            false,
            false,
            Some(Message::OpenSettings),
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
        // Wish #146 (the user: "bring back the old but keep centered" and "id
        // still have the ... at the edge"): the tools sit centred in the
        // window and More stays alone at the right edge. The overflow rule is
        // 5431ed0's, so the same tools show at every width; if the centred
        // tools would reach into the room that rule keeps for More, they slide
        // left only as far as needed and never cover it.
        let left = arranging::centred_start(width, fit.span());
        let row = Row::new()
            .align_y(Center)
            .push(iced::widget::space().width(left - arranging::START))
            .push(row)
            .push(iced::widget::space::horizontal())
            .push(ui::popover::popover(
                more,
                open.then(|| {
                    let scroll = iced::widget::scrollable(container(extra).padding([0, 9]))
                        .direction(iced::widget::scrollable::Direction::Vertical(
                            iced::widget::scrollable::Scrollbar::new()
                                .width(3)
                                .scroller_width(3)
                                .margin(3),
                        ))
                        .height(Length::Shrink)
                        .style(|theme, status| {
                            let mut st = style::scrollbar(theme, status);
                            super::super::reading_scroll::transparent(&mut st);
                            st
                        });
                    let panel = container(super::super::reading_scroll::decorate(
                        scroll,
                        super::super::reading_scroll::Kind::Menu,
                    ))
                    .width(272.0)
                    .max_height(520)
                    .padding([6, 0])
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
        let display_label = if mark == Eraser {
            options::eraser_name(viewer.edit.tools.eraser_mode)
        } else {
            label.clone()
        };
        let key_letter = mark.shortcut_letter(viewer, self.image_mode);
        let options = mark.options();
        let mut face = Row::new()
            .align_y(Center)
            .spacing(5)
            .push(mark.glyph_for(viewer).image());
        if named {
            face = face.push(text(label.clone()).size(11).wrapping(text::Wrapping::None));
        }
        if in_more && let Some(letter) = key_letter {
            face = face.push(iced::widget::space::horizontal()).push(
                text(letter)
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .style(|theme| text::Style {
                        color: Some(bar::paper_hint(theme)),
                    }),
            );
        }
        let message = if let Some((menu, _)) = &legacy {
            Message::Menu((self.menu != Some(*menu)).then_some(*menu))
        } else if let Some(menu) = options.filter(|_| selected) {
            Message::MarkupOption(item, menu, in_more)
        } else {
            edit(EditMessage::SetTool(mark.tool(viewer).unwrap()))
        };
        let options_open = options.is_some_and(|menu| {
            self.menu == Some(menu)
                && self.markup_option_anchor == Some(item)
                && self.markup_option_in_more == in_more
        }) || legacy
            .as_ref()
            .is_some_and(|(menu, _)| self.menu == Some(*menu));
        // Clean arrowless pills (design rule, 6 Dec): single-click inactive selects
        // tool; clicking active tool (or double-clicking inactive) opens options.
        let tip = if options.is_some() && selected && !in_more {
            // Say the current setting and how to change it: "Pen · 2 pt ·
            // click again for options".
            match mark.setting(viewer) {
                Some(setting) => crate::fl!(
                    "markup-adjust-tip",
                    tool = display_label.clone(),
                    setting = setting
                ),
                None => crate::fl!("markup-adjust-tip-plain", tool = display_label.clone()),
            }
        } else if let Some(letter) = key_letter {
            format!("{display_label}  {letter}")
        } else {
            display_label
        };
        let btn = action(
            container(face)
                .width(Fill)
                .height(30)
                .align_x(if in_more {
                    iced::alignment::Horizontal::Left
                } else {
                    iced::alignment::Horizontal::Center
                })
                .align_y(Center),
        )
        .width(if in_more { Length::Fill } else { Length::Fixed(width) })
        .height(30)
        .padding([0, 7])
        .on_press(message)
        .style(move |theme, status| {
            if in_more {
                bar::menu_row_style(theme, status, selected || options_open)
            } else {
                bar::choice_style(theme, status, selected || options_open)
            }
        });
        let control: Element<'a, Message> = bar::hover(ui::bound::Bound::new(mark, btn), tip);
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
        let content = || open.then(|| options::popover(self, menu, &viewer.edit));
        ui::popover::popover(control, content(), Message::Menu(None)).into()
    }
}

fn menu_sf_row<'a>(
    sf_name: &'static str,
    fallback: Icon,
    label: String,
    shortcut: &'static str,
    selected: bool,
    destructive: bool,
    message: Option<Message>,
) -> Element<'a, Message> {
    let enabled = message.is_some();
    let tint = if !enabled {
        bar::SymbolTint::Disabled
    } else if destructive {
        bar::SymbolTint::Error
    } else if selected {
        bar::SymbolTint::Active
    } else {
        bar::SymbolTint::Ink
    };
    let mut content = Row::new()
        .align_y(Center)
        .spacing(10)
        .push(
            container(bar::sf_symbol(sf_name, fallback, 14.5, 20, false, tint))
                .center_x(20)
                .center_y(20),
        )
        .push(text(label).size(13).style(move |theme| {
            let s = Scheme::of(theme);
            text::Style {
                color: Some(if !enabled {
                    s.disabled
                } else if destructive {
                    s.error
                } else if selected {
                    bar::active_ink(theme)
                } else {
                    s.on_surface
                }),
            }
        }));
    if !shortcut.is_empty() {
        content =
            content
                .push(iced::widget::space::horizontal())
                .push(text(shortcut).size(12).style(move |theme| {
                    let s = Scheme::of(theme);
                    text::Style {
                        color: Some(if enabled { s.hint } else { s.disabled }),
                    }
                }));
    }
    action(container(content).width(Fill).height(30).align_y(Center))
        .height(30)
        .padding([0, 8])
        .width(Fill)
        .style(move |theme, status| bar::menu_row_style(theme, status, selected))
        .on_press_maybe(message)
        .into()
}

fn menu_extra_row<'a>(
    sf_name: &'static str,
    fallback: Icon,
    title: String,
    subtitle: String,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let tint = if selected {
        bar::SymbolTint::Active
    } else {
        bar::SymbolTint::Ink
    };
    let labels =
        Column::new()
            .spacing(1)
            .push(text(title).size(13))
            .push(text(subtitle).size(11).style(|theme| text::Style {
                color: Some(bar::paper_hint(theme)),
            }));
    let content = Row::new()
        .align_y(Center)
        .spacing(10)
        .push(
            container(bar::sf_symbol(sf_name, fallback, 15.0, 20, false, tint))
                .center_x(20)
                .center_y(20),
        )
        .push(labels);
    action(container(content).width(Fill).height(44).align_y(Center))
        .height(44)
        .padding([0, 8])
        .width(Fill)
        .style(move |theme, status| bar::menu_row_style(theme, status, selected))
        .on_press(message)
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
