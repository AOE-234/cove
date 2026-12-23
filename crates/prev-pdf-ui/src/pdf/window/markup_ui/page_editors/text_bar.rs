use super::{column, *};
use crate::pdf::viewer::editing::TextMenu;
use iced::widget::{Column, Row};
use prev_pdf::annotation::TextRun;

pub(in crate::pdf::window::markup_ui) const TEXT_RUN_BAR_HEIGHT: f32 = 36.;
pub(in crate::pdf::window::markup_ui) const TEXT_RUN_BAR_MARGIN: f32 = 8.;
pub(super) const GAP: f32 = 11.;
const CELL: f32 = 28.;
const SPACING: f32 = 2.;
const PADDING: f32 = 4.;
const DIVIDER: f32 = 9.;
const FONTS: [(Font, &str); 3] = [
    (Font::Helvetica, "Helvetica"),
    (Font::Times, "Times"),
    (Font::Courier, "Courier"),
];

/// Centered under the card, or above it when there is no room below.
pub(in crate::pdf::window::markup_ui) fn text_run_bar_position(
    middle: f32,
    field_y: f32,
    field_height: f32,
    width: f32,
    viewport: iced::Size,
) -> (f32, f32) {
    let right = (viewport.width - width - TEXT_RUN_BAR_MARGIN).max(0.);
    let x = (middle - width / 2.)
        .round()
        .clamp(TEXT_RUN_BAR_MARGIN.min(right), right);
    let bottom = (viewport.height - TEXT_RUN_BAR_HEIGHT - TEXT_RUN_BAR_MARGIN).max(0.);
    let below = field_y + field_height + GAP;
    let above = field_y - GAP - TEXT_RUN_BAR_HEIGHT;
    let y = if below <= bottom { below } else { above };
    (x, y.clamp(0., bottom))
}

/// Shows `choice` on the text while the pointer is over `control`.
fn previewed<'a>(control: Element<'a, Message>, choice: EditMessage) -> Element<'a, Message> {
    mouse_area(control)
        .on_enter(edit(EditMessage::TextHover(Some(Box::new(choice)))))
        .into()
}

fn symbol<'a>(name: &'static str, fallback: Icon, lit: bool) -> Element<'a, Message> {
    let tint = if lit {
        bar::SymbolTint::Active
    } else {
        bar::SymbolTint::Ink
    };
    bar::symbol(name, fallback, 11.5, 18, true, tint)
}

/// The small bar of text choices by a box being typed in.
pub(super) struct Bar<'a> {
    menu: &'a Option<TextMenu>,
    /// The look at the caret, or of the first selected letter.
    run: Option<&'a TextRun>,
    own_colors: bool,
    style: Style,
    viewport: iced::Size,
    font: (&'static str, f32),
    size: (String, f32),
    cell: f32,
    compact: bool,
    pub width: f32,
}

impl<'a> Bar<'a> {
    pub fn new(viewer: &'a PdfViewer, kept: &Annotation, viewport: iced::Size) -> Self {
        let style = kept.style;
        let name = FONTS
            .iter()
            .find(|(font, _)| *font == style.font)
            .unwrap()
            .1;
        let size = style.font_size.to_string();
        // The label, its chevron and their margins.
        let room = |label: &str| {
            bar::text_ink(label, 13., ui::font::TEXT).map_or(54., |(_, right)| right.ceil()) + 30.
        };
        let (font_width, size_width) = (room(name), room(&size));
        let full = 2. * PADDING + font_width + size_width + 4. * CELL + 2. * DIVIDER + 7. * SPACING;
        let compact = viewport.width < full;
        let edit = viewer.edit.text.as_ref();
        let runs = edit.map_or(&[][..], |edit| &edit.runs);
        let run = edit.and_then(|edit| {
            let mut index = crate::pdf::rich_editor::selection(&edit.content).map_or_else(
                || {
                    let pos = edit.content.cursor().position;
                    let start: usize = edit
                        .content
                        .lines()
                        .take(pos.line)
                        .map(|l| l.text.len() + 1)
                        .sum();
                    (start + pos.column).saturating_sub(1)
                },
                |range| range.start,
            );
            let at_caret = runs.iter().find(|run| {
                if index < run.text.len() {
                    return true;
                }
                index -= run.text.len();
                false
            });
            // An empty box's only run is the style chosen for its first words.
            at_caret.or(runs.last())
        });
        // A window too narrow for the bar gets six equal cells.
        let edges = 2. * PADDING + 5. * SPACING;
        let cell = ((viewport.width - edges) / 6.).clamp(0., CELL);
        let width = if compact { edges + 6. * cell } else { full };
        Self {
            menu: &viewer.edit.open.menu,
            run,
            own_colors: runs.iter().any(|run| run.color.is_some()),
            style,
            viewport,
            font: if compact {
                (&name[..1], cell)
            } else {
                (name, font_width)
            },
            size: (size, if compact { cell } else { size_width }),
            cell,
            compact,
            width,
        }
    }

