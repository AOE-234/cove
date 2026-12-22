use super::*;

/// How much of the accent shows in a card resting `fill` of the way to lit:
/// at most half, so a lit card still stands apart.
fn accent_share(look: CardLook) -> f32 {
    if look.lit {
        1.0
    } else {
        0.5 * look.fill.clamp(0.0, 1.0)
    }
}

fn mix(a: iced::Color, b: iced::Color, t: f32) -> iced::Color {
    iced::Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

/// Draws `content` and keeps asking for frames until `until`, so
/// the fades read when drawn ([`Fade`]) move smoothly at 120 Hz.
struct Redraws<'a, M> {
    content: iced::Element<'a, M>,
    until: std::time::Instant,
}

fn redraws<'a, M: 'a>(
    content: impl Into<iced::Element<'a, M>>,
    until: std::time::Instant,
) -> iced::Element<'a, M> {
    iced::Element::new(Redraws {
        content: content.into(),
        until,
    })
}

impl<'a, M: 'a> iced::advanced::Widget<M, iced::Theme, iced::Renderer> for Redraws<'a, M> {
    crate::delegate_widget!(
        self.content,
        M => children, diff, size, size_hint, layout, operate, draw, mouse_interaction
    );

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, M>,
        viewport: &iced::Rectangle,
    ) {
        if let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = event
            && *now <= self.until
        {
            shell.request_redraw();
        }
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }
}

const DROP_FOOTER_GAP: f32 = 14.0;
const DROP_FOOTER_HEIGHT: f32 = 30.0;
/// Space inside a drop card on each side of its lines.
const DROP_CARD_PADDING: f32 = 16.0;
/// Space inside the hint pill on each side of its line.
const DROP_HINT_PADDING: f32 = 14.0;

/// Card titles and the lines under them.
const DROP_TITLE_SIZE: f32 = 15.0;
const DROP_LINE_SIZE: f32 = 12.5;
/// Stacked cards: their titles and lines, the room inside them
/// on each side, and the gap between the symbol and the lines.
const DROP_ROW_TITLE_SIZE: f32 = 13.0;
const DROP_ROW_LINE_SIZE: f32 = 12.0;
const DROP_ROW_PADDING: f32 = 12.0;
const DROP_ROW_ICON_GAP: f32 = 8.0;
/// The card symbol's square.
const DROP_SYMBOL: f32 = 30.0;

/// Stacked cards: their height, the gap between them, the room
/// kept clear on each side of them, and the widest they get.
const DROP_ROW_HEIGHT: f32 = 52.0;
const DROP_ROW_GAP: f32 = 8.0;
fn row_margin(width: f32) -> f32 {
    ((width - 130.) * 0.5).clamp(30., 52.)
}
const DROP_ROW_MAX: f32 = 340.0;

/// Exact rectangles `(add_card, open_card)` in window coordinates for the
/// two drop cards above the fixed-height footer hint, centred in `canvas`.
/// Side by side they are up to `232 × 128 pt` with a `16 pt` gap. Add to This PDF is on the left, Open in New Tab on the
/// right. In a canvas too narrow for that ([`drop_cards_stacked`]), they are
/// rows, Add to This PDF on top.
pub fn drop_card_bounds(canvas: iced::Rectangle) -> (iced::Rectangle, iced::Rectangle) {
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        iced::Rectangle::new(iced::Point::new(x, y), iced::Size::new(w, h))
    };
    if drop_cards_stacked(canvas) {
        let card_w = (canvas.width - 2.0 * row_margin(canvas.width)).clamp(0.0, DROP_ROW_MAX);
        let total_h = 2.0 * DROP_ROW_HEIGHT + DROP_ROW_GAP + DROP_FOOTER_GAP + DROP_FOOTER_HEIGHT;
        let x = canvas.x + (canvas.width - card_w) * 0.5;
        let top_y = canvas.y + (canvas.height - total_h) * 0.5;
        return (
            rect(x, top_y, card_w, DROP_ROW_HEIGHT),
            rect(
                x,
                top_y + DROP_ROW_HEIGHT + DROP_ROW_GAP,
                card_w,
                DROP_ROW_HEIGHT,
            ),
        );
    }
    let card_w =
        ((canvas.width - 2.0 * DROP_SIDE_ROOM - DROP_CARD_GAP) * 0.5).clamp(DROP_CARD_MIN, 232.0);
    let card_h = (canvas.height - 80.0).clamp(96.0, 128.0);
    let total_w = card_w * 2.0 + DROP_CARD_GAP;
    let total_h = card_h + DROP_FOOTER_GAP + DROP_FOOTER_HEIGHT;
    let left_x = canvas.x + (canvas.width - total_w) * 0.5;
    let top_y = canvas.y + (canvas.height - total_h) * 0.5;
    (
        rect(left_x, top_y, card_w, card_h),
        rect(left_x + card_w + DROP_CARD_GAP, top_y, card_w, card_h),
    )
}

