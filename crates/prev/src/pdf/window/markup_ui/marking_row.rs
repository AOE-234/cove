//! The PDF's marking strip. The image editor keeps its existing toolbar.
//! A narrow strip moves the same controls into More marking tools.
use super::*;
use super::{arranging, capsules, options};
use crate::ui::reading as bar;
use bar::cascade::{Cascade, Event as Branch};
use bar::popover::{Placement, anchored_popover};
use iced::widget::{Column, Row, button as action, text};
use prev_store::settings::MarkupItem as Item;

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

    fn shortcut(self, viewer: &PdfViewer, image_mode: bool) -> Option<String> {
        use crate::shortcuts::ToolKey;
        let key = match self {
            Pen => ToolKey::Pen,
            Eraser if viewer.edit.tools.eraser_mode == prev_store::settings::EraserMode::Object => {
                ToolKey::StrokeEraser
            }
            Eraser => ToolKey::Eraser,
            Highlight => ToolKey::Highlight,
            Text => ToolKey::Text,
            Shape => ToolKey::Shape,
            Note => ToolKey::Note,
            Redact => ToolKey::Redact,
            Sign => ToolKey::Signature,
        };
        if image_mode && !key.photo() {
            return None;
        }
        crate::shortcuts::label(Action::Tool(key))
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
    ) -> Element<'a, Message> {
        let fit = arranging::Fit::new(&self.markup_layout, width);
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
        // A keyboard-opened Signatures menu still needs an anchor when the
        // tool was removed from the strip or moved into its overflow.
        let hidden_signatures = self.menu == Some(Menu::Signatures)
            && !self.main_markup_anchor
            && !self.markup_option_in_more
            && !fit.slots.iter().any(|slot| slot.item == Item::Sign);
        let more = ui::popover::popover(
            more,
            hidden_signatures.then(|| dropdown::surface(self.signature_menu(), 300.0)),
            Message::Menu(None),
        );
        // Wish #146 (the reader: "bring back the old but keep centered" and "id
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
            .push(anchored_popover(
                more,
                open.then(|| self.marking_overflow(viewer, width, &fit)),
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

    /// The marking strip is laid out on every stroke update. Build the
    /// menus, palettes and shortcut descriptions only while in use.
    fn marking_overflow<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        fit: &arranging::Fit,
    ) -> Element<'a, Message> {
        let mut extra = Column::new().width(Fill).spacing(2);
        let panel_width = (width - 166.).clamp(216., 272.);
        let shape_in_more =
            fit.hidden.contains(&Item::Shape) || !self.markup_layout.items.contains(&Item::Shape);
        // Keep every trigger reachable. When a third column would land
        // over the shapes, put style choices beside them in the principal
        // menu and reuse the one free column for all three branches.
        let branches = MarkupBranches {
            state: self.markup_extras,
            width: (width - panel_width - 4.).clamp(162., 188.),
            compact: shape_in_more || width < panel_width + 2. * 188. + 8.,
        };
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
                                .push(capsules::capsule(
                                    self, viewer, item, false, false, true, false,
                                ))
                                .push(text(capsules::label(item)).size(12.5)),
                        )
                        .height(30)
                        .align_y(Center)
                        .padding([0, 6]),
                    );
                } else {
                    extra =
                        extra.push(self.mark_button(viewer, item, true, true, 232., Bar::Markup));
                }
            }
            extra = extra.push(super::super::tips::rule());
        }
        // Quick selection tools in compact centered rows (Sketch removed per the reader Dec 6:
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
        let branch_open = if branches.compact {
            branches.state.target.is_some()
        } else {
            branches.state.root_open
        };
        let commands = self
            .reading
            .commands(branch_open || self.markup_option_in_more);
        for (sf, fallback, name, shortcut, tool, help) in [
            (
                "cursorarrow",
                Icon::ArrowSelector,
                crate::fl!("markup-tool-select"),
                crate::shortcuts::label(Action::Pointer(false)).unwrap_or_default(),
                Tool::Select,
                "Select text or a mark on the page.",
            ),
            (
                "rectangle.dashed",
                Icon::HighlightAlt,
                crate::fl!("markup-tool-area"),
                crate::shortcuts::label(Action::Tool(crate::shortcuts::ToolKey::Area))
                    .unwrap_or_default(),
                Tool::Area,
                "Drag to select a rectangular part of the page.",
            ),
        ] {
            extra = extra.push(commands.help(
                menu_sf_row(
                    sf,
                    fallback,
                    name,
                    shortcut,
                    viewer.edit.tool == tool,
                    false,
                    Some(edit(EditMessage::SetTool(tool))),
                ),
                help,
            ));
        }
        extra = extra.push(super::super::tips::rule());

        let (style, text_style) = Self::marking_styles(viewer);
        let styles = |rows: Column<'a, Message>| {
            rows.push(branches.row(
                Some(Menu::LineStyle),
                "paintpalette",
                Icon::Tune,
                crate::fl!("markup-shape-style"),
                || {
                    iced::widget::column![
                        line_choices(style.line_width, style.dashed),
                        bar::document::menu_label(crate::fl!("markup-border-color")),
                        extras(Self::shape_colors(style.color, StyleChange::Color)),
                        bar::document::menu_label(crate::fl!("markup-fill-color")),
                        extras(Self::shape_colors(style.fill, StyleChange::Fill)),
                    ]
                    .spacing(3)
                },
            ))
            .push(branches.row(
                Some(Menu::TextStyle),
                "textformat",
                Icon::TextFields,
                crate::fl!("markup-text-style"),
                || Column::new().push(extras(Self::text_options(text_style, false))),
            ))
        };
        let shape_choices = || branches.shapes(viewer.edit.tool);
        extra = if shape_in_more {
            // Shape already contains all ten choices, including the five extras.
            styles(extra)
        } else if branches.compact {
            styles(extra.push(branches.row(
                Some(Menu::Shapes),
                "square.on.circle",
                Icon::Shapes,
                crate::fl!("markup-more-shapes"),
                shape_choices,
            )))
        } else {
            extra.push(branches.row(
                None,
                "square.on.circle",
                Icon::Shapes,
                crate::fl!("markup-more-extras"),
                || styles(shape_choices().push(super::super::tips::rule())),
            ))
        };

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
        extra = extra.push(
            commands.help(
                menu_sf_row(
                    "arrow.uturn.backward",
                    Icon::Undo,
                    crate::fl!("markup-undo"),
                    crate::shortcuts::label(Action::Undo).unwrap_or_default(),
                    false,
                    false,
                    history
                        .can_undo()
                        .then_some(Message::ReadingShortcut(Action::Undo)),
                ),
                "Undo your last change.",
            ),
        );
        extra = extra.push(
            commands.help(
                menu_sf_row(
                    "arrow.uturn.forward",
                    Icon::Redo,
                    crate::fl!("markup-redo"),
                    crate::shortcuts::label(Action::Redo).unwrap_or_default(),
                    false,
                    false,
                    history
                        .can_redo()
                        .then_some(Message::ReadingShortcut(Action::Redo)),
                ),
                "Put back the change you just undid.",
            ),
        );
        if viewer.edit.selected.is_some() {
            extra = extra.push(commands.help(
                menu_sf_row(
                    "delete.left",
                    Icon::Delete,
                    crate::fl!("markup-delete"),
                    "⌫",
                    false,
                    false,
                    Some(edit(EditMessage::Delete)),
                ),
                "Remove the selected mark.",
            ));
        }
        if self.redaction_count() > 0 {
            extra = extra.push(commands.help(
                menu_sf_row(
                    "rectangle.fill",
                    Icon::RemoveSelection,
                    crate::fl!("markup-apply-redactions"),
                    "",
                    false,
                    false,
                    Some(Message::ConfirmRedactions(true)),
                ),
                "Review the marked areas before removing their contents.",
            ));
        }
        let has_markups = !self.image_mode
            && self
                .notes
                .iter()
                .any(|(_, notes)| notes.iter().any(Self::note_in_sidebar));
        extra = extra.push(commands.help(
            menu_sf_row(
                "trash",
                Icon::Delete,
                crate::fl!("markup-clear-all"),
                "",
                false,
                true,
                has_markups.then_some(Message::ClearNotes),
            ),
            "Review and confirm clearing the marks from this document.",
        ));
        extra = extra.push(super::super::tips::rule()).push(commands.help(
            menu_sf_row(
                "gearshape",
                Icon::Settings,
                crate::fl!("menu-settings"),
                crate::shortcuts::label(Action::Settings).unwrap_or_default(),
                false,
                false,
                Some(Message::OpenSettings),
            ),
            "Change how Cove looks and works.",
        ));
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
        .width(panel_width)
        .max_height(520)
        .padding([6, 0])
        .style(bar::menu_surface);
        panel.into()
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

    fn mark_button<'a>(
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
        let legacy = match item {
            Item::Shape => Some(Menu::Shapes),
            Item::Sign => Some(Menu::Signatures),
            _ => None,
        };
        let main = row == Bar::Main;
        let anchored = self.main_markup_anchor == main && self.markup_option_in_more == in_more;
        let mark = Mark::from_item(item).unwrap();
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
            face = face.push(text(label.clone()).size(11).wrapping(text::Wrapping::None));
        }
        if in_more && let Some(letter) = key_letter.clone() {
            face = face.push(iced::widget::space::horizontal()).push(
                text(letter)
                    .size(bar::MENU_SHORTCUT_SIZE)
                    .style(|theme| text::Style {
                        color: Some(bar::paper_hint(theme)),
                    }),
            );
        }
        if in_more && legacy.is_some() {
            if key_letter.is_none() {
                face = face.push(iced::widget::space::horizontal());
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
        // Clean arrowless pills (the reader Dec 6 rule): single-click inactive selects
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
            let help = match mark {
                Pen => "Draw freehand on the page.",
                Eraser => "Erase your marks on the page.",
                Highlight => "Mark selected text on the page.",
                Text => "Add a text box to the page.",
                Shape => "Choose a shape to draw.",
                Note => "Click the page where you want to leave a note.",
                Sign => "Choose or create a signature.",
                Redact => "Mark an area to remove when you apply redactions.",
            };
            self.reading
                .commands(
                    self.markup_option_in_more
                        || self.markup_extras.is_open()
                        || self.open_menu.is_open()
                        || self.menu == Some(Menu::Pages),
                )
                .help(control, help)
        } else {
            bar::hover(control, tip)
        };
        if let Some(menu) = legacy {
            if in_more && menu == Menu::Shapes {
                return anchored_popover(
                    control,
                    options_open.then(|| {
                        let rows = Column::with_children(
                            Self::shape_entries(viewer.edit.tool)
                                .into_iter()
                                .filter_map(|item| {
                                    let Entry::Item {
                                        icon,
                                        label,
                                        message,
                                        checked,
                                        ..
                                    } = item
                                    else {
                                        return None;
                                    };
                                    Some(bar::controls::choice_row(
                                        icon.unwrap_or(Icon::Shapes),
                                        label,
                                        "",
                                        checked,
                                        Some(message),
                                    ))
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
                    dropdown::surface(self.signature_menu(), 300.)
                } else {
                    dropdown::surface(Self::shape_entries(viewer.edit.tool), 140.)
                }
            });
            return attached_tool(control, content, in_more);
        }
        let Some(menu) = options else { return control };
        let content = options_open.then(|| options::popover(self, menu, &viewer.edit));
        attached_tool(control, content, in_more)
    }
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

fn menu_sf_row<'a>(
    sf_name: &'static str,
    fallback: Icon,
    label: String,
    shortcut: impl Into<String>,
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
    let shortcut = shortcut.into();
    if matches!(message, Some(Message::MarkupExtras(_))) {
        content = content.push(iced::widget::space::horizontal()).push(
            icon::icon(Icon::ChevronLeft, 14).style(move |theme| text::Style {
                color: Some(if selected {
                    bar::accent(theme)
                } else {
                    bar::paper_hint(theme)
                }),
            }),
        );
    } else if !shortcut.is_empty() {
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

struct MarkupBranches {
    state: Cascade<Menu>,
    width: f32,
    compact: bool,
}

impl MarkupBranches {
    fn row<'a>(
        &self,
        target: Option<Menu>,
        symbol: &'static str,
        fallback: Icon,
        title: String,
        build: impl FnOnce() -> Column<'a, Message>,
    ) -> Element<'a, Message> {
        let (open, pinned) = match target {
            Some(_) => (self.state.target == target, self.state.target_pinned),
            None => (self.state.root_open, self.state.root_pinned),
        };
        let row = menu_sf_row(
            symbol,
            fallback,
            title,
            "",
            open,
            false,
            Some(Message::MarkupExtras(Branch::Pin(target))),
        );
        let mut anchor = iced::widget::mouse_area(row);
        if !open {
            anchor = anchor.on_enter(Message::MarkupExtras(Branch::Hover(target)));
        }
        anchored_popover(
            anchor,
            open.then(|| bar::document::menu_padded(build(), self.width, 6.)),
            Placement::Submenu {
                pinned,
                width: self.width,
                inset: if self.compact || target.is_none() {
                    9.
                } else {
                    6.
                },
            },
            true,
            Message::MarkupExtras(Branch::Leave(target)),
        )
    }

    fn shapes<'a>(&self, selected: Tool) -> Column<'a, Message> {
        use crate::pdf::markup::Shape as DrawShape;
        let mut choices = Column::new();
        for (sf, fallback, title, help, shape) in [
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
            let tool = Tool::Shape(shape);
            let item = menu_sf_row(
                sf,
                fallback,
                title,
                "",
                selected == tool,
                false,
                Some(edit(EditMessage::SetTool(tool))),
            );
            choices = choices.push(if self.compact || self.state.target.is_none() {
                bar::controls::explain(item, help)
            } else {
                item
            });
        }
        choices
    }
}

/// All six existing presets still fit above the two color palettes at 420 × 320.
fn line_choices<'a>(width: f32, dashed: bool) -> Element<'a, Message> {
    let mut choices = Column::new();
    for group in LINE_WIDTHS.chunks(3) {
        choices = choices.push(Row::with_children(group.iter().map(|&value| {
            bar::controls::explain(
                bar::document::segment(
                    text(crate::fl!("markup-line-width", width = value)).size(11),
                    value == width,
                    edit(EditMessage::Style(StyleChange::LineWidth(value))),
                ),
                crate::fl!("markup-extra-shape-style"),
            )
        })));
    }
    iced::widget::column![
        container(choices).padding(2).style(bar::document::field),
        bar::controls::explain(
            bar::controls::choice_row(
                Icon::LineStyle,
                crate::fl!("markup-dashed"),
                "",
                dashed,
                Some(edit(EditMessage::Style(StyleChange::Dashed(!dashed)))),
            ),
            if dashed {
                "Draw a solid outline."
            } else {
                "Draw the outline in short dashes."
            },
        ),
    ]
    .into()
}

fn extras<'a>(items: Vec<Entry<Message>>) -> Element<'a, Message> {
    let mut column = Column::new().spacing(2).padding([1, 1]);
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
                column.push(bar::controls::explain(
                    action(face)
                        .height(23)
                        .padding([0, 6])
                        .width(Fill)
                        .on_press(message)
                        .style(move |theme, status| bar::choice_style(theme, status, checked)),
                    crate::fl!("markup-extra-text-style"),
                ))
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
                    let help = match segment.message {
                        Message::Edit(EditMessage::Style(StyleChange::Align(Align::Left))) => {
                            "Align the text along the left edge."
                        }
                        Message::Edit(EditMessage::Style(StyleChange::Align(Align::Right))) => {
                            "Align the text along the right edge."
                        }
                        _ => "Center the text in the box.",
                    };
                    bar::controls::explain(
                        options::choice(face, 27.0, 23.0, segment.selected, segment.message),
                        help,
                    )
                })))
            }
            Entry::Heading(label) => column.push(options::heading(label, 10.0)),
            _ => column,
        };
    }
    column.into()
}