    fn color(&self) -> Rgb {
        self.run
            .and_then(|run| run.color)
            .unwrap_or(self.style.text_color)
    }

    /// A button opening `target`, named on hover until it is open.
    fn opener(
        &self,
        face: impl Into<Element<'a, Message>>,
        width: f32,
        target: TextMenu,
        name: String,
    ) -> Element<'a, Message> {
        let open = self
            .menu
            .as_ref()
            .is_some_and(|m| std::mem::discriminant(m) == std::mem::discriminant(&target));
        let press = edit(EditMessage::TextMenu((!open).then_some(target)));
        let button = options::choice(face, width, CELL, open, press);
        if open {
            button
        } else {
            bar::hover(button, name)
        }
    }

    fn picker(
        &self,
        label: String,
        width: f32,
        target: TextMenu,
        name: String,
    ) -> Element<'a, Message> {
        let mut face = Row::new()
            .align_y(Center)
            .spacing(4)
            .push(text(label).size(13).wrapping(text::Wrapping::None));
        if !self.compact {
            face = face.push(bar::symbol(
                "chevron.down",
                Icon::KeyboardArrowDown,
                7.5,
                9,
                true,
                bar::SymbolTint::Hint,
            ));
        }
        self.opener(face, width, target, name)
    }

    pub fn controls(&self) -> Element<'a, Message> {
        let toggle = |name, fallback, lit, message, label: String| {
            bar::hover(
                options::choice(
                    symbol(name, fallback, lit),
                    self.cell,
                    CELL,
                    lit,
                    edit(message),
                ),
                label,
            )
        };
        let color = to_color(self.color());
        let dot = container(space()).width(16).height(16).style(move |theme| {
            container::Style::default()
                .background(color)
                .border(palette::swatch_border(color, theme, 8.))
        });
        let wrapped = self.style.wrap_width.is_none();
        let mut controls = Row::new()
            .align_y(Center)
            .spacing(SPACING)
            .push(self.picker(
                self.font.0.into(),
                self.font.1,
                TextMenu::Font,
                crate::fl!("markup-menu-font"),
            ))
            .push(self.picker(
                self.size.0.clone(),
                self.size.1,
                TextMenu::Size(String::new()),
                crate::fl!("markup-menu-size"),
            ));
        let divider = || container(hairline_v(16.)).center_x(DIVIDER);
        if !self.compact {
            controls = controls.push(divider());
        }
        controls = controls
            .push(toggle(
                "bold",
                Icon::FormatBold,
                self.run.is_some_and(|r| r.bold),
                EditMessage::TextRun(RunChange::Bold),
                format!("{}  Ctrl+B", crate::fl!("markup-text-bold")),
            ))
            .push(toggle(
                "italic",
                Icon::FormatItalic,
                self.run.is_some_and(|r| r.italic),
                EditMessage::TextRun(RunChange::Italic),
                format!("{}  Ctrl+I", crate::fl!("markup-text-italic")),
            ))
            .push(self.opener(
                dot,
                self.cell,
                TextMenu::Color,
                crate::fl!("markup-menu-color"),
            ));
        if !self.compact {
            controls = controls.push(divider());
        }
        let (name, fallback, label) = if wrapped {
            (
                "arrow.turn.down.left",
                Icon::ArrowBack,
                crate::fl!("markup-wrap-off"),
            )
        } else {
            (
                "arrow.right",
                Icon::ArrowForward,
                crate::fl!("markup-wrap-on"),
            )
        };
        controls = controls.push(toggle(
            name,
            fallback,
            wrapped,
            EditMessage::ToggleWrap,
            label,
        ));
        opaque(
            container(controls)
                .width(self.width)
                .height(TEXT_RUN_BAR_HEIGHT)
                .padding([0., PADDING])
                .align_y(Center)
                .style(bar::menu_surface),
        )
    }

    pub fn choices(
        &self,
        menu: &'a TextMenu,
        (x, y): (f32, f32),
        field_y: f32,
        field_height: f32,
    ) -> (Element<'a, Message>, (f32, f32)) {
        const INSET: f32 = 5.;
        let option = |face: Element<'a, Message>, width, selected, choice: EditMessage| {
            previewed(
                options::choice(face, width, CELL, selected, edit(choice.clone())),
                choice,
            )
        };
        let size_at = PADDING + self.font.1 + SPACING;
        // The middle of the button that opened it.
        let (body, width, height, middle): (Element<'a, Message>, _, _, _) = match menu {
            TextMenu::Font => {
                const WIDTH: f32 = 128.;
                let mut fonts = Column::new().spacing(SPACING);
                for (font, label) in FONTS {
                    let face = text(label).font(page_face(font).font).size(14);
                    fonts = fonts.push(option(
                        container(face).width(WIDTH).padding([0, 10]).into(),
                        WIDTH,
                        self.style.font == font,
                        EditMessage::BoxStyle(StyleChange::Font(font)),
                    ));
                }
                (
                    fonts.into(),
                    WIDTH,
                    3. * CELL + 2. * SPACING,
                    PADDING + self.font.1 / 2.,
                )
            }
            TextMenu::Size(value) => {
                let mut sizes = Row::new().spacing(SPACING);
                for size in options::TEXT_SIZES {
                    sizes = sizes.push(option(
                        text(size.to_string()).size(13).into(),
                        CELL + 4.,
                        size == self.style.font_size,
                        EditMessage::BoxStyle(StyleChange::FontSize(size)),
                    ));
                }
                // Half the shipped languages write a half as 12,5.
                let size = value
                    .trim()
                    .replace(',', ".")
                    .parse::<f32>()
                    .ok()
                    // Four inches. A slipped digit must not stall the drawing.
                    .filter(|s| (1. ..=288.).contains(s));
                let field = text_input(&crate::fl!("markup-text-other-size"), value)
                    .style(bar::search_input_style)
                    .size(13)
                    .padding([0, 10])
                    .on_input(|s| edit(EditMessage::CustomSize(s)))
                    .on_submit(edit(size.map_or(EditMessage::TextMenu(None), |s| {
                        EditMessage::BoxStyle(StyleChange::FontSize(s))
                    })));
                (
                    column![
                        sizes,
                        container(field).center_y(CELL).style(bar::document::field)
                    ]
                    .spacing(INSET)
                    .into(),
                    5. * (CELL + 4.) + 4. * SPACING,
                    2. * CELL + INSET,
                    size_at + self.size.1 / 2.,
                )
            }
            TextMenu::Color => {
                let current = self.color();
                let mut colors = Row::new().spacing(SPACING).align_y(Center);
                for &(color, label) in &SWATCHES {
                    let choice = EditMessage::TextRun(RunChange::Color(Some(color)));
                    colors = colors.push(previewed(
                        palette::dot(
                            color,
                            color.channels() == current.channels(),
                            17.,
                            CELL,
                            1.5,
                            edit(choice.clone()),
                            label.into(),
                        ),
                        choice,
                    ));
                }
                let count = SWATCHES.len() as f32;
                let mut width = count * CELL + (count - 1.) * SPACING;
                if self.own_colors {
                    colors = colors
                        .push(container(hairline_v(16.)).center_x(DIVIDER))
                        .push(bar::hover(
                            option(
                                symbol("arrow.uturn.backward", Icon::Undo, false),
                                CELL,
                                false,
                                EditMessage::TextRun(RunChange::Color(None)),
                            ),
                            crate::fl!("markup-text-box-color"),
                        ));
                    width += DIVIDER + CELL + 2. * SPACING;
                }
                (
                    colors.into(),
                    width,
                    CELL,
                    if self.compact {
                        size_at + self.size.1 + 2.5 * self.cell + 3. * SPACING
                    } else {
                        size_at + self.size.1 + DIVIDER + 2.5 * CELL + 4. * SPACING
                    },
                )
            }
        };
        let (width, height) = (width + 2. * INSET, height + 2. * INSET);
        let right = (self.viewport.width - width - TEXT_RUN_BAR_MARGIN).max(0.);
        let left = (x + middle - width / 2.).max(x).min(right);
        let below = (y + TEXT_RUN_BAR_HEIGHT + 6.).max(field_y + field_height + GAP);
        let above = (y - 6.).min(field_y - GAP);
        let room = self.viewport.height - below;
        let down = if y > field_y {
            room >= height || room >= above
        } else {
            above < height && room > above
        };
        let h = height.min(if down { room } else { above }.max(0.));
        let top = if down { below } else { above - h };
        let menu = container(menu_scroll(body).height((h - 2. * INSET).max(0.)))
            .width(width.min(self.viewport.width))
            .height(h)
            .padding(INSET)
            .style(bar::menu_surface);
        (
            opaque(mouse_area(menu).on_exit(edit(EditMessage::TextHover(None)))),
            (left, top),
        )
    }
}