/// How a drop card is drawn in a canvas: its size, whether it is a short
/// row, and the sizes and room of its lines. The cards a dragged
/// file brings up and the one a tab pulled over its own window brings up
/// share it, so they look the same.
#[derive(Debug, Clone, Copy)]
pub(super) struct DropCard {
    width: f32,
    height: f32,
    stacked: bool,
    pub(super) title_size: f32,
    pub(super) line_size: f32,
    padding: iced::Padding,
}

impl DropCard {
    /// The card [`drop_card_bounds`] lays out in `canvas`.
    fn for_canvas(canvas: iced::Rectangle) -> Self {
        let (left_rect, _) = drop_card_bounds(canvas);
        let (width, height) = (left_rect.width, left_rect.height);
        // In a canvas too narrow for two cards side by side they
        // are rows, the symbol beside the two lines, which are smaller.
        let stacked = drop_cards_stacked(canvas);
        let (title_size, line_size) = if stacked {
            (DROP_ROW_TITLE_SIZE, DROP_ROW_LINE_SIZE)
        } else {
            (DROP_TITLE_SIZE, DROP_LINE_SIZE)
        };
        // A short window's cards keep less room above and below their
        // lines, so the three lines never run past the card.
        let padding = if stacked {
            iced::Padding::from([0.0, DROP_ROW_PADDING])
        } else if height < 112.0 {
            iced::Padding::from([8.0, DROP_CARD_PADDING])
        } else {
            iced::Padding::from(DROP_CARD_PADDING)
        };
        Self {
            width,
            height,
            stacked,
            title_size,
            line_size,
            padding,
        }
    }

    /// The one card a tab pulled over its own window's page brings up
    ///: as wide as a card gets beside another, or as the canvas
    /// leaves room for, alone in the middle.
    pub(super) fn alone(canvas: iced::Rectangle) -> Self {
        let width = (canvas.width - 2.0 * row_margin(canvas.width)).min(232.0);
        let mut card = Self::for_canvas(iced::Rectangle {
            width: 2.0 * (width + DROP_SIDE_ROOM) + DROP_CARD_GAP,
            ..canvas
        });
        card.width = width;
        card
    }

    /// How wide a line of the card may be, so that in a narrow
    /// window the lines drop their less needed part rather than wrap or
    /// spill.
    pub(super) fn line_room(&self) -> f32 {
        if self.stacked && self.width < 180. {
            self.width - 2. * DROP_ROW_PADDING
        } else if self.stacked {
            self.width - 2.0 * DROP_ROW_PADDING - DROP_SYMBOL - DROP_ROW_ICON_GAP
        } else {
            self.width - 2.0 * DROP_CARD_PADDING
        }
    }

    /// The card: its symbol, `title` and the quieter `subtitle`, in the
    /// accent when lit (what letting go here does), coming up in it as the
    /// pointer rests on it, and as strong as `look`'s fade.
    fn view<'a, M: 'a>(
        self,
        icon: crate::ui::Icon,
        _sf: &'static str,
        title: String,
        subtitle: String,
        look: CardLook,
        disabled: bool,
    ) -> iced::Element<'a, M> {
        let active = look.lit;
        let strength = if disabled { 0.55 } else { 1. };
        let fade = look.fade;
        use crate::ui::{self, reading as bar};
        use iced::Center;
        use iced::widget::{column, container, row, text};

