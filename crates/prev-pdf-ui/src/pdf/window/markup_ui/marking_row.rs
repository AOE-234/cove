//! The PDF and photo marking strip.
//! A narrow strip moves the same controls into More marking tools.
mod overflow;

use super::*;
use super::{arranging, capsules, options};
use crate::shortcuts::ToolKey;
use crate::ui::reading as bar;
use bar::popover::{Placement, anchored_popover};
use iced::widget::{Column, Row, button as action, text};
use prev_store::settings::MarkupItem as Item;

pub(super) fn photo_supported(item: Item) -> bool {
    !matches!(
        item,
        Item::Highlight
            | Item::HighlightColor
            | Item::HighlightStyle
            | Item::Redact
            | Item::RedactFill
            | Item::Reading(_)
            | Item::Favorite(_)
    )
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

#[derive(Clone, Copy)]
enum ToolMenu {
    Options(Menu),
    Legacy(Menu),
}

macro_rules! mark_table {
    ($(
        $mark:ident => (
            $item:ident,
            $fl:literal,
            $glyph:ident,
            $key:ident,
            $menu:expr,
            $tool:expr,
            $help:literal
        )
    ),* $(,)?) => {
        impl Mark {
            const ALL: &'static [Self] = &[$($mark,)*];

            pub(super) fn from_item(item: Item) -> Option<Self> {
                match item {
                    $(Item::$item => Some($mark),)*
                    _ => None,
                }
            }

            pub(super) fn label(self) -> String {
                match self {
                    $($mark => crate::fl!($fl),)*
                }
            }

            pub(super) fn glyph(self) -> bar::MarkGlyph {
                match self {
                    $($mark => bar::MarkGlyph::$glyph,)*
                }
            }

            fn default_shortcut(self) -> ToolKey {
                match self {
                    $($mark => ToolKey::$key,)*
                }
            }

            fn menu(self) -> ToolMenu {
                match self {
                    $($mark => $menu,)*
                }
            }

            fn static_tool(self) -> Option<Tool> {
                match self {
                    $($mark => $tool,)*
                }
            }

            fn help(self) -> &'static str {
                match self {
                    $($mark => $help,)*
                }
            }
        }
    };
}

mark_table! {
    Pen => (Pen, "reading-pen", Pen, Pen, ToolMenu::Options(Menu::PenOptions), Some(Tool::Draw), "Draw freehand on the page."),
    Eraser => (Eraser, "markup-tool-eraser", Eraser, Eraser, ToolMenu::Options(Menu::EraserOptions), Some(Tool::Eraser), "Erase your marks on the page."),
    Highlight => (Highlight, "markup-tool-highlight", Highlight, Highlight, ToolMenu::Options(Menu::HighlightOptions), None, "Mark selected text on the page."),
    Text => (Text, "reading-text", Text, Text, ToolMenu::Options(Menu::TextOptions), Some(Tool::TextBox), "Add a text box to the page."),
    Shape => (Shape, "reading-shape", Shape, Shape, ToolMenu::Legacy(Menu::Shapes), None, "Choose a shape to draw."),
    Note => (Note, "markup-tool-note", Note, Note, ToolMenu::Options(Menu::NoteOptions), Some(Tool::Note), "Click the page where you want to leave a note."),
    Sign => (Sign, "markup-tool-sign", Sign, Signature, ToolMenu::Legacy(Menu::Signatures), None, "Choose a signature or a quick stamp."),
    Redact => (Redact, "markup-tool-redact", Redact, Redact, ToolMenu::Options(Menu::RedactOptions), Some(Tool::Redact), "Mark an area to remove when you apply redactions."),
}

impl PdfViewer {
    pub fn markup_menu() -> impl Iterator<Item = (ToolKey, String)> {
        Mark::ALL
            .iter()
            .map(|mark| (mark.default_shortcut(), mark.label()))
    }

    pub fn active_markup_tool(&self) -> Option<ToolKey> {
        Mark::ALL
            .iter()
            .find(|mark| mark.active(self))
            .map(|mark| mark.default_shortcut())
    }
}

impl Mark {
    pub(super) fn active(self, viewer: &PdfViewer) -> bool {
        matches!(
            (self, viewer.edit.tool),
            (Pen, Tool::Sketch)
                | (Highlight, Tool::Highlight(_))
                | (Shape, Tool::Shape(_))
                | (Sign, Tool::Stamp(_))
        ) || self.tool(viewer) == Some(viewer.edit.tool)
    }

    pub(super) fn glyph_for(self, viewer: &PdfViewer) -> bar::MarkGlyph {
        if self == Eraser
            && viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Object
        {
            bar::MarkGlyph::EraserObject
        } else {
            self.glyph()
        }
    }

    fn shortcut(self, viewer: &PdfViewer, image_mode: bool) -> Option<String> {
        let key = if self == Eraser
            && viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Object
        {
            ToolKey::StrokeEraser
        } else {
            self.default_shortcut()
        };
        if image_mode && !key.photo() {
            return None;
        }
        crate::shortcuts::label(Action::Tool(key))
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
        match self.menu() {
            ToolMenu::Options(menu) => Some(menu),
            ToolMenu::Legacy(_) => None,
        }
    }

