//! The row under the bar while editing: formatting, the pane choice, Done and
//! Save. Bold, Italic, Heading and List show first and the rest wait in More.
//! Too narrow for one row, the formatting takes a second one.
use super::*;
use crate::shortcuts::{self, Format};
use iced::padding;
use iced::widget::column;

const TOOL: f32 = 28.;
const INSET: f32 = 6.;
const BESIDE: f32 = 400.;
const TITLED: f32 = 456.;
/// The heights of its rows: the second holds the tools a narrow window has
/// no room for beside the pane switcher.
const FIRST_ROW: f32 = 36.;
const SECOND_ROW: f32 = 34.;
const MENU: f32 = 184.;

fn symbol<'a>(format: Format, tint: bar::SymbolTint) -> Element<'a, Message> {
    let (symbol, icon) = match format {
        Format::Bold => ("bold", Icon::FormatBold),
        Format::Italic => ("italic", Icon::FormatItalic),
        Format::Heading => ("textformat.size", Icon::TextFields),
        Format::List => ("list.bullet", Icon::ViewList),
        Format::Code => ("chevron.left.forwardslash.chevron.right", Icon::TextFormat),
        Format::Quote => ("text.quote", Icon::FormatAlignLeft),
        Format::Link => ("link", Icon::Link),
        Format::Checklist => ("checklist", Icon::CheckCircle),
        Format::Divider => ("minus", Icon::HorizontalRule),
    };
    let (point, side) = match format {
        Format::Heading => (14.5, 19),
        _ => (12.5, 16),
    };
    bar::sf_symbol(symbol, icon, point, side, false, tint)
}

impl MarkdownWindow {
    /// The Inspector's shortcut, unless Italic has it while editing.
    pub(super) fn inspector_key(&self) -> String {
        let italic = shortcuts::label(Action::Format(Format::Italic));
        shortcuts::label(Action::Inspector)
            .filter(|key| !self.formatting() || italic.as_ref() != Some(key))
            .unwrap_or_default()
    }