        let Self {
            width: card_w,
            height: card_h,
            stacked,
            title_size,
            line_size,
            padding,
        } = self;
        let badge: iced::Element<'a, M> = bar::sf_symbol_tinted(
            _sf,
            22.0,
            30,
            30.0,
            false,
            move |theme| {
                if active {
                    bar::accent(theme)
                } else {
                    bar::title(theme)
                }
            },
            move || fade.now() * strength,
        );
        let _ = icon;
        let title = text(title)
            .size(title_size)
            .font(bar::name_font())
            .wrapping(text::Wrapping::None)
            .style(move |theme| text::Style {
                color: Some(
                    if active {
                        bar::accent(theme)
                    } else {
                        bar::title(theme)
                    }
                    .scale_alpha(fade.now() * strength),
                ),
            });
        let subtitle = text(subtitle)
            .size(line_size)
            .font(ui::font::TEXT)
            .wrapping(text::Wrapping::None)
            .style(move |theme| text::Style {
                color: Some(bar::field_hint(theme).scale_alpha(fade.now())),
            });
        let content: iced::Element<'a, M> = if stacked {
            let lines = column![title, subtitle].spacing(1);
            if card_w < 180. {
                lines.into()
            } else {
                row![badge, lines]
                    .spacing(DROP_ROW_ICON_GAP)
                    .align_y(Center)
                    .into()
            }
        } else {
            column![badge, title, subtitle]
                .spacing(6)
                .align_x(Center)
                .into()
        };
        let card = container(content)
            .width(card_w)
            .height(card_h)
            .center_y(card_h)
            .padding(padding);
        let card = if stacked { card } else { card.center_x(card_w) };
        let share = accent_share(look);
        card.style(move |theme| {
            let paint = card_paint(theme);
            let accent = bar::accent(theme);
            let alpha = fade.now();
            let bg = mix(paint.fill, paint.lit, share);
            let border_color = mix(paint.edge, accent, share);
            container::Style {
                background: Some(bg.scale_alpha(alpha).into()),
                text_color: Some(
                    if active { accent } else { bar::title(theme) }.scale_alpha(alpha),
                ),
                border: iced::border::rounded(if stacked { 12 } else { 14 })
                    .width(1.0 + 1.5 * share)
                    .color(border_color.scale_alpha(alpha)),
                shadow: iced::Shadow {
                    color: paint.shadow.color.scale_alpha(alpha),
                    ..paint.shadow
                },
                snap: true,
            }
        })
        .into()
    }
}

/// How wide the hint pill under the drop cards may be in `canvas`.
fn drop_hint_room(canvas: iced::Rectangle) -> f32 {
    let side_room = if drop_cards_stacked(canvas) {
        row_margin(canvas.width)
    } else {
        DROP_SIDE_ROOM
    };
    (canvas.width - 2.0 * side_room).max(0.0)
}

/// The hint pill under the drop cards: sized to its one line, with even
/// padding, never wider than `room`.
fn drop_hint_pill<'a, M: 'a>(hint: String, room: f32, fade: Fade) -> iced::Element<'a, M> {
    use crate::ui;
    use iced::Center;
    use iced::widget::{container, text};

    container(
        text(hint)
            .size(DROP_LINE_SIZE)
            .font(ui::font::TEXT)
            .wrapping(text::Wrapping::None)
            .style(move |theme| text::Style {
                color: Some(crate::ui::reading::title(theme).scale_alpha(fade.now())),
            }),
    )
    .height(DROP_FOOTER_HEIGHT)
    .max_width(room)
    .padding([0.0, DROP_HINT_PADDING])
    .align_y(Center)
    .style(move |theme| {
        let dark = ui::Scheme::of(theme).dark;
        let alpha = fade.now();
        container::Style {
            background: Some(
                crate::ui::reading::menu_fill(theme)
                    .scale_alpha(alpha)
                    .into(),
            ),
            border: iced::border::rounded(999.0)
                .width(1.0)
                .color(crate::ui::reading::hairline(theme).scale_alpha(alpha)),
            shadow: iced::Shadow {
                color: iced::Color::BLACK.scale_alpha(if dark { 0.38 } else { 0.12 } * alpha),
                offset: iced::Vector::new(0.0, 2.0),
                blur_radius: 10.0,
            },
            ..Default::default()
        }
    })
    .into()
}

