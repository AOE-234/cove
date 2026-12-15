//! Drag and drop in a document window: drops of pages, images, text and
//! files where they land, and drags of pages, selected text and areas out
//! to other windows and apps.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use iced::Task;
use prev_pdf::engine::Bitmap;

use super::{Message, PdfWindow, State};
use crate::drag::{self, Action, Dropped};
use crate::image::editor::spawn;
use crate::pdf::viewer::editing::{EditMessage, Outgoing};
use crate::pdf::viewer::{PdfMessage, PdfViewer};

/// Which card of the Two-Card Drop Overlay is currently targeted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasDropCard {
    OpenInNewTab,
    AddToThisPdf,
}

/// Drop target resolved synchronously when a drag is released, so async file
/// decoding never loses track of which card or thumbnail gap the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    Default,
    Cancel,
    OpenInNewTab,
    AddToThisPdf,
    PagesGap(usize),
}

/// Active file drag hovering over the PDF canvas, driving Opus's Two-Card Drop Overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasDropHover {
    pub card: Option<CanvasDropCard>,
    pub file_count: usize,
    pub page_count: Option<usize>,
}

/// Wish 186: the cards a Cove window, or a tab pulled out of one, brings up
/// over a PDF's pages: Add to This PDF for one PDF or a saved photo, and
/// Open in New Tab for as many tabs as it brings (none for a photo, which
/// cannot be a tab here).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCards {
    pub add: bool,
    pub tabs: usize,
}

impl WindowCards {
    /// One PDF: both cards.
    pub const BOTH: Self = Self { add: true, tabs: 1 };
    /// A photo or drawing: only Add to This PDF.
    pub const ADD_ONLY: Self = Self { add: true, tabs: 0 };

    /// A window of `tabs` PDFs: only Open in New Tabs, for all of them.
    pub fn opens(tabs: usize) -> Self {
        Self { add: false, tabs }
    }
}

/// Wish 186, the reader: "the transitions and just everything about it are bad
/// ... it should nice and apple like". An opacity going from `from` to `to`
/// over `seconds` from `start`, easing out as AppKit's own fades do. It is
/// read when drawn, so it moves on every frame without the view being
/// built again; at once with Reduce Motion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    start: std::time::Instant,
    from: f32,
    to: f32,
    seconds: f32,
}

impl Fade {
    /// How long cards take to come up, and to go.
    pub const IN: f32 = 0.10;
    pub const OUT: f32 = 0.08;

    pub fn new(start: std::time::Instant, from: f32, to: f32, seconds: f32) -> Self {
        Self {
            start,
            from,
            to,
            seconds,
        }
    }

    /// Fully shown, with nothing to animate.
    pub fn shown() -> Self {
        Self::new(std::time::Instant::now(), 1.0, 1.0, 0.0)
    }

    /// The opacity at `now`.
    pub fn at(&self, now: std::time::Instant) -> f32 {
        if self.seconds <= 0.0 || crate::ui::motion::reduced() {
            return self.to;
        }
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / self.seconds)
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        self.from + (self.to - self.from) * eased
    }

    /// The opacity now, and less of it where what is drawn steps aside for
    /// a split spot ([`crate::ui::aside`]).
    pub fn now(&self) -> f32 {
        self.at(std::time::Instant::now()) * crate::ui::aside::share()
    }

    /// Whether it fades out.
    pub fn going(&self) -> bool {
        self.to <= 0.0
    }

    /// When it is done.
    pub fn until(&self) -> std::time::Instant {
        self.start + std::time::Duration::from_secs_f32(self.seconds.max(0.0))
    }
}

/// How a drop card is drawn (wish 186): `lit` once letting go there does
/// what it says; until then `fill` (0 to 1) shows how far the pointer has
/// come to rest on it, the accent coming up in its edge and fill; `fade`
/// is the whole card's opacity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardLook {
    pub lit: bool,
    pub fill: f32,
    pub fade: Fade,
}

/// What a drop card is painted with: its fill and its thin edge, its fill
/// once lit, and the soft shadow under it. The split spots at the edges are
/// the same cards (wish 273), with a little more of the accent once chosen,
/// as each fills half the window.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardPaint {
    pub fill: iced::Color,
    pub lit: iced::Color,
    pub chosen_spot: iced::Color,
    pub edge: iced::Color,
    pub shadow: iced::Shadow,
}

pub(crate) fn card_paint(theme: &iced::Theme) -> CardPaint {
    use iced::Color;
    let dark = crate::ui::Scheme::of(theme).dark;
    let (fill, lit, chosen_spot, edge) = if dark {
        (
            Color::from_rgb8(0x2B, 0x2D, 0x31),
            Color::from_rgb8(0x35, 0x29, 0x27),
            Color::from_rgb8(0x3E, 0x2F, 0x2B),
            Color::from_rgb8(0x45, 0x48, 0x52),
        )
    } else {
        (
            Color::WHITE,
            Color::from_rgb8(0xFD, 0xF3, 0xF0),
            Color::from_rgb8(0xFD, 0xF3, 0xF0),
            Color::from_rgb8(0xD8, 0xDC, 0xE2),
        )
    };
    CardPaint {
        fill,
        lit,
        chosen_spot,
        edge,
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(if dark { 0.35 } else { 0.12 }),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
    }
}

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

/// Wish 186: draws `content` and keeps asking for frames until `until`, so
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
    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> iced::Size<iced::Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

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

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
        renderer: &iced::Renderer,
    ) -> iced::mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

/// Width of the left window edge that auto-opens the Pages thumbnail sidebar
/// during a file/page drag so users can drop directly between specific pages.
pub const PAGES_REVEAL_WIDTH: f32 = 56.0;
/// Top/bottom edge band inside the thumbnails viewport that auto-scrolls the
/// page list smoothly while dragging a file over it.
const THUMB_DRAG_SCROLL_ZONE: f32 = 56.0;
const THUMB_DRAG_SCROLL_MIN_STEP: f32 = 2.5;
const THUMB_DRAG_SCROLL_INITIAL_STEP: f32 = 14.0;
const THUMB_DRAG_SCROLL_MAX_STEP: f32 = 64.0;
const THUMB_DRAG_RAMP_SECONDS: f32 = 1.2;
const THUMB_DRAG_STEP_SECONDS: f32 = 0.016;

pub(super) struct EdgeHold {
    start: Instant,
    last: Instant,
}

const DROP_FOOTER_GAP: f32 = 14.0;
const DROP_FOOTER_HEIGHT: f32 = 30.0;
/// Space inside a drop card on each side of its lines.
const DROP_CARD_PADDING: f32 = 16.0;
/// Space inside the hint pill on each side of its line.
const DROP_HINT_PADDING: f32 = 14.0;
/// The overlay keeps this much of the canvas clear on each side.
const DROP_SIDE_ROOM: f32 = 52.0;
/// Card titles and the lines under them.
const DROP_TITLE_SIZE: f32 = 15.0;
const DROP_LINE_SIZE: f32 = 12.5;
/// Stacked cards (wish 169): their titles and lines, the room inside them
/// on each side, and the gap between the symbol and the lines.
const DROP_ROW_TITLE_SIZE: f32 = 13.0;
const DROP_ROW_LINE_SIZE: f32 = 12.0;
const DROP_ROW_PADDING: f32 = 12.0;
const DROP_ROW_ICON_GAP: f32 = 8.0;
/// The card symbol's square ([`DropCardSymbol`]).
const DROP_SYMBOL: f32 = 30.0;

