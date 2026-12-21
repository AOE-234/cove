//! The "More marking tools" overflow popover and its cascading style/shape branches.
use super::super::{arranging, capsules, options, *};
use super::photo_supported;
use crate::shortcuts::ToolKey;
use crate::ui::reading as bar;
use bar::cascade::{Cascade, Event as Branch};
use bar::popover::{Placement, anchored_popover};
use iced::widget::{Column, Row, button as action, text};
use prev_store::settings::MarkupItem as Item;

fn overflow_heading(label: String, top: f32) -> Element<'static, Message> {
    container(options::heading(label, 11.0))
        .padding(iced::Padding {
            top,
            right: 8.0,
            bottom: 4.0,
            left: 8.0,
        })
        .into()
}

fn marking_styles(viewer: &PdfViewer) -> (Style, Style) {
    let selected = viewer
        .selected_annotation()
        .map(|(_, annotation)| annotation);
    let style = selected.map_or(viewer.edit.style, |annotation| annotation.style);
    let text_style = selected
        .filter(|annotation| annotation.kind == Kind::FreeText)
        .map_or(viewer.edit.text_style, |annotation| annotation.style);
    (style, text_style)
}

impl PdfWindow {
    /// The marking strip is laid out on every stroke update. Build the
    /// menus, palettes and shortcut descriptions only while in use.
    pub(super) fn marking_overflow<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
        fit: &arranging::Fit,
    ) -> Element<'a, Message> {
        let mut extra = Column::new().width(Fill).spacing(2);
        let panel_width = (width - 166.).clamp(216., 272.);
        let shape_in_more =
            fit.hidden.contains(&Item::Shape) || !self.markup_layout.items.contains(&Item::Shape);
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
            .filter(|&item| !self.image_mode || photo_supported(item))
            .collect();
        if !hidden.is_empty() {
            extra = extra.push(overflow_heading(crate::fl!("markup-more-hidden"), 4.0));
            for item in hidden {
                extra = extra.push(if item.parent().is_some() {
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
                    .padding([0, 6])
                    .into()
                } else {
                    self.mark_button(viewer, item, true, true, 232., Bar::Markup)
                });
            }
            extra = extra.push(super::super::super::tips::rule());
        }

        let branch_open = if branches.compact {
            branches.state.target.is_some()
        } else {
            branches.state.root_open
        };
        let commands = self
            .reading
            .commands(branch_open || self.markup_option_in_more);
        let key_str = |a| crate::shortcuts::label(a).unwrap_or_default();
        let row_item = |sf, fb, label, key: String, sel, destr, msg, help: &str| {
            commands.help(menu_sf_row(sf, fb, label, key, sel, destr, msg), help)
        };
        extra = extra.push(overflow_heading(crate::fl!("markup-more-tools"), 6.0));
        for (sf, fb, label, action_key, tool, help) in [
            (
                "cursorarrow",
                Icon::ArrowSelector,
                crate::fl!("markup-tool-select"),
                Action::Pointer(false),
                Tool::Select,
                "Select text or a mark on the page.",
            ),
            (
                "rectangle.dashed",
                Icon::HighlightAlt,
                crate::fl!("markup-tool-area"),
                Action::Tool(ToolKey::Area),
                Tool::Area,
                "Drag to select a rectangular part of the page.",
            ),
        ] {
            if !self.image_mode || tool != Tool::Area {
                extra = extra.push(row_item(
                    sf,
                    fb,
                    label,
                    key_str(action_key),
                    viewer.edit.tool == tool,
                    false,
                    Some(edit(EditMessage::SetTool(tool))),
                    help,
                ));
            }
        }
        extra = extra.push(super::super::super::tips::rule());

        let (style, text_style) = marking_styles(viewer);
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
                        shape_colors(style.color, StyleChange::Color),
                        bar::document::menu_label(crate::fl!("markup-fill-color")),
                        shape_colors(style.fill, StyleChange::Fill),
                    ]
                    .spacing(3)
                },
            ))
            .push(branches.row(
                Some(Menu::TextStyle),
                "textformat",
                Icon::TextFields,
                crate::fl!("markup-text-style"),
                || text_options(text_style),
            ))
        };
        let shape_choices = || branches.shapes(viewer.edit.tool);
        extra = if shape_in_more {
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
                || styles(shape_choices().push(super::super::super::tips::rule())),
            ))
        };

        let history = self.undo_state();
        extra = extra
            .push(super::super::super::tips::rule())
            .push(overflow_heading(crate::fl!("markup-more-actions"), 6.0));
        for (symbol, icon, label, action) in [
            (
                "arrow.uturn.backward",
                Icon::Undo,
                crate::fl!("markup-undo"),
                Action::Undo,
            ),
            (
                "arrow.uturn.forward",
                Icon::Redo,
                crate::fl!("markup-redo"),
                Action::Redo,
            ),
        ] {
            let redo = action == Action::Redo;
            let message = history
                .available(redo)
                .then_some(Message::ReadingShortcut(action));
            extra = extra.push(row_item(
                symbol,
                icon,
                label,
                key_str(action),
                false,
                false,
                message,
                &history.title(redo),
            ));
        }
        if viewer.edit.selected.is_some() {
            extra = extra.push(row_item(
                "delete.left",
                Icon::Delete,
                crate::fl!("markup-delete"),
                "⌫".into(),
                false,
                false,
                Some(edit(EditMessage::Delete)),
                "Remove the selected mark.",
            ));
        }
        if self.redaction_count() > 0 {
            extra = extra.push(row_item(
                "rectangle.fill",
                Icon::RemoveSelection,
                crate::fl!("markup-apply-redactions"),
                String::new(),
                false,
                false,
                Some(Message::ConfirmRedactions(true)),
                "Review the marked areas before removing their contents.",
            ));
        }
        if !self.image_mode {
            let has_markups = self
                .notes
                .iter()
                .any(|(_, notes)| notes.iter().any(Self::note_in_sidebar));
            extra = extra.push(row_item(
                "trash",
                Icon::Delete,
                crate::fl!("markup-clear-all"),
                String::new(),
                false,
                true,
                has_markups.then_some(Message::ClearNotes),
                "Review and confirm clearing the marks from this document.",
            ));
        }
        extra = extra.push(super::super::super::tips::rule()).push(row_item(
            "gearshape",
            Icon::Settings,
            crate::fl!("menu-settings"),
            key_str(Action::Settings),
            false,
            false,
            Some(Message::OpenSettings),
            "Change how Cove looks and works.",
        ));
        let scroll = menu_scroll(container(extra).padding([0, 9])).height(Length::Shrink);
        container(super::super::super::reading_scroll::decorate(
            scroll,
            super::super::super::reading_scroll::Kind::Menu,
        ))
        .width(panel_width)
        .max_height(520)
        .padding([6, 0])
        .style(bar::menu_surface)
        .into()
    }
}