/// `cards` with `hint` a set gap below them, centred on the translucent
/// veil over the canvas. The veil fades as `fade` says, and the
/// cards grow gently into place as they come up. The cards and the
/// hint step `aside` while a split spot fills half the canvas, but not the
/// veil. `None` leaves them as they are.
fn drop_veil<'a, M: 'a>(
    cards: iced::Element<'a, M>,
    hint: iced::Element<'a, M>,
    fade: Fade,
    aside: Option<bool>,
) -> iced::Element<'a, M> {
    use crate::ui;
    use iced::widget::{column, container};
    use iced::{Center, Fill};

    let cards = ui::aside::aside(cards, aside, 0.97);
    let hint = ui::aside::aside(hint, aside, 1.0);
    let cards = column![cards, hint]
        .spacing(DROP_FOOTER_GAP)
        .align_x(Center);
    let cards = ui::enter::enter(cards, ui::enter::From::Scale(0.96));
    let veil = container(cards)
        .width(Fill)
        .height(Fill)
        .center(Fill)
        .style(move |theme| {
            let dark = ui::Scheme::of(theme).dark;
            let veil = if dark {
                iced::Color::from_rgba8(0x14, 0x15, 0x18, 0.86)
            } else {
                iced::Color::from_rgba8(0xF2, 0xF3, 0xF5, 0.78)
            };
            container::Style::default().background(veil.scale_alpha(fade.now()))
        });
    redraws(veil, fade.until())
}

/// The lines of the card a tab pulled over its own window's page shows
///, longest first: its title, the line under it, and the hint.
pub const NEW_WINDOW_TITLE: [&str; 2] = ["Open in New Window", "New Window"];
pub const NEW_WINDOW_LINE: [&str; 2] = ["Moves this tab to its own window", "Own window"];
pub const NEW_WINDOW_HINT: [&str; 2] = [
    "Drag back to the tab bar to keep it here · Esc to cancel",
    "Esc to cancel",
];

/// A tab pulled out of its row
/// and over its own window's page brings up this card over `area` (the
/// window below its tab row): Open in New Window, as the cards a file or
/// another window's tab brings up look, its lines each on
/// one line that fits at every window size. It is the one card, in the
/// accent when the pointer is inside the card, and steps `aside` while a
/// split spot is chosen.
pub fn new_window_overlay<'a, M: 'a>(
    area: iced::Size,
    lit: bool,
    aside: bool,
) -> iced::Element<'a, M> {
    use crate::ui::{self, Icon, reading as bar};

    let canvas = iced::Rectangle::new(iced::Point::ORIGIN, area);
    let card = DropCard::alone(canvas);
    let choices = |lines: [&str; 2]| lines.map(str::to_owned);
    let title = fitting_line(
        &choices(NEW_WINDOW_TITLE),
        card.title_size,
        bar::name_font(),
        card.line_room(),
    );
    let line = fitting_line(
        &choices(NEW_WINDOW_LINE),
        card.line_size,
        ui::font::TEXT,
        card.line_room(),
    );
    let room = drop_hint_room(canvas);
    let hint = fitting_line(
        &choices(NEW_WINDOW_HINT),
        DROP_LINE_SIZE,
        ui::font::TEXT,
        room - 2.0 * DROP_HINT_PADDING,
    );
    let look = CardLook {
        lit,
        fill: if lit { 1. } else { 0. },
        fade: Fade::shown(),
    };
    drop_veil(
        card.view(Icon::Add, "macwindow.badge.plus", title, line, look, false),
        drop_hint_pill(hint, room, look.fade),
        look.fade,
        Some(aside),
    )
}

/// The lines of the card a Cove window, or a tab pulled out of one, brings
/// up over another Markdown, photo or drawing window's page,
/// longest first: its title and the line under it, for one tab and for
/// several.
pub const JOIN_TITLE: [&str; 2] = ["Open in New Tab", "New Tab"];
pub const JOIN_TITLES: [&str; 2] = ["Open in New Tabs", "New Tabs"];
pub const JOIN_LINE: [&str; 2] = ["Moves it to this window", "This window"];
pub const JOIN_LINES: [&str; 2] = ["Moves all tabs to this window", "This window"];
pub const JOIN_HINT: [&str; 1] = ["Esc to cancel"];

/// Where the one join card sits in `area`, so that the pointer
/// on it is on what is drawn.
pub fn join_card_bounds(area: iced::Size) -> iced::Rectangle {
    let card = DropCard::alone(iced::Rectangle::new(iced::Point::ORIGIN, area));
    let total = card.height + DROP_FOOTER_GAP + DROP_FOOTER_HEIGHT;
    iced::Rectangle::new(
        iced::Point::new(
            ((area.width - card.width) * 0.5).max(0.0),
            ((area.height - total) * 0.5).max(0.0),
        ),
        iced::Size::new(card.width, card.height),
    )
}