/// Wish 169, the reader on the drop cards in a narrow window: "very ugly please
/// fix this". Each line of the cards and the hint stays on one line: the
/// first of `choices`, longest first, that fits `room` at `size` in `font`,
/// or else the last, shortest one. A normal window shows the full wording.
pub(super) fn fitting_line(choices: &[String], size: f32, font: iced::Font, room: f32) -> String {
    choices
        .iter()
        .find(|line| line_width(line, size, font) <= room)
        .or(choices.last())
        .cloned()
        .unwrap_or_default()
}

/// How wide `line` is on one line at `size` in `font`.
pub(crate) fn line_width(line: &str, size: f32, font: iced::Font) -> f32 {
    use iced::advanced::graphics::text::Paragraph;
    use iced::advanced::text::{self, Paragraph as _};
    Paragraph::with_text(text::Text {
        content: line,
        bounds: iced::Size::INFINITE,
        size: iced::Pixels(size),
        line_height: Default::default(),
        font,
        align_x: Default::default(),
        align_y: iced::alignment::Vertical::Top,
        shaping: text::Shaping::Advanced,
        wrapping: text::Wrapping::None,
    })
    .min_width()
}

/// The narrowest a side-by-side drop card gets. A canvas too narrow for two
/// of them stacks the cards instead (wish 169).
const DROP_CARD_MIN: f32 = 156.0;
/// The gap between the two side-by-side cards.
const DROP_CARD_GAP: f32 = 16.0;
/// Stacked cards (wish 169): their height, the gap between them, the room
/// kept clear on each side of them, and the widest they get.
const DROP_ROW_HEIGHT: f32 = 52.0;
const DROP_ROW_GAP: f32 = 8.0;
fn row_margin(width: f32) -> f32 {
    ((width - 130.) * 0.5).clamp(30., 52.)
}
const DROP_ROW_MAX: f32 = 340.0;

/// Wish 169: whether `canvas` is too narrow for the two drop cards side by
/// side, as in Cove's smallest window with the sidebar open. They then
/// stack as two short rows, Add to This PDF on top.
pub fn drop_cards_stacked(canvas: iced::Rectangle) -> bool {
    canvas.width < 2.0 * (DROP_SIDE_ROOM + DROP_CARD_MIN) + DROP_CARD_GAP
}

/// Exact rectangles `(add_card, open_card)` in window coordinates for the
/// two drop cards above the fixed-height footer hint, centred in `canvas`.
/// Side by side they are up to `232 × 128 pt` with a `16 pt` gap. Wish 163,
/// The reader: "swap the add pdf to tab and add pdf to current pdf when dragging a
/// file to it": Add to This PDF is on the left, Open in New Tab on the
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
/// row (wish 169), and the sizes and room of its lines. The cards a dragged
/// file brings up and the one a tab pulled over its own window brings up
/// (wish 184) share it, so they look the same.
#[derive(Debug, Clone, Copy)]
struct DropCard {
    width: f32,
    height: f32,
    stacked: bool,
    title_size: f32,
    line_size: f32,
    padding: iced::Padding,
}

impl DropCard {
    /// The card [`drop_card_bounds`] lays out in `canvas`.
    fn for_canvas(canvas: iced::Rectangle) -> Self {
        let (left_rect, _) = drop_card_bounds(canvas);
        let (width, height) = (left_rect.width, left_rect.height);
        // Wish 169: in a canvas too narrow for two cards side by side they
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
    /// (wish 184): as wide as a card gets beside another, or as the canvas
    /// leaves room for, alone in the middle.
    fn alone(canvas: iced::Rectangle) -> Self {
        let width = (canvas.width - 2.0 * row_margin(canvas.width)).min(232.0);
        let mut card = Self::for_canvas(iced::Rectangle {
            width: 2.0 * (width + DROP_SIDE_ROOM) + DROP_CARD_GAP,
            ..canvas
        });
        card.width = width;
        card
    }

    /// Wish 169: how wide a line of the card may be, so that in a narrow
    /// window the lines drop their less needed part rather than wrap or
    /// spill.
    fn line_room(&self) -> f32 {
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
    /// pointer rests on it, and as strong as `look`'s fade (wish 186).
    fn view<'a, M: 'a>(
        self,
        icon: crate::ui::Icon,
        _sf: &'static str,
        title: String,
        subtitle: String,
        look: CardLook,
    ) -> iced::Element<'a, M> {
        let active = look.lit;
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
        #[cfg(target_os = "macos")]
        let badge: iced::Element<'a, M> = iced::Element::new(DropCardSymbol {
            sf_name: _sf,
            active,
            fade,
        });
        #[cfg(not(target_os = "macos"))]
        let badge: iced::Element<'a, M> = ui::icon(icon, 26).into();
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
                    .scale_alpha(fade.now()),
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
                row![badge, lines].spacing(DROP_ROW_ICON_GAP).align_y(Center).into()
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
/// veil over the canvas. Wish 186: the veil fades as `fade` says, and the
/// cards grow gently into place as they come up. Wish 273: the cards and the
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
/// (wish 184), longest first: its title, the line under it, and the hint.
pub const NEW_WINDOW_TITLE: [&str; 2] = ["Open in New Window", "New Window"];
pub const NEW_WINDOW_LINE: [&str; 2] = ["Moves this tab to its own window", "Own window"];
pub const NEW_WINDOW_HINT: [&str; 2] = [
    "Drag back to the tab bar to keep it here · Esc to cancel",
    "Esc to cancel",
];

/// Wish 184, the reader: "What about pulling a tab out on its own window? And
/// dropping it there can it open a new window?" A tab pulled out of its row
/// and over its own window's page brings up this card over `area` (the
/// window below its tab row): Open in New Window, as the cards a file or
/// another window's tab brings up look (wishes 169, 172), its lines each on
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
        card.view(Icon::Add, "macwindow.badge.plus", title, line, look),
        drop_hint_pill(hint, room, look.fade),
        look.fade,
        Some(aside),
    )
}

/// The lines of the card a Cove window, or a tab pulled out of one, brings
/// up over another Markdown, photo or drawing window's page (wish 186),
/// longest first: its title and the line under it, for one tab and for
/// several (the line in Neon's words).
pub const JOIN_TITLE: [&str; 2] = ["Open in New Tab", "New Tab"];
pub const JOIN_TITLES: [&str; 2] = ["Open in New Tabs", "New Tabs"];
pub const JOIN_LINE: [&str; 2] = ["Moves it to this window", "This window"];
pub const JOIN_LINES: [&str; 2] = ["Moves all tabs to this window", "This window"];
pub const JOIN_HINT: [&str; 1] = ["Esc to cancel"];

/// Where the one join card sits in `area` (wish 186), so that the pointer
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

/// Wish 186, the reader: "Markdown/photo targets show nothing". A Cove window of
/// the same kind, or a tab pulled out of one, over a Markdown, photo or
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
        &choices(if finder { &["Keeps this file open", "Keep both"] } else if tabs > 1 { &JOIN_LINES } else { &JOIN_LINE }),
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
        card.view(Icon::Add, "plus.rectangle.on.rectangle", title, line, look),
        drop_hint_pill(hint, room, look.fade),
        look.fade,
        aside,
    )
}