    fn format_tools(&self) -> Element<'_, Message> {
        let ready = self.formatting();
        let on = |format| ready && self.edit.has_format(format);
        let tint = |lit| match (ready, lit) {
            (false, _) => bar::SymbolTint::Disabled,
            (true, true) => bar::SymbolTint::Active,
            (true, false) => bar::SymbolTint::Ink,
        };
        let tool = |face: Element<'static, Message>, lit, message| {
            button(container(face).center(Fill))
                .width(TOOL)
                .height(26)
                .padding(0)
                .on_press_maybe(ready.then_some(message))
                .style(move |t, status| bar::choice_style(t, status, lit))
        };
        let mut tools = row![].spacing(2).align_y(Center);
        for format in [Format::Bold, Format::Italic, Format::Heading, Format::List] {
            let lit = on(format);
            tools = tools.push(bar::hover(
                tool(symbol(format, tint(lit)), lit, Message::Format(format)),
                shortcuts::hint(
                    shortcuts::title(Action::Format(format)).into(),
                    Action::Format(format),
                ),
            ));
        }
        let open = self.edit.more && ready;
        let dots = bar::sf_symbol("ellipsis", Icon::MoreVert, 12.5, 16, false, tint(open));
        let more = bar::hover(
            tool(dots, open, Message::FormatMenu(!open)),
            crate::fl!("markdown-more-formatting"),
        );
        let menu = open.then(|| {
            let rows = [
                Format::Code,
                Format::Quote,
                Format::Link,
                Format::Checklist,
                Format::Divider,
            ]
            .map(|format| {
                let lit = on(format);
                let hint: Element<'_, Message> = if lit {
                    ui::icon(Icon::Check, 13)
                        .style(|t| text::Style {
                            color: Some(bar::accent(t)),
                        })
                        .into()
                } else {
                    text(shortcuts::label(Action::Format(format)).unwrap_or_default())
                        .size(bar::MENU_SHORTCUT_SIZE)
                        .style(|t| text::Style {
                            color: Some(doc::row_hint(t, true)),
                        })
                        .into()
                };
                bar::more::menu_row(
                    symbol(format, tint(lit)),
                    shortcuts::title(Action::Format(format)).to_owned(),
                    hint,
                    false,
                )
                .on_press(Message::Format(format))
                .into()
            });
            doc::menu_width(iced::widget::Column::with_children(rows), MENU)
        });
        let close = Message::FormatMenu(false);
        tools
            .push(popover::anchored_popover_escape(
                more,
                menu,
                popover::Placement::AnchoredCenter { width: MENU },
                true,
                close.clone(),
                Message::EscapeDismiss(Box::new(close)),
            ))
            .into()
    }

    /// The pane that shows, and whether the window has room for Split.
    pub(crate) fn edit_pane(&self, width: f32) -> (crate::edit::EditPane, bool) {
        use crate::edit::EditPane;
        let allow_split = width >= 900.0
            || self.split_orientation == prev_store::settings::SplitOrientation::Horizontal;
        if !allow_split && self.edit.pane == EditPane::Split {
            (EditPane::Source, allow_split)
        } else {
            (self.edit.pane, allow_split)
        }
    }

    /// The room beside the pane switcher.
    fn edit_strip_room(&self, width: f32) -> f32 {
        let (pane, allow_split) = self.edit_pane(width);
        let segments = if allow_split { 200. } else { 134. };
        let flip = if width >= 900. && pane == crate::edit::EditPane::Split {
            32.
        } else {
            0.
        };
        width - segments - flip
    }

    /// One or two rows of tools and the line under them.
    pub(super) fn edit_strip_height(&self, width: f32) -> f32 {
        let second = if self.edit_strip_room(width) >= BESIDE {
            0.
        } else {
            SECOND_ROW
        };
        FIRST_ROW + second + 1.
    }

    pub(crate) fn edit_strip(&self, width: f32) -> Element<'_, Message> {
        use crate::edit::EditPane;
        let dirty = self.edit.is_dirty();
        let status_label = if self.edit.saving {
            crate::fl!("markdown-saving")
        } else if dirty {
            crate::fl!("markdown-edited")
        } else {
            crate::fl!("markdown-saved")
        };
        let status = text(status_label).size(12).style(|t| text::Style {
            color: Some(bar::paper_hint(t)),
        });
        let title = text(crate::fl!("markdown-editing"))
            .size(12)
            .font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..ui::font::TEXT
            })
            .style(|t| text::Style {
                color: Some(bar::ink(t)),
            });

        let (effective_pane, allow_split) = self.edit_pane(width);
        let mut segs = row![].spacing(2).align_y(Center);
        let seg = |label: String, pane: EditPane| {
            let active = effective_pane == pane;
            button(container(text(label).size(11.5)).center_x(64).center_y(24))
                .width(64)
                .height(24)
                .padding(0)
                .on_press(Message::SetEditPane(pane))
                .style(move |t, status| bar::segment_style(t, status, active))
        };
        segs = segs.push(seg(crate::fl!("markdown-source"), EditPane::Source));
        if allow_split {
            segs = segs.push(seg(crate::fl!("markdown-split"), EditPane::Split));
        }
        segs = segs.push(seg(crate::fl!("markdown-preview"), EditPane::Preview));
        let panes: &[EditPane] = if allow_split {
            &[EditPane::Source, EditPane::Split, EditPane::Preview]
        } else {
            &[EditPane::Source, EditPane::Preview]
        };
        let chosen = panes.iter().position(|&pane| pane == effective_pane);
        let switcher_box = container(bar::pill::track(segs, panes.len(), chosen))
            .padding(2)
            .style(|t| {
                let s = ui::Scheme::of(t);
                container::Style::default()
                    .background(s.tab_well)
                    .border(iced::border::rounded(8))
            });
        let switcher: Element<'_, Message> = if width >= 900. && effective_pane == EditPane::Split {
            let next = self.split_orientation.toggled();
            let (sym, tip) = match self.split_orientation {
                prev_store::settings::SplitOrientation::Vertical => {
                    ("rectangle.split.1x2", "Switch to Top & Bottom Split")
                }
                prev_store::settings::SplitOrientation::Horizontal => {
                    ("rectangle.split.2x1", "Switch to Side by Side Split")
                }
            };
            let flip = bar::hover(
                button(
                    container(bar::sf_symbol(
                        sym,
                        Icon::TwoPager,
                        12.0,
                        14,
                        false,
                        bar::SymbolTint::Ink,
                    ))
                    .center(24),
                )
                .width(26)
                .height(26)
                .padding(0)
                .on_press(Message::SetSplitOrientation(next))
                .style(|t, status| bar::menu_row_style(t, status, false)),
                tip.to_owned(),
            );
            row![switcher_box, flip].spacing(6).align_y(Center).into()
        } else {
            switcher_box.into()
        };

        let done_btn = button(container(text(crate::fl!("reading-done")).size(12)).center_y(24))
            .height(24)
            .padding([0, 10])
            .on_press(Message::ToggleEdit)
            .style(|t, status| bar::menu_row_style(t, status, false));

        let can_save = dirty && !self.edit.saving;
        let save_btn = bar::hover(
            button(
                container(text(crate::fl!("menu-save")).size(12).font(iced::Font {
                    weight: iced::font::Weight::Semibold,
                    ..ui::font::TEXT
                }))
                .center_y(24),
            )
            .height(24)
            .padding([0, 12])
            .on_press_maybe(can_save.then_some(Message::SaveEdit))
            .style(move |t, status| {
                let s = ui::Scheme::of(t);
                let (bg, fg) = if !can_save {
                    // Dark's faint ink all but vanishes on this fill.
                    let ink = if s.dark {
                        s.on_surface.scale_alpha(0.5)
                    } else {
                        s.disabled
                    };
                    (s.tool_sel, ink)
                } else {
                    match status {
                        button::Status::Hovered => (s.filled_hover, s.on_filled),
                        button::Status::Pressed => (s.filled_pressed, s.on_filled),
                        _ => (s.filled, s.on_filled),
                    }
                };
                button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    border: iced::border::rounded(7),
                    ..button::Style::default()
                }
            }),
            format!(
                "{}  {}",
                crate::fl!("menu-save"),
                crate::shortcuts::label(Action::Save).unwrap_or_else(|| "⌘S".to_owned())
            ),
        );

        let right = row![done_btn, save_btn].spacing(6).align_y(Center);
        let room = self.edit_strip_room(width);
        let one_row = room >= BESIDE;
        let tools = row![self.format_tools()].padding(padding::left(-INSET));
        let mut first = row![].spacing(8).align_y(Center);
        let mut second = None;
        if one_row {
            first = first.push(tools).push(space().width(2));
        } else {
            second = Some(container(tools).height(SECOND_ROW).padding([0, 14]));
        }
        if !one_row || room >= TITLED {
            first = first.push(title);
        }
        first = first
            .push(status)
            .push(space().width(Fill))
            .push(switcher)
            .push(space().width(Fill))
            .push(right);
        let first = container(first)
            .height(FIRST_ROW)
            .padding([0, 14])
            .align_y(Center);
        let strip = container(column![first].push(second))
            .width(Fill)
            .style(|t| {
                let s = ui::Scheme::of(t);
                container::Style::default()
                    .background(s.chrome)
                    .border(iced::Border {
                        color: s.outline_variant,
                        width: 0.0,
                        radius: 0.0.into(),
                    })
            });
        column![
            strip,
            container(space()).width(Fill).height(1).style(
                |t| container::Style::default().background(ui::Scheme::of(t).outline_variant)
            )
        ]
        .into()
    }
}