/// A Cove window of
/// any format, or a tab pulled out of one, over a Markdown, photo or
/// drawing window's page brings up this one card over `area` (the window
/// below its tab row): Open in New Tab, for `tabs` tabs, drawn as `look`
/// says.
pub fn join_overlay<'a, M: 'a>(
    area: iced::Size,
    tabs: usize,
    look: CardLook,
    aside: Option<bool>,
) -> iced::Element<'a, M> {
    join_card(area, tabs, look, false, aside)
}

pub fn join_card<'a, M: 'a>(
    area: iced::Size,
    tabs: usize,
    look: CardLook,
    finder: bool,
    aside: Option<bool>,
) -> iced::Element<'a, M> {
    use crate::ui::{self, Icon, reading as bar};
    let canvas = iced::Rectangle::new(iced::Point::ORIGIN, area);
    let card = DropCard::alone(canvas);
    let choices = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| (*line).to_owned())
            .collect::<Vec<_>>()
    };
    let title = fitting_line(
        &choices(if tabs > 1 { &JOIN_TITLES } else { &JOIN_TITLE }),
        card.title_size,
        bar::name_font(),
        card.line_room(),
    );
    let line = fitting_line(
        &choices(if finder {
            &["Keeps this file open", "Keep both"]
        } else if tabs > 1 {
            &JOIN_LINES
        } else {
            &JOIN_LINE
        }),
        card.line_size,
        ui::font::TEXT,
        card.line_room(),
    );
    let room = drop_hint_room(canvas);
    let hint = fitting_line(
        &choices(&JOIN_HINT),
        DROP_LINE_SIZE,
        ui::font::TEXT,
        room - 2.0 * DROP_HINT_PADDING,
    );
    drop_veil(
        card.view(
            Icon::Add,
            "plus.rectangle.on.rectangle",
            title,
            line,
            look,
            false,
        ),
        drop_hint_pill(hint, room, look.fade),
        look.fade,
        aside,
    )
}