    fn legacy(self) -> Option<Menu> {
        match self.menu() {
            ToolMenu::Legacy(menu) => Some(menu),
            ToolMenu::Options(_) => None,
        }
    }

    pub(super) fn tool(self, viewer: &PdfViewer) -> Option<Tool> {
        if self == Highlight {
            Some(Tool::Highlight(viewer.edit.highlight_style()))
        } else {
            self.static_tool()
        }
    }
}

impl PdfWindow {
    pub(in crate::pdf::window) fn markup_toolbar<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Element<'a, Message> {
        if !self.image_mode && self.customizing.is_some() {
            return space().width(Fill).height(arranging::HEIGHT).into();
        }
        container(ui::responsive(move |size| {
            self.reading_marking_row(viewer, size.width)
        }))
        .width(Fill)
        .height(arranging::HEIGHT)
        .align_y(Center)
        .style(bar::paper)
        .into()
    }

    #[cfg(test)]
    pub(in crate::pdf::window) fn test_marking_overflow<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let layout = self.active_markup_layout();
        let fit = arranging::Fit::new(layout.as_ref(), width);
        self.marking_overflow(viewer, width, &fit)
    }

    fn active_markup_layout(&self) -> std::borrow::Cow<'_, prev_store::settings::MarkupBar> {
        if self.image_mode {
            std::borrow::Cow::Owned(prev_store::settings::MarkupBar {
                items: self
                    .markup_layout
                    .items
                    .iter()
                    .copied()
                    .filter(|&item| photo_supported(item))
                    .collect(),
            })
        } else {
            std::borrow::Cow::Borrowed(&self.markup_layout)
        }
    }

    pub(super) fn reading_marking_row<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let layout = self.active_markup_layout();
        let fit = arranging::Fit::new(layout.as_ref(), width);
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
                    false,
                ));
            } else {
                let tool =
                    self.mark_button(viewer, item, fit.named, false, slot.width, Bar::Markup);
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
        let open = self.overflow == Some(Bar::Markup);
        let more = bar::glyph_button(
            bar::Glyph::More,
            crate::fl!("reading-more-marks"),
            Some(Message::Overflow((!open).then_some(Bar::Markup))),
            false,
            17.,
        );
        // A keyboard-opened Signatures menu still needs an anchor when the
        // tool was removed from the strip or moved into its overflow.
        let hidden_signatures = self.menu == Some(Menu::Signatures)
            && !self.main_markup_anchor
            && !self.markup_option_in_more
            && !fit.slots.iter().any(|slot| slot.item == Item::Sign);
        let more = ui::popover::popover(
            more,
            hidden_signatures.then(|| bar_menu(self.signature_menu(), 300.0)),
            Message::Menu(None),
        );
        // Tools stay centred in the window and More stays alone at
        // the right edge; tools slide left only as far as needed to clear More.
        let left = arranging::centred_start(width, fit.span());
        let row = Row::new()
            .align_y(Center)
            .push(space().width(left - arranging::START))
            .push(self.strip_pointers(viewer, true))
            .push(row)
            .push(space::horizontal())
            .push(anchored_popover(
                more,
                open.then(|| ui::in_front(|| self.marking_overflow(viewer, width, &fit))),
                Placement::MarkupMore,
                true,
                Message::Overflow(None),
            ));
        container(row)
            .width(Fill)
            .height(Fill)
            .align_y(Center)
            .padding([0, 8])
            .into()
    }

    pub(in crate::pdf::window) fn main_markup_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        item: Item,
        width: f32,
        in_more: bool,
    ) -> Element<'a, Message> {
        if item.parent().is_some() {
            let control = capsules::capsule(self, viewer, item, true, false, in_more, true);
            if in_more {
                return container(
                    iced::widget::row![control, text(capsules::label(item)).size(12.)]
                        .align_y(Center)
                        .spacing(8),
                )
                .height(30.)
                .align_y(Center)
                .padding([0, 6])
                .into();
            }
            return container(control).center_x(width).center_y(30.).into();
        }
        self.mark_button(viewer, item, in_more, in_more, width, Bar::Main)
    }

    pub(super) fn mark_button<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        item: Item,
        named: bool,
        in_more: bool,
        width: f32,
        row: Bar,
    ) -> Element<'a, Message> {
        if let Item::Reading(_) = item {
            return self.strip_reading_button(
                viewer,
                super::super::reading_bar::customize::Item::from_strip(item),
                named,
                width,
                in_more,
            );
        }
        if let Item::Favorite(id) = item {
            return self.favorite_button(viewer, id, named, width, in_more);
        }
        let mark = Mark::from_item(item).unwrap();
        let legacy = mark.legacy();
        let main = row == Bar::Main;
        let anchored = self.main_markup_anchor == main && self.markup_option_in_more == in_more;
        let selected = mark.active(viewer);
        let label = mark.label();
        let display_label = if mark == Eraser {
            options::eraser_name(viewer.edit.tools.eraser_mode)
        } else {
            label.clone()
        };
        let key_letter = mark.shortcut(viewer, self.image_mode);
        let options = mark.options();
        let mut face = Row::new()
            .align_y(Center)
            .spacing(5)
            .push(mark.glyph_for(viewer).image());
        if named {
            face = face.push(text(label).size(11).wrapping(text::Wrapping::None));
        }
        if in_more && let Some(letter) = key_letter.clone() {
            face = face
                .push(space::horizontal())
                .push(text(letter).size(bar::MENU_SHORTCUT_SIZE).style(hint_style));
        }
        if in_more && legacy.is_some() {
            if key_letter.is_none() {
                face = face.push(space::horizontal());
            }
            face = face.push(icon::icon(Icon::ChevronLeft, 14));
        }
        let message = if let Some(menu) = legacy {
            let next = (!anchored || self.menu != Some(menu)).then_some(menu);
            if main || in_more {
                Message::ToolbarMenu(row, next, in_more)
            } else {
                Message::Menu(next)
            }
        } else if let Some(menu) = options.filter(|_| selected) {
            if main {
                Message::MainMarkupOption(item, menu, in_more)
            } else {
                Message::MarkupOption(item, menu, in_more)
            }
        } else {
            edit(EditMessage::SetTool(mark.tool(viewer).unwrap()))
        };
        let options_open = options.is_some_and(|menu| {
            self.menu == Some(menu) && self.markup_option_anchor == Some(item) && anchored
        }) || legacy.is_some_and(|menu| anchored && self.menu == Some(menu));
        let tip = if options.is_some() && selected && !in_more {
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
        .width(if in_more {
            Length::Fill
        } else {
            Length::Fixed(width)
        })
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
        let control = ui::bound::Bound::new(mark, btn);
        let control = if in_more {
            self.reading
                .commands(
                    self.markup_option_in_more
                        || self.markup_extras.is_open()
                        || self.open_menu.is_open()
                        || self.menu == Some(Menu::Pages),
                )
                .help(control, mark.help())
        } else {
            bar::hover(control, tip)
        };
        if let Some(menu) = legacy {
            if in_more && menu == Menu::Shapes {
                let shape_tool = match viewer.edit.tool {
                    Tool::Shape(shape) => Some(shape),
                    _ => None,
                };
                return anchored_popover(
                    control,
                    options_open.then(|| {
                        let rows = Column::with_children(
                            crate::pdf::markup::Shape::ALL.iter().map(|&shape| {
                                bar::controls::choice_row(
                                    shape_icon(shape),
                                    crate::shortcuts::hint(
                                        shape.label(),
                                        Action::Tool(ToolKey::Draw(shape)),
                                    ),
                                    "",
                                    shape_tool == Some(shape),
                                    Some(edit(EditMessage::SetTool(Tool::Shape(shape)))),
                                )
                            }),
                        );
                        bar::document::menu_padded(rows, 205., 6.)
                    }),
                    Placement::Submenu {
                        pinned: true,
                        width: 205.,
                        inset: 9.,
                    },
                    true,
                    Message::Menu(None),
                );
            }
            let content = options_open.then(|| {
                if menu == Menu::Signatures {
                    bar_menu(self.signature_menu(), 300.)
                } else {
                    bar_menu(Self::shape_entries(viewer.edit.tool), 140.)
                }
            });
            return attached_tool(control, content, in_more);
        }
        let Some(menu) = options else { return control };
        let content = options_open.then(|| option_card(self, viewer, menu, row == Bar::Main));
        attached_tool(control, content, in_more)
    }

    fn shape_entries(tool: Tool) -> Vec<Entry<Message>> {
        let shape_tool = match tool {
            Tool::Shape(shape) => Some(shape),
            _ => None,
        };
        crate::pdf::markup::Shape::ALL
            .iter()
            .map(|&shape| {
                Entry::item(
                    crate::shortcuts::hint(shape.label(), Action::Tool(ToolKey::Draw(shape))),
                    edit(EditMessage::SetTool(Tool::Shape(shape))),
                )
                .icon(shape_icon(shape))
                .checked(shape_tool == Some(shape))
            })
            .collect()
    }
}

/// A tool's open options, in front of the markup row or in the main bar.
pub(super) fn option_card<'a>(
    window: &'a PdfWindow,
    viewer: &PdfViewer,
    menu: Menu,
    main: bool,
) -> Element<'a, Message> {
    let card = || options::popover(window, menu, &viewer.edit);
    if main { card() } else { ui::in_front(card) }
}

pub(super) fn attached_tool<'a>(
    anchor: impl Into<Element<'a, Message>>,
    content: Option<Element<'a, Message>>,
    in_more: bool,
) -> Element<'a, Message> {
    if in_more {
        anchored_popover(
            anchor,
            content,
            Placement::ToolCard,
            true,
            Message::Menu(None),
        )
    } else {
        ui::popover::popover(anchor, content, Message::Menu(None))
    }
}

/// A drop-down's entries on the surface every bar panel shares.
fn bar_menu<'a>(entries: Vec<Entry<Message>>, width: f32) -> Element<'a, Message> {
    container(dropdown::rows(entries, width))
        .padding([6, 0])
        .style(bar::menu_surface)
        .into()
}