/// Pages this window is dragging out, until the drag ends.
#[derive(Debug, Clone)]
pub struct OutgoingPages {
    pages: Vec<usize>,
    /// Dropped back on this window, which moved or copied them itself.
    handled: bool,
}

/// A checked PDF written to a file that a file manager can copy.
#[derive(Debug, Clone)]
pub struct PagesDragFile {
    pub(super) path: PathBuf,
    pub(super) bytes: Vec<u8>,
}

impl PdfWindow {
    /// `x`, `y` in the window as a point in document space, when over the
    /// page canvas.
    fn document_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let bounds = self.canvas_bounds.get();
        bounds
            .contains(iced::Point::new(x, y))
            .then_some((viewer.view.x + x - bounds.x, viewer.view.y + y - bounds.y))
    }

    /// Where among the pages a drop at window height `y` on the thumbnails
    /// goes.
    pub(super) fn thumbnail_gap_for(&self, y: f32) -> Option<usize> {
        let bounds = self.effective_thumbnails_bounds();
        self.drop_gap((y - bounds.y).clamp(0., bounds.height) + self.thumbnails_view.0)
    }

    fn thumbnail_gap(&self, y: f32) -> Option<usize> {
        if self.thumb_drag_y.is_some_and(|last| (last - y).abs() <= 4.)
            && let Some(gap) = self.sidebar_drop_gap()
        {
            return Some(gap);
        }
        self.thumbnail_gap_for(y)
    }

    pub(super) fn clear_thumbnail_hover(&mut self) {
        self.drop_hover = None;
        self.thumb_drag_y = None;
        self.thumb_rows = None;
        self.thumb_scroll_target = None;
        self.thumb_scroll_hold = None;
    }

    /// The thumbnails viewport bounds, or an immediate estimate on the first
    /// frame after auto-opening the Pages sidebar during a drag.
    pub(super) fn effective_thumbnails_bounds(&self) -> iced::Rectangle {
        let probed = self.thumbnails_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let canvas = self.canvas_bounds.get();
        let top = if canvas.y > 0.0 {
            canvas.y + 38.0
        } else {
            92.0
        };
        let height = (canvas.height - 38.0).max(200.0);
        iced::Rectangle::new(
            iced::Point::new(0.0, top),
            iced::Size::new(self.sidebar_width.value.max(180.0), height),
        )
    }

    /// Whether `x`, `y` in the window is over the page canvas.
    pub fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.document_point(x, y).is_some()
    }

    /// The bounds are shared by the drop overlay and its hit testing.
    pub fn drop_area(&self) -> iced::Rectangle {
        self.canvas_bounds.get()
    }

    /// Something is dragged over the window at `x`, `y`, or has left it
    /// (`None`): over the thumbnails, a line shows where it would go; over
    /// the PDF canvas with files, the Two-Card Drop Overlay appears.
    pub fn drag_over(&mut self, at: Option<(f32, f32)>) {
        let _ = self.drag_over_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count: crate::dnd::dragging_file_count(),
                is_single_image: false,
            },
        );
    }

    /// Drag-hover update carrying per-surface payload info (file count and
    /// whether the drag is a single raster image). Returns an optional scroll
    /// task when hovering near the top/bottom edge of the Pages thumbnails.
    pub fn drag_over_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
    ) -> Task<Message> {
        self.drag_over_file(at, info, None, crate::dnd::sidebar_shortcut(self.modifiers), None)
    }

    pub fn drag_over_file(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
        split_left: Option<iced::Rectangle>,
        control: bool,
        page_count: Option<usize>,
    ) -> Task<Message> {
        let Some((x, y)) = at else {
            self.clear_thumbnail_hover();
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            self.open_drop_card_bounds.set(iced::Rectangle::default());
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return Task::none();
        };
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            self.clear_thumbnail_hover();
            self.canvas_drop_hover = None;
            return Task::none();
        }
        // With split targets up, reserve only the corner above Split Left
        // for revealing Pages. An open sidebar keeps its own gap targets.
        let left_edge_min_y = self.canvas_bounds.get().y.max(54.0);
        if self.sidebar != Some(super::Sidebar::Thumbnails)
            && (0.0..=PAGES_REVEAL_WIDTH).contains(&x)
            && y >= left_edge_min_y
            && split_left.is_none_or(|rail| y < rail.y)
            && self.drop_cards.is_none_or(|cards| cards.add)
            && !(self.markup_bar && info.is_single_image)
        {
            self.drag_prev_sidebar.get_or_insert(self.sidebar);
            // The previous scrollable left its measured bounds behind
            // when the rail was closed. It will be rebuilt at the top.
            self.thumbnails_bounds.set(iced::Rectangle::default());
            self.thumbnails_view = (0., 0.);
            self.sidebar = Some(super::Sidebar::Thumbnails);
        }
        if self.drops_on_pages(x, y) && self.drop_cards.is_none_or(|cards| cards.add) {
            self.index_drag_rows();
            self.drop_hover = self.thumbnail_gap_for(y);
            self.canvas_drop_hover = None;
            self.drop_fade_in = None;
            self.drop_leaving = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            self.open_drop_card_bounds.set(iced::Rectangle::default());
            return self.track_thumbnail_edge(y);
        }
        self.clear_thumbnail_hover();
        self.update_canvas_drop_hover_with_info(Some((x, y)), info, control, page_count);
        Task::none()
    }

    pub(super) fn track_thumbnail_edge(&mut self, y: f32) -> Task<Message> {
        let previous = self.thumb_drag_y.replace(y);
        // Mouse events set the speed. The frame timer alone advances
        // it, so a moving pointer never scrolls faster than a still one.
        let speed = self.thumb_drag_scroll_delta(y, 0.);
        let old = previous.map_or(0., |pos| self.thumb_drag_scroll_delta(pos, 0.));
        if speed == 0. {
            self.thumb_scroll_target = None;
            self.thumb_scroll_hold = None;
        } else if self.thumb_scroll_hold.is_none() || old * speed <= 0. {
            self.thumb_scroll_target = None;
            self.thumb_scroll_hold = None;
            return self.auto_scroll_thumbnails_for_drag(y, Instant::now());
        }
        Task::none()
    }

    /// Velocity-proportional scroll step (in logical pt per 16 ms tick) when
    /// hovering inside the top or bottom edge band of the thumbnails list.
    fn thumb_drag_scroll_delta(&self, y: f32, held: f32) -> f32 {
        let bounds = self.effective_thumbnails_bounds();
        let zone = THUMB_DRAG_SCROLL_ZONE.min(bounds.height * 0.25).max(1.);
        let top_edge = bounds.y + zone;
        let bottom_edge = bounds.y + bounds.height - zone;
        let step = |depth: f32| {
            let t = depth.clamp(0.0, 1.0).powf(1.4);
            // Ease in at the outer edge. Pulling back toward the middle
            // restores fine control even after a long hold.
            let u = (held / THUMB_DRAG_RAMP_SECONDS).clamp(0., 1.);
            let ramp = u * u * (3. - 2. * u);
            THUMB_DRAG_SCROLL_MIN_STEP
                + (THUMB_DRAG_SCROLL_INITIAL_STEP - THUMB_DRAG_SCROLL_MIN_STEP) * t
                + (THUMB_DRAG_SCROLL_MAX_STEP - THUMB_DRAG_SCROLL_INITIAL_STEP) * ramp * t * t
        };
        if y < top_edge {
            -step((top_edge - y) / zone)
        } else if y > bottom_edge {
            step((y - bottom_edge) / zone)
        } else {
            0.0
        }
    }

    fn thumbnail_scroll_limit(&self) -> f32 {
        let height = self.effective_thumbnails_bounds().height;
        self.viewer().map_or(0., |viewer| {
            (self.gap_top(viewer.page_count()) + 3. - height).max(0.)
        })
    }

    pub fn wants_thumb_drag_scroll(&self) -> bool {
        let Some(y) = self.thumb_drag_y.filter(|_| {
            self.sidebar == Some(super::Sidebar::Thumbnails)
                && (self.reordering_thumbnails() || self.drop_hover.is_some())
        }) else {
            return false;
        };
        let velocity = self.thumb_drag_scroll_delta(y, 0.);
        let base = self.thumb_scroll_target.unwrap_or(self.thumbnails_view.0);
        velocity < 0. && base > 0. || velocity > 0. && base < self.thumbnail_scroll_limit()
    }

    pub fn tick_thumb_drag_scroll(&mut self) -> Task<Message> {
        if let Some(y) = self.thumb_drag_y.filter(|_| self.wants_thumb_drag_scroll()) {
            return self.auto_scroll_thumbnails_for_drag(y, Instant::now());
        }
        Task::none()
    }

    /// Integrate the elapsed time, bounding a late frame. Only an actual
    /// scroll report changes the offset used by the line and the release.
    fn auto_scroll_thumbnails_for_drag(&mut self, y: f32, now: Instant) -> Task<Message> {
        let (start, elapsed) = match &self.thumb_scroll_hold {
            Some(hold) => (
                hold.start,
                now.saturating_duration_since(hold.last)
                    .as_secs_f32()
                    .clamp(0.001, 0.024),
            ),
            None => (now, THUMB_DRAG_STEP_SECONDS),
        };
        self.thumb_scroll_hold = Some(EdgeHold { start, last: now });
        let held = now.saturating_duration_since(start).as_secs_f32();
        let delta = self.thumb_drag_scroll_delta(y, held) * (elapsed / THUMB_DRAG_STEP_SECONDS);
        let base = self.thumb_scroll_target.unwrap_or(self.thumbnails_view.0);
        let next = (base + delta).clamp(0., self.thumbnail_scroll_limit());
        if next == base {
            return Task::none();
        }
        self.thumb_scroll_target = Some(next);
        iced::widget::operation::scroll_to(
            self.thumbnails_id.clone(),
            iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(next),
            },
        )
    }

    /// Snapshots the active drop target synchronously when a drop is released,
    /// before async file decoding runs, and clears transient hover visuals.
    pub fn take_drop_target(&mut self, x: f32, y: f32, to_panel: bool) -> DropTarget {
        let over_sidebar = self.drops_on_pages(x, y);
        let at_gap = self.sidebar_drop_gap()
            .filter(|&gap| over_sidebar && self.thumbnail_gap(y) == Some(gap));
        self.clear_thumbnail_hover();
        let overlay_hover = self.canvas_drop_hover.take();
        let open_card = self.open_card_rect(self.drop_cards.unwrap_or(WindowCards::BOTH));
        self.open_drop_card_bounds.set(iced::Rectangle::default());
        let add_card = self.add_card_for(overlay_hover.is_some_and(|hover| hover.page_count.is_some()));
        self.add_drop_card_bounds.set(iced::Rectangle::default());
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return DropTarget::Default;
        }
        if let Some(gap) = at_gap {
            // Keep the auto-opened Pages sidebar visible so the user immediately
            // sees the newly inserted pages in place.
            self.drag_prev_sidebar = None;
            return DropTarget::PagesGap(gap);
        }
        if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        if over_sidebar {
            return DropTarget::Cancel;
        }
        let control_add = crate::dnd::sidebar_shortcut(self.modifiers)
            && overlay_hover.is_some_and(|hover| hover.card == Some(CanvasDropCard::AddToThisPdf));
        if (to_panel || control_add) && self.is_over_pages(x, y) {
            return DropTarget::AddToThisPdf;
        }
        if let Some(hover) = overlay_hover {
            let point = iced::Point::new(x, y);
            return match hover.card {
                Some(CanvasDropCard::AddToThisPdf) if add_card.contains(point) => DropTarget::AddToThisPdf,
                Some(CanvasDropCard::OpenInNewTab) if open_card.contains(point) => DropTarget::OpenInNewTab,
                _ => DropTarget::Cancel,
            };
        }
        DropTarget::Default
    }

    /// Wish 275: what letting go at `(x, y)` would do now, as
    /// [`Self::take_drop_target`] would answer, without clearing anything:
    /// so macOS shows the green plus only where a drop adds or opens.
    pub fn drop_target_now(&self, x: f32, y: f32, to_panel: bool) -> DropTarget {
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            return DropTarget::Default;
        }
        let over_sidebar = self.drops_on_pages(x, y);
        if let Some(gap) = self.sidebar_drop_gap()
            && over_sidebar
            && self.thumbnail_gap(y) == Some(gap)
        {
            return DropTarget::PagesGap(gap);
        }
        if over_sidebar {
            return DropTarget::Cancel;
        }
        let overlay_hover = self.canvas_drop_hover;
        let control_add = crate::dnd::sidebar_shortcut(self.modifiers)
            && overlay_hover.is_some_and(|hover| hover.card == Some(CanvasDropCard::AddToThisPdf));
        if (to_panel || control_add) && self.is_over_pages(x, y) {
            return DropTarget::AddToThisPdf;
        }
        if let Some(hover) = overlay_hover {
            let point = iced::Point::new(x, y);
            let open_card = self.open_card_rect(self.drop_cards.unwrap_or(WindowCards::BOTH));
            let add_card = self.add_card_for(hover.page_count.is_some());
            return match hover.card {
                Some(CanvasDropCard::AddToThisPdf) if add_card.contains(point) => DropTarget::AddToThisPdf,
                Some(CanvasDropCard::OpenInNewTab) if open_card.contains(point) => DropTarget::OpenInNewTab,
                _ => DropTarget::Cancel,
            };
        }
        DropTarget::Default
    }

    /// Wish 273: whether the cards step aside, as a split spot at the
    /// canvas's edge is chosen and fills half of it.
    pub fn set_drop_cards_aside(&self, aside: bool) {
        self.drop_cards_aside.set(aside);
    }

    /// Whether the Two-Card Drop Overlay is currently showing over the canvas.
    pub fn has_canvas_drop_overlay(&self) -> bool {
        self.canvas_drop_hover.is_some()
    }

    /// Drives the Two-Card Drop Overlay hover state (used both by live OS drags
    /// and deterministic tests / visual previews).
    pub fn set_canvas_drop_preview(&mut self, at: Option<(f32, f32)>, file_count: usize) {
        self.drop_hover = None;
        self.update_canvas_drop_hover_with_info(
            at,
            crate::dnd::DragPayloadInfo {
                file_count,
                is_single_image: false,
            },
            crate::dnd::sidebar_shortcut(self.modifiers),
            None,
        );
    }

    // A page drag offers just one card, centred in the same space as
    // the usual pair. Use its drawn bounds once layout has run.
    fn add_card_for(&self, pages: bool) -> iced::Rectangle {
        let probed = self.add_drop_card_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let (add, open) = drop_card_bounds(self.canvas_bounds.get());
        if !pages {
            return add;
        }
        iced::Rectangle {
            x: (add.x + open.x) * 0.5,
            y: (add.y + open.y) * 0.5,
            ..add
        }
    }

    fn update_canvas_drop_hover_with_info(
        &mut self,
        at: Option<(f32, f32)>,
        info: crate::dnd::DragPayloadInfo,
        control: bool,
        page_count: Option<usize>,
    ) {
        let Some((x, y)) = at else {
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            return;
        };
        if (info.file_count == 0 && page_count.is_none())
            || self.image_mode
            || (self.markup_bar && info.is_single_image)
            || self.rename_in_progress()
            || !matches!(self.state, State::Ready(_))
        {
            self.canvas_drop_hover = None;
            self.add_drop_card_bounds.set(iced::Rectangle::default());
            return;
        }
        let canvas = self.canvas_bounds.get();
        if !canvas.contains(iced::Point::new(x, y)) {
            self.canvas_drop_hover = None;
            return;
        }
        let cards = if page_count.is_some() {
            WindowCards::ADD_ONLY
        } else {
            self.drop_cards.unwrap_or(WindowCards::BOTH)
        };
        let point = iced::Point::new(x, y);
        let control = self.drop_cards.is_none() && control;
        let card = if cards.add && (self.add_card_for(page_count.is_some()).contains(point) || control) {
            Some(CanvasDropCard::AddToThisPdf)
        } else if cards.tabs > 0 && self.open_card_rect(cards).contains(point) {
            Some(CanvasDropCard::OpenInNewTab)
        } else {
            None
        };
        self.canvas_drop_hover = Some(CanvasDropHover {
            card,
            file_count: info.file_count,
            page_count,
        });
    }

    /// Wishes 172 and 186: a Cove window, or a tab pulled out of one, is
    /// over this window at `x`, `y`, or has left (`None`). The cards it
    /// brings (`cards`) fade in at once, the Pages sidebar opens at the
    /// left edge as for a file. Only cards wait for a deliberate pause;
    /// the sidebar shows its insertion line immediately. A card's
    /// `settle` (0 to 1) controls its accent as it becomes chosen.
    pub fn window_drag_over(
        &mut self,
        at: Option<(f32, f32)>,
        cards: WindowCards,
        chosen: bool,
        settle: f32,
    ) -> Task<Message> {
        self.window_drag_with_rails(at, cards, chosen, settle, None)
    }

    pub fn window_drag_with_rails(
        &mut self,
        at: Option<(f32, f32)>,
        cards: WindowCards,
        chosen: bool,
        settle: f32,
        split_left: Option<iced::Rectangle>,
    ) -> Task<Message> {
        let shown = self.canvas_drop_hover.filter(|_| self.drop_cards.is_some());
        let cards_before = self.drop_cards;
        self.drop_cards = at.map(|_| cards);
        self.drop_pointer = at;
        self.drop_unchosen = at.is_some() && !chosen;
        self.drop_settle = if at.is_some() {
            settle.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let task = self.drag_over_file(
            at,
            crate::dnd::DragPayloadInfo {
                file_count: 1,
                is_single_image: false,
            },
            split_left,
            false,
            None,
        );
        if self.sidebar_drop_gap().is_some() {
            // A narrow, labelled gap is already an explicit destination.
            // Remove the cards, even if they were mid-fade on the last frame.
            self.drop_unchosen = false;
            self.drop_settle = 1.;
            return task;
        }
        let now = std::time::Instant::now();
        match (shown, self.canvas_drop_hover) {
            // They came up: they fade in, gently growing into place.
            (None, Some(_)) => {
                self.drop_leaving = None;
                self.drop_fade_in = Some(Fade::new(now, 0.0, 1.0, Fade::IN));
            }
            // They went: they fade out where they were.
            (Some(hover), None) => {
                let from = self.drop_fade_in.map_or(1.0, |fade| fade.at(now));
                self.drop_leaving =
                    Some((hover, cards_before, Fade::new(now, from, 0.0, Fade::OUT)));
                self.drop_fade_in = None;
            }
            _ => {}
        }
        if at.is_none() {
            self.open_drop_card_bounds.set(iced::Rectangle::default());
        }
        task
    }

    /// Wish 186: what a Cove window over this window at `x`, `y` would land
    /// on now, with the cards it brought up: a gap among the pages in the
    /// Pages sidebar, or a card. Nothing changes; the app watches how long
    /// the pointer stays on one before it counts as chosen.
    pub fn window_drop_spot(&self, x: f32, y: f32) -> Option<DropTarget> {
        let cards = self.drop_cards?;
        if !matches!(self.state, State::Ready(_)) || self.image_mode {
            return None;
        }
        if cards.add && self.drops_on_pages(x, y) {
            return self.thumbnail_gap(y).map(DropTarget::PagesGap);
        }
        self.canvas_drop_hover?;
        let point = iced::Point::new(x, y);
        if cards.add && self.add_card_for(false).contains(point) {
            return Some(DropTarget::AddToThisPdf);
        }
        (cards.tabs > 0 && self.open_card_rect(cards).contains(point))
            .then_some(DropTarget::OpenInNewTab)
    }

    /// Where the Open in New Tab card is drawn for `cards`: beside Add to
    /// This PDF, or alone in the middle (wish 186).
    fn open_card_rect(&self, cards: WindowCards) -> iced::Rectangle {
        let canvas = self.canvas_bounds.get();
        if cards.add {
            return drop_card_bounds(canvas).1;
        }
        let probed = self.open_drop_card_bounds.get();
        if probed.width > 1.0 && probed.height > 1.0 {
            return probed;
        }
        let card = join_card_bounds(canvas.size());
        card + iced::Vector::new(canvas.x, canvas.y)
    }

    /// Lays the page canvas out at `bounds`, as drawing the window does:
    /// for the app's headless tests, which draw nothing (wish 172).
    #[doc(hidden)]
    pub fn lay_out_canvas(&self, bounds: iced::Rectangle) {
        self.canvas_bounds.set(bounds);
    }

    /// Where a Cove window let go at `x`, `y` lands (wish 172): on a card
    /// the overlay shows, or on a gap among the pages in the Pages sidebar,
    /// once the pointer has moved since they came up. Anywhere else, or
    /// before, `None`: the window was only moved. The cards go.
    pub fn window_drop_target(&mut self, x: f32, y: f32) -> Option<DropTarget> {
        let chosen = !std::mem::take(&mut self.drop_unchosen);
        let cards = self.drop_cards.unwrap_or(WindowCards::BOTH);
        let shown = chosen && self.canvas_drop_hover.is_some();
        let point = iced::Point::new(x, y);
        let over_add = shown && cards.add && self.add_card_for(false).contains(point);
        let over_open = shown && cards.tabs > 0 && self.open_card_rect(cards).contains(point);
        let on_pages = chosen && cards.add && self.drops_on_pages(x, y);
        let opened_sidebar = self.drag_prev_sidebar;
        let target = self.take_drop_target(x, y, false);
        // The cards go where they are, fading out.
        if let Some(hover) = self
            .canvas_drop_hover
            .or(self.drop_leaving.map(|(hover, ..)| hover))
        {
            let now = std::time::Instant::now();
            let from = self.drop_fade_in.map_or(1.0, |fade| fade.at(now));
            self.drop_leaving = Some((hover, Some(cards), Fade::new(now, from, 0.0, Fade::OUT)));
        }
        self.drop_cards = None;
        self.drop_pointer = None;
        self.drop_fade_in = None;
        self.drop_settle = 0.0;
        let target = match target {
            DropTarget::PagesGap(gap) if on_pages => Some(DropTarget::PagesGap(gap)),
            _ if over_add => Some(DropTarget::AddToThisPdf),
            _ if over_open => Some(DropTarget::OpenInNewTab),
            _ => None,
        };
        // Only moved: a Pages sidebar the drag opened closes again.
        if target.is_none()
            && let Some(sidebar) = opened_sidebar
        {
            self.sidebar = sidebar;
        }
        target
    }

    /// Pages of another Cove window are on their way here (wish 172), as a
    /// dropped file's are once read: their place is kept at the gap `target` names or at the end. They arrive
    /// as [`Message::InsertRead`] with the id returned, and go in by the
    /// same steps, one ⌘Z undoing them. No id when pages cannot go in now.
    pub fn begin_window_insert(&mut self, target: DropTarget) -> (Task<Message>, Option<u64>) {
        if self.image_mode || self.rename_in_progress() || !matches!(self.state, State::Ready(_)) {
            return (Task::none(), None);
        }
        if self.page_commands_wait() {
            self.notice = Some(crate::fl!("pages-insert-busy"));
            return (Task::none(), None);
        }
        let gap = match target {
            DropTarget::PagesGap(gap) => Some(gap),
            _ => self.viewer().map(PdfViewer::page_count),
        };
        let Some(map) = self.insertion_map() else {
            return (Task::none(), None);
        };
        (Task::none(), Some(self.queue_pending_insert(map, gap)))
    }

    /// This whole document as a PDF with every edit accepted in it, for its
    /// pages to be copied into another window (wish 172). Typing is
    /// committed first; the worker takes it before writing, and validates
    /// the PDF it writes. The drop's pages never go into this document's
    /// file; only its own committed typing is saved to it, by the usual
    /// autosave, as when switching tabs.
    #[expect(clippy::type_complexity, reason = "Return immediate UI work separately from the deferred PDF bytes")]
    pub fn export_document(
        &mut self,
    ) -> (
        Task<Message>,
        Option<
            std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send>>,
        >,
    ) {
        if self.image_mode || self.page_commands_wait() {
            return (Task::none(), None);
        }
        let commit = self.commit_typing();
        let Some(viewer) = self.viewer() else {
            return (commit, None);
        };
        let (send, bytes) = iced::futures::channel::oneshot::channel();
        let receiver = viewer.handle.export(
            prev_pdf::engine::ExportOptions::default(),
            Box::new(move |written| {
                let _ = send.send(written.to_vec());
                Ok(())
            }),
        );
        let ready = async move {
            prev_pdf::worker::flatten(receiver.await)
                .map_err(|error| crate::i18n::Describe::describe(&error))?;
            bytes.await.map_err(|_| crate::fl!("pages-export-stopped"))
        };
        (commit, Some(Box::pin(ready)))
    }

    /// The drop cards over the canvas: up while something is dragged over
    /// it, or fading out where they were once a Cove window's drag has
    /// left (wish 186).
    pub(super) fn drop_overlay(&self) -> Option<iced::Element<'_, Message>> {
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

    /// Renders Opus's translucent Two-Card Drop Overlay over the PDF canvas
    /// while PDFs or images are dragged over it, with the cards `cards` a
    /// Cove window brings (both for files), as strong as `fade`; `live`
    /// while the drag is still over it.
    pub(super) fn canvas_drop_overlay<'a>(
        &'a self,
        hover: CanvasDropHover,
        cards: Option<WindowCards>,
        fade: Fade,
        live: bool,
    ) -> iced::Element<'a, Message> {
        let both = if hover.page_count.is_some() {
            WindowCards::ADD_ONLY
        } else {
            cards.unwrap_or(WindowCards::BOTH)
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

        // Open in New Tabs alone (wish 186) is the one card in the middle,
        // as the Open in New Window card is (wish 184).
        let open_shape = if both.add {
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
        // Wish 186: the card under the pointer comes up in the accent as the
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
        // Wish 163: Add to This PDF on the left, Open in New Tab on the right.
        let add_card = ui::probe::probe(
            card.view(
                Icon::NoteAdd,
                "doc.badge.plus",
                title(["Add to This PDF", "Add to PDF"]),
                files_label,
                look(CanvasDropCard::AddToThisPdf),
            ),
            &self.add_drop_card_bounds,
        );
        let open_title = if both.tabs > 1 {
            title_for(open_shape, ["Open in New Tabs", "New Tabs"])
        } else {
            title_for(open_shape, ["Open in New Tab", "New Tab"])
        };
        let open_card = open_shape.view(
            Icon::Add,
            "plus.rectangle.on.rectangle",
            open_title,
            unchanged_label,
            look(CanvasDropCard::OpenInNewTab),
        );
        let card_pair: iced::Element<'a, Message> = if both.tabs == 0 {
            // A photo or drawing from another Cove window can only be
            // added here (wish 172).
            add_card
        } else if !both.add {
            // Several PDFs from another Cove window can only open here as
            // tabs (wish 186).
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
    /// the other (wish 186).
    fn window_drop_spot_card(&self) -> Option<CanvasDropCard> {
        let (x, y) = self.drop_pointer?;
        match self.window_drop_spot(x, y)? {
            DropTarget::AddToThisPdf => Some(CanvasDropCard::AddToThisPdf),
            DropTarget::OpenInNewTab => Some(CanvasDropCard::OpenInNewTab),
            _ => None,
        }
    }

    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// a drop over the page goes among the pages, at the end, as a drop on
    /// the thumbnails would. Returns files it does not take, for the app
    /// to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>) {
        let (task, files, _) = self.drop_in_checked(x, y, dropped, action, to_panel);
        (task, files)
    }

    /// Takes a drop at `x`, `y` and reports whether the window accepted the
    /// payload (`false` when the drop was refused, such as while a rename is
    /// in flight, so a cross-window page Move never deletes the source page).
    pub fn drop_in_checked(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        self.drop_in_with_target(x, y, dropped, action, to_panel, DropTarget::Default)
    }

    /// Takes a drop at `x`, `y` using an optional pre-resolved [`DropTarget`]
    /// captured synchronously at drop time (before async payload decoding).
    pub fn drop_in_with_target(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
        target: DropTarget,
    ) -> (Task<Message>, Vec<PathBuf>, bool) {
        let target = if target == DropTarget::Default
            && (self.canvas_drop_hover.is_some() || matches!(dropped, Dropped::Pages(_)))
        {
            self.take_drop_target(x, y, to_panel)
        } else {
            target
        };
        // Page moves must have a confirmed destination before committing
        // typing or changing either document. Never use the current page.
        let rejected_pages = matches!(dropped, Dropped::Pages(_))
            && !matches!(target, DropTarget::PagesGap(_) | DropTarget::AddToThisPdf);
        if target == DropTarget::Cancel || rejected_pages {
            self.drag_over(None);
            if rejected_pages {
                self.cancel_outgoing_move();
            }
            return (Task::none(), Vec::new(), false);
        }
        self.drop_hover = None;
        self.canvas_drop_hover = None;
        self.add_drop_card_bounds.set(iced::Rectangle::default());
        if self.rename_in_progress() {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), Vec::new(), false);
        }
        if !matches!(self.state, State::Ready(_)) {
            if let Some(prev) = self.drag_prev_sidebar.take() {
                self.sidebar = prev;
            }
            return (Task::none(), dropped_files(dropped), false);
        }
        let add_card_targeted = target == DropTarget::AddToThisPdf;
        let explicit_open_tab = target == DropTarget::OpenInNewTab;
        let on_pages_gap = match target {
            DropTarget::PagesGap(gap) if !self.image_mode => Some(gap),
            DropTarget::Default if self.drops_on_pages(x, y) && !self.image_mode => {
                self.thumbnail_gap(y)
            }
            _ => None,
        };
        let on_pages = on_pages_gap.is_some();
        if on_pages {
            self.drag_prev_sidebar = None;
        } else if let Some(prev) = self.drag_prev_sidebar.take() {
            self.sidebar = prev;
        }
        let to_pages = !explicit_open_tab
            && (on_pages
                || (to_panel && !self.image_mode)
                || (add_card_targeted && !self.image_mode));
        // Where among the pages it goes: the line on the thumbnails, else
        // the end.
        let gap = if let Some(gap) = on_pages_gap {
            Some(gap)
        } else {
            self.viewer().map(|viewer| viewer.page_count())
        };
        let at = self.document_point(x, y);
        match dropped {
            Dropped::Pages(_) if !self.image_mode && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Pages(bytes) if !self.image_mode => {
                let commit = self.commit_typing();
                let State::Ready(viewer) = &mut self.state else {
                    return (commit, Vec::new(), false);
                };
                let gap = on_pages_gap.unwrap_or_else(|| viewer.page_count());
                // Pages of this window, dragged out and back: moved or
                // copied here.
                if let Some(outgoing) = self.outgoing_pages.as_mut() {
                    outgoing.handled = true;
                    if action == Action::Move {
                        let pages = outgoing.pages.clone();
                        let task = viewer.move_pages(&pages, gap);
                        return (
                            Task::batch([commit, self.viewer_task(task)]),
                            Vec::new(),
                            true,
                        );
                    }
                }
                let task = viewer.insert_document(gap, bytes);
                (
                    Task::batch([commit, self.viewer_task(task)]),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("drag-pages-need-document"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(_) if to_pages && self.page_commands_wait() => {
                self.notice = Some(crate::fl!("pages-insert-busy"));
                (Task::none(), Vec::new(), false)
            }
            Dropped::Image(image) if to_pages => {
                let commit = self.commit_typing();
                let insert = self.insert_images_at(vec![image], gap);
                (Task::batch([commit, insert]), Vec::new(), true)
            }
            Dropped::Image(image) if self.markup_bar => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                    Arc::new(image),
                    at,
                ))),
                Vec::new(),
                true,
            ),
            Dropped::Image(_) => (Task::none(), Vec::new(), false),
            Dropped::Text(text) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, at))),
                Vec::new(),
                true,
            ),
            // PDFs and images go in among the pages; other files open as
            // usual.
            Dropped::Files(paths) if to_pages => {
                let (pages, others): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| becomes_pages(path));
                if pages.is_empty() {
                    return (Task::none(), others, true);
                }
                if self.page_commands_wait() {
                    self.notice = Some(crate::fl!("pages-insert-busy"));
                    return (Task::none(), others, false);
                }
                let commit = self.commit_typing();
                let insert = self.insert_files_at(pages, gap);
                (Task::batch([commit, insert]), others, true)
            }
            // A photo dropped on the canvas is an edit only during markup
            // (and never when the user explicitly chose Open in New Tab).
            Dropped::Files(paths)
                if !explicit_open_tab
                    && self.markup_bar
                    && paths.len() == 1
                    && at.is_some_and(|(x, y)| {
                        self.viewer()
                            .is_some_and(|viewer| viewer.layout.hit(x, y).is_some())
                    }) =>
            {
                let path = paths[0].clone();
                let Ok(Some(crate::filetype::FileKind::Image(format))) =
                    crate::filetype::detect_path(&path)
                else {
                    return (Task::none(), paths, true);
                };
                (
                    Task::perform(
                        spawn(move || {
                            std::fs::read(&path)
                                .ok()
                                .and_then(|bytes| crate::paste::decode(&bytes, format))
                        }),
                        move |result| Message::DroppedImage(result.ok().flatten(), at),
                    ),
                    Vec::new(),
                    true,
                )
            }
            Dropped::Files(paths) => (Task::none(), paths, true),
            Dropped::Nothing => (Task::none(), Vec::new(), false),
        }
    }

    /// Tells an image's markup whether the pointer is over the image
    /// window's sidebar.
    pub fn set_pointer_over_outer_sidebar(&mut self, over: bool) {
        self.pointer_over_sidebar = over.then_some(0);
    }

    /// Whether an image annotation is being moved by its body.
    pub(super) fn moving_image(&self) -> bool {
        self.viewer()
            .is_some_and(|viewer| viewer.moving_image().is_some())
    }

    /// An image annotation moved over the sidebar shows the line where it
    /// would go; let go there, it becomes a page (or, in an image's markup,
    /// an image of the window) instead of moving on its page. Shift, or
    /// Command on macOS, moves it there. `None` leaves the message to the
    /// viewer. The page canvas does not see where the pointer is outside
    /// it, so the sidebar tracks that.
    pub(super) fn image_to_panel(&mut self, message: &PdfMessage) -> Option<Task<Message>> {
        if !matches!(message, PdfMessage::Release { .. }) || !self.moving_image() {
            return None;
        }
        self.drop_hover = None;
        let gap = self.pointer_over_sidebar?;
        let moving = self.modifiers.shift() || (cfg!(target_os = "macos") && self.modifiers.logo());
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let (page, annotation) = viewer
            .moving_image()
            .map(|(page, annotation)| (page, annotation.clone()))?;
        viewer.cancel_move();
        let render = viewer.render_annotation(page, &annotation);
        let id = annotation.id;
        Some(Task::perform(render, move |result| {
            Message::AnnotationRendered(result, gap, page, id.clone(), moving)
        }))
    }

    pub(super) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        page: usize,
        id: String,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let added = if self.image_mode {
            self.effects.push(super::Effect::ToSidebar(image));
            Task::none()
        } else {
            self.insert_images_at(vec![image], Some(gap))
        };
        if !moving {
            return added;
        }
        let Some(viewer) = self.viewer_mut() else {
            return added;
        };
        if viewer.annotation(page, &id).is_none() {
            return added;
        }
        let removed = viewer.remove_annotation(page, &id);
        Task::batch([added, self.viewer_task(removed)])
    }

    pub(super) fn dropped_image(
        &mut self,
        image: Option<Bitmap>,
        at: Option<(f32, f32)>,
    ) -> Task<Message> {
        match image {
            Some(image) => self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                Arc::new(image),
                at,
            ))),
            None => {
                self.notice = Some(crate::fl!("drag-image-unsupported"));
                Task::none()
            }
        }
    }

    /// Starts dragging selected text or an area out of the document.
    pub(super) fn drag_out(&mut self, out: Outgoing) -> Task<Message> {
        match out {
            Outgoing::Text(text) => {
                self.start_drag(drag::text_data(&text), None, false);
                Task::none()
            }
            Outgoing::Area(page, rect) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                match viewer.render_area(page, rect) {
                    Some(render) => Task::perform(render, Message::AreaDragReady),
                    None => Task::none(),
                }
            }
        }
    }

    pub(super) fn area_drag_ready(&mut self, result: Result<Bitmap, String>) -> Task<Message> {
        let bitmap = match result {
            Ok(bitmap) => bitmap,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-area-failed", error = error));
                return Task::none();
            }
        };
        let Some(png) = drag::png(&bitmap) else {
            return Task::none();
        };
        let icon = drag::icon(bitmap.width, bitmap.height, &bitmap.pixels);
        self.start_drag(vec![("image/png".to_owned(), png)], icon, false);
        Task::none()
    }

    pub(super) fn page_drag_name(&self, viewer: &PdfViewer, pages: &[usize]) -> String {
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::fl!("drag-file-pages"));
        let labels: Vec<String> = pages.iter().map(|page| viewer.page_label(*page)).collect();
        let name = match labels.as_slice() {
            [one] => crate::fl!("drag-file-one-page", name = stem, page = one.as_str()),
            [first, .., last] if pages.windows(2).all(|pair| pair[0] + 1 == pair[1]) => crate::fl!(
                "drag-file-page-range",
                name = stem,
                first = first.as_str(),
                last = last.as_str()
            ),
            [_, _, ..] if labels.len() <= 4 => {
                crate::fl!(
                    "drag-file-page-list",
                    name = stem,
                    labels = labels.join(", ")
                )
            }
            [_, _, ..] => crate::fl!("drag-file-page-count", name = stem, count = labels.len()),
            [] => stem,
        };
        let name = name.replace(['\u{2068}', '\u{2069}'], "");
        format!("{name}.pdf")
    }

    /// The pages dragged out of the window are ready to go, as a PDF.
    pub fn pages_drag_ready(
        &mut self,
        pages: Vec<usize>,
        result: Result<PagesDragFile, String>,
        _theme: &iced::Theme,
    ) -> Task<Message> {
        let PagesDragFile { path, bytes } = match result {
            Ok(file) => file,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-pages-failed", error = error));
                return Task::none();
            }
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        let data = vec![
            (crate::paste::PAGES_TYPE.to_owned(), bytes.clone()),
            (crate::dnd::URI_LIST_MIME.to_owned(), drag::uri_list(&path)),
            ("application/pdf".to_owned(), bytes),
        ];
        #[cfg(target_os = "macos")]
        let icon = pages.first().and_then(|&page| {
            let size = viewer.info.page_sizes.get(page)?;
            let previews: Vec<_> = pages
                .iter()
                .take(3)
                .map(|page| viewer.previews.get(page))
                .collect();
            Some(drag::page_icon(
                &previews,
                pages.len(),
                viewer.page_label(page),
                size.width / size.height.max(1.),
                _theme,
            ))
        });
        #[cfg(not(target_os = "macos"))]
        let icon = pages
            .first()
            .and_then(|page| viewer.previews.get(page))
            .and_then(drag::icon_from_handle);
        if self.start_drag(data, icon, true) {
            self.outgoing_pages = Some(OutgoingPages {
                pages,
                handled: false,
            });
        }
        Task::none()
    }

    pub(super) fn start_drag(
        &mut self,
        data: Vec<(String, Vec<u8>)>,
        icon: Option<drag::Icon>,
        allow_move: bool,
    ) -> bool {
        let started = drag::start(data, icon, allow_move);
        if started {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("drag-start-failed"));
        }
        started
    }

    /// Whether this window started the drag under way; the app tells it
    /// how the drag ended.
    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    pub fn outgoing_page_count(&self) -> Option<usize> {
        self.outgoing_pages.as_ref().map(|outgoing| outgoing.pages.len())
    }

    /// Prevents `drag_ended` from deleting the dragged pages when a
    /// destination window refused the drop.
    pub fn cancel_outgoing_move(&mut self) {
        if let Some(outgoing) = self.outgoing_pages.as_mut() {
            outgoing.handled = true;
        }
    }

    /// Records pages currently being dragged out of this window, for headless
    /// drag-and-drop tests where AppKit does not run the drag session.
    pub fn set_outgoing_pages(&mut self, pages: Vec<usize>) {
        self.outgoing_pages = Some(OutgoingPages {
            pages,
            handled: false,
        });
    }

    /// A drag this window started ended. Pages moved to another window or
    /// app are removed here.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        let Some(outgoing) = self.outgoing_pages.take() else {
            return Task::none();
        };
        if action != Some(Action::Move) || outgoing.handled || self.page_commands_wait() {
            return Task::none();
        }
        let commit = self.commit_typing();
        let State::Ready(viewer) = &mut self.state else {
            return commit;
        };
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        Task::batch([commit, self.viewer_task(task)])
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "drag_tests.rs"]
mod tests;