impl PdfWindow {
    /// The drop cards over the canvas: up while something is dragged over
    /// it, or fading out where they were once a Cove window's drag has
    /// left.
    pub(in crate::pdf::window) fn drop_overlay(&self) -> Option<iced::Element<'_, Message>> {
        if self.sidebar_drop_gap().is_some() {
            return None;
        }
        if let Some(hover) = self.canvas_drop_hover {
            let fade = self
                .drop_fade_in
                .filter(|_| self.drop_cards.is_some())
                .unwrap_or_else(Fade::shown);
            return Some(self.canvas_drop_overlay(hover, self.drop_cards, fade, true));
        }
        let (hover, cards, fade) = self.drop_leaving?;
        (fade.until() > std::time::Instant::now())
            .then(|| self.canvas_drop_overlay(hover, cards, fade, false))
    }

    /// Renders the translucent two-card drop overlay over the PDF canvas
    /// while PDFs or images are dragged over it, with the cards `cards` a
    /// Cove window brings (both for files), as strong as `fade`; `live`
    /// while the drag is still over it.
    pub(in crate::pdf::window) fn canvas_drop_overlay<'a>(
        &'a self,
        hover: CanvasDropHover,
        cards: Option<WindowCards>,
        fade: Fade,
        live: bool,
    ) -> iced::Element<'a, Message> {
        let both = if hover.page_count.is_some() {
            WindowCards::ADD_ONLY
        } else {
            cards.unwrap_or(WindowCards::files(hover.file_count))
        };
        use crate::ui::{self, Icon, reading as bar};
        use iced::Center;
        use iced::widget::{column, row};

        let canvas = self.canvas_bounds.get();
        let canvas = if canvas.width > 100.0 && canvas.height > 100.0 {
            canvas
        } else {
            iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(900.0, 640.0))
        };
        let card = DropCard::for_canvas(canvas);
        let stacked = card.stacked;

        // Open in New Tabs alone is the one card in the middle,
        // as the Open in New Window card is.
        let show_add = both.add || both.blocked.is_some();
        let open_shape = if show_add {
            card
        } else {
            DropCard::alone(canvas)
        };
        let title_for = |shape: DropCard, choices: [&str; 2]| {
            fitting_line(
                &choices.map(str::to_owned),
                shape.title_size,
                bar::name_font(),
                shape.line_room(),
            )
        };
        let title = |choices: [&str; 2]| title_for(card, choices);
        let files = match hover.page_count {
            Some(1) => "1 page at the end".to_owned(),
            Some(count) => format!("{count} pages at the end"),
            None if hover.file_count == 1 => "1 file at the end".to_owned(),
            None => format!("{} files at the end", hover.file_count),
        };
        let files_label = fitting_line(
            &[
                format!("{files} · ⌘Z to undo"),
                files,
                "At the end".to_owned(),
            ],
            card.line_size,
            ui::font::TEXT,
            card.line_room(),
        );
        let unchanged_label = fitting_line(
            &[
                "Leaves this PDF unchanged".to_owned(),
                "PDF unchanged".to_owned(),
            ],
            open_shape.line_size,
            ui::font::TEXT,
            open_shape.line_room(),
        );
        let hint_room = drop_hint_room(canvas);
        // Tabs that can only open here cannot go between pages.
        let hint_choices = if both.add {
            vec![
                "Drag to the top-left corner or Pages sidebar to insert between pages · Esc to cancel"
                    .to_owned(),
                "Drag to Pages to insert between pages · Esc to cancel".to_owned(),
                "Drag to Pages to insert between pages".to_owned(),
                "Esc to cancel".to_owned(),
            ]
        } else {
            vec!["Esc to cancel".to_owned()]
        };
        let hint = fitting_line(
            &hint_choices,
            DROP_LINE_SIZE,
            ui::font::TEXT,
            hint_room - 2.0 * DROP_HINT_PADDING,
        );
        // The card under the pointer comes up in the accent as the
        // pointer settles on it, and is lit once letting go there does what
        // it says. A file from Finder lights the card under it at once.
        let look = |which: CanvasDropCard| {
            let under = live && hover.card == Some(which);
            let window = cards.is_some();
            let over_card = !window
                || self
                    .window_drop_spot_card()
                    .is_some_and(|card| card == which);
            CardLook {
                lit: under && over_card && !self.drop_unchosen,
                fill: if under && over_card {
                    self.drop_settle
                } else {
                    0.0
                },
                fade,
            }
        };
        // Add to This PDF on the left, Open in New Tab on the right.
        let add_card = ui::probe::probe(
            card.view(
                Icon::NoteAdd,
                "doc.badge.plus",
                title(["Add to This PDF", "Add to PDF"]),
                both.blocked.map(str::to_owned).unwrap_or(files_label),
                look(CanvasDropCard::AddToThisPdf),
                both.blocked.is_some(),
            ),
            &self.add_drop_card_bounds,
        );
        let open_title = if both.tabs > 1 {
            title_for(open_shape, JOIN_TITLES)
        } else {
            title_for(open_shape, JOIN_TITLE)
        };
        let open_card = open_shape.view(
            Icon::Add,
            "plus.rectangle.on.rectangle",
            open_title,
            unchanged_label,
            look(CanvasDropCard::OpenInNewTab),
            false,
        );
        let card_pair: iced::Element<'a, Message> = if both.tabs == 0 {
            add_card
        } else if !show_add {
            ui::probe::probe(open_card, &self.open_drop_card_bounds)
        } else if stacked {
            column![add_card, open_card].spacing(DROP_ROW_GAP).into()
        } else {
            row![add_card, open_card]
                .spacing(DROP_CARD_GAP)
                .align_y(Center)
                .into()
        };
        // Going, they stay as they were, aside or not.
        let aside = live.then(|| self.drop_cards_aside.get());
        drop_veil(
            card_pair,
            drop_hint_pill(hint, hint_room, fade),
            fade,
            aside,
        )
    }

    /// Which card the pointer of a Cove window's drag is on, if any: a
    /// card lights only with the pointer on it, not merely nearer it than
    /// the other.
    fn window_drop_spot_card(&self) -> Option<CanvasDropCard> {
        let (x, y) = self.drop_pointer?;
        match self.window_drop_spot(x, y)? {
            DropTarget::AddToThisPdf => Some(CanvasDropCard::AddToThisPdf),
            DropTarget::OpenInNewTab => Some(CanvasDropCard::OpenInNewTab),
            _ => None,
        }
    }
}