fn shape_colors(
    current: Option<Rgb>,
    make: fn(Option<Rgb>) -> StyleChange,
) -> Element<'static, Message> {
    let none = bar::hover(
        options::choice(
            icon::icon(Icon::HorizontalRule, 14),
            21.0,
            21.0,
            current.is_none(),
            edit(EditMessage::Style(make(None))),
        ),
        crate::fl!("markup-no-color"),
    );
    let cells = std::iter::once(none).chain(SWATCHES.iter().map(|&(color, name)| {
        palette::dot(
            color,
            current == Some(color),
            14.0,
            21.0,
            1.5,
            edit(EditMessage::Style(make(Some(color)))),
            name.into(),
        )
    }));
    Column::new()
        .spacing(2)
        .padding([1, 1])
        .push(Row::with_children(cells).spacing(3))
        .into()
}

fn text_options(text_style: Style) -> Column<'static, Message> {
    let fonts = [
        (Font::Helvetica, "Helvetica"),
        (Font::Times, "Times"),
        (Font::Courier, "Courier"),
    ]
    .into_iter()
    .map(|(font, label)| {
        let checked = text_style.font == font;
        bar::controls::explain(
            action(
                Row::new()
                    .align_y(Center)
                    .spacing(6)
                    .push(text(label).size(11)),
            )
            .height(23)
            .padding([0, 6])
            .width(Fill)
            .on_press(edit(EditMessage::Style(StyleChange::Font(font))))
            .style(move |theme, status| bar::choice_style(theme, status, checked)),
            crate::fl!("markup-extra-text-style"),
        )
    });
    let aligns = [
        (
            Align::Left,
            Icon::FormatAlignLeft,
            "Align the text along the left edge.",
        ),
        (
            Align::Center,
            Icon::FormatAlignCenter,
            "Center the text in the box.",
        ),
        (
            Align::Right,
            Icon::FormatAlignRight,
            "Align the text along the right edge.",
        ),
    ]
    .into_iter()
    .map(|(align, glyph, help)| {
        bar::controls::explain(
            options::choice(
                icon::icon(glyph, 14),
                27.0,
                23.0,
                text_style.align == align,
                edit(EditMessage::Style(StyleChange::Align(align))),
            ),
            help,
        )
    });
    Column::new()
        .spacing(2)
        .padding([1, 1])
        .push(options::heading(crate::fl!("markup-menu-font"), 10.0))
        .extend(fonts)
        .push(options::heading(crate::fl!("markup-menu-alignment"), 10.0))
        .push(Row::with_children(aligns))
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
    let tint = match (enabled, destructive, selected) {
        (false, _, _) => bar::SymbolTint::Disabled,
        (true, true, _) => bar::SymbolTint::Error,
        (true, false, true) => bar::SymbolTint::Active,
        (true, false, false) => bar::SymbolTint::Ink,
    };
    let mut content = Row::new()
        .align_y(Center)
        .spacing(10)
        .push(container(bar::sf_symbol(sf_name, fallback, 14.5, 20, false, tint)).center(20))
        .push(text(label).size(13).style(move |theme| {
            let s = Scheme::of(theme);
            let color = match (enabled, destructive, selected) {
                (false, _, _) => s.disabled,
                (true, true, _) => s.error,
                (true, false, true) => bar::active_ink(theme),
                (true, false, false) => s.on_surface,
            };
            text::Style { color: Some(color) }
        }));
    let shortcut = shortcut.into();
    if matches!(message, Some(Message::MarkupExtras(_))) {
        content = content
            .push(space::horizontal())
            .push(
                icon::icon(Icon::ChevronLeft, 14).style(move |theme| text::Style {
                    color: Some(if selected {
                        bar::accent(theme)
                    } else {
                        bar::paper_hint(theme)
                    }),
                }),
            );
    } else if !shortcut.is_empty() {
        content = content
            .push(space::horizontal())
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
        let mut anchor = mouse_area(row);
        if !open {
            // As the ⋯ flyouts do: a row the pointer rests on after aiming
            // past it opens, not only one it enters.
            anchor = anchor
                .on_enter(Message::MarkupExtras(Branch::Hover(target)))
                .on_move(move |_| Message::MarkupExtras(Branch::Hover(target)));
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
        let show_help = self.compact || self.state.target.is_none();
        let rows = [
            (
                "star",
                Icon::Star,
                crate::fl!("markup-shape-star"),
                crate::fl!("markup-extra-star"),
                Shape::Star,
            ),
            (
                "pentagon",
                Icon::Hexagon,
                crate::fl!("markup-shape-polygon"),
                crate::fl!("markup-extra-polygon"),
                Shape::Polygon,
            ),
            (
                "bubble.left",
                Icon::ChatBubble,
                crate::fl!("markup-shape-speech-bubble"),
                crate::fl!("markup-extra-bubble"),
                Shape::SpeechBubble,
            ),
            (
                "magnifyingglass.circle",
                Icon::Loupe,
                crate::fl!("markup-shape-loupe"),
                crate::fl!("markup-extra-loupe"),
                Shape::Loupe,
            ),
            (
                "circle.lefthalf.filled",
                Icon::Vignette,
                crate::fl!("markup-shape-mask"),
                crate::fl!("markup-extra-mask"),
                Shape::Mask,
            ),
        ]
        .into_iter()
        .map(|(sf, fallback, title, help, shape)| {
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
            if show_help {
                bar::controls::explain(item, help)
            } else {
                item
            }
        });
        Column::with_children(rows)
    }
}

/// All six existing presets still fit above the two color palettes at 420 × 320.
fn line_choices<'a>(width: f32, dashed: bool) -> Element<'a, Message> {
    let choices = Column::with_children(LINE_WIDTHS.chunks(3).map(|group| {
        Row::with_children(group.iter().map(|&value| {
            bar::controls::explain(
                bar::document::segment(
                    text(crate::fl!("markup-line-width", width = value)).size(11),
                    value == width,
                    edit(EditMessage::Style(StyleChange::LineWidth(value))),
                ),
                crate::fl!("markup-extra-shape-style"),
            )
        }))
        .into()
    }));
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