/// Whether a file dropped among the pages goes in as pages: a PDF, or an
/// image as a page of its own.
fn becomes_pages(path: &std::path::Path) -> bool {
    matches!(
        crate::filetype::detect_path(path),
        Ok(Some(
            crate::filetype::FileKind::Pdf
                | crate::filetype::FileKind::Image(_)
                | crate::filetype::FileKind::Svg
        ))
    )
}

#[cfg(target_os = "macos")]
struct DropCardSymbol {
    sf_name: &'static str,
    active: bool,
    fade: Fade,
}

#[cfg(target_os = "macos")]
impl<Message> iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for DropCardSymbol {
    fn size(&self) -> iced::Size<iced::Length> {
        iced::Size::new(iced::Length::Fixed(30.0), iced::Length::Fixed(30.0))
    }

    fn layout(
        &mut self,
        _: &mut iced::advanced::widget::Tree,
        _: &iced::Renderer,
        _: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        iced::advanced::layout::Node::new(iced::Size::new(30.0, 30.0))
    }

    fn draw(
        &self,
        _: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        _: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        _: iced::mouse::Cursor,
        _: &iced::Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let color = if self.active {
            crate::ui::reading::accent(theme)
        } else {
            crate::ui::reading::title(theme)
        };
        let Some(handle) =
            crate::ui::reading::symbols_macos::tinted_sf_symbol(self.sf_name, 22.0, 30, color)
        else {
            return;
        };
        let bounds = layout.bounds();
        renderer.draw_image(
            iced::advanced::image::Image::new(handle)
                .filter_method(iced::widget::image::FilterMethod::Linear)
                .opacity(self.fade.now()),
            bounds,
            bounds,
        );
    }
}

fn dropped_files(dropped: Dropped) -> Vec<PathBuf> {
    match dropped {
        Dropped::Files(paths) => paths,
        _ => Vec::new(),
    }
}
