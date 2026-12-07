//! Non-invasive floating selection pill (Opus Margin-Rail design) shared by
//! the PDF and Markdown readers.
//!
//! By default, places a slim `28 pt` vertical rail in the empty margin beside
//! the first selected line so adjacent lines above and below stay 100% clear.
//! Falls back to a `28 pt` tall horizontal pill 6 pt above (or below near the
//! top bar) when no margin room fits. Holding Shift fades the pill to 25% and
//! makes it completely click-through so the reader can extend selections underneath.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Shell, Widget, overlay as iced_overlay};
use iced::mouse::{self, Cursor};
use iced::widget::{button, column, container, mouse_area, row, text, tooltip};
use iced::{
    Alignment, Color, Element, Event, Length, Point, Rectangle, Shadow, Size, Theme, Vector,
};

use super::reading as bar;
use super::{Icon, Scheme};

pub const PILL_THICKNESS: f32 = 28.0;
pub const BUTTON_SIZE: f32 = 24.0;
pub const PILL_PAD: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PillMode {
    MarginRail,
    Above,
    Below,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementInput {
    pub first_line: Rectangle,
    pub last_line: Rectangle,
    pub viewport: Rectangle,
    /// Right edge of the text column in viewport-local coordinates.
    pub column_right: f32,
    /// Outer margin limit (e.g. page right edge or viewport right edge) in viewport-local coords.
    pub margin_edge: f32,
    pub button_count: usize,
    pub pointer: Option<Point>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub mode: PillMode,
    pub bounds: Rectangle,
}

/// Computes the exact pill mode and viewport-local rectangle using Opus's
/// 3-rule placement spec plus the 8 pt pointer guard.
pub fn place(input: PlacementInput) -> Placement {
    let count = input.button_count.max(1) as f32;
    let span = PILL_PAD * 2.0 + BUTTON_SIZE * count;
    let v_left = input.viewport.x;
    let v_top = input.viewport.y;
    let v_right = input.viewport.x + input.viewport.width;
    let v_bottom = input.viewport.y + input.viewport.height;

    let f_right = input.first_line.x + input.first_line.width;
    let l_right = input.last_line.x + input.last_line.width;
    let margin_width = v_right.min(input.margin_edge) - input.column_right;

    // Rule 1: vertical margin rail when >= 40 pt empty margin exists and the
    // selection is within 160 pt of the column's right edge (avoids stranding
    // the rail far away from the left column of a two-column page).
    let (mode, mut bounds) =
        if margin_width >= 40.0 && (input.column_right - f_right.max(l_right)) <= 160.0 {
            let w = PILL_THICKNESS;
            let h = span;
            let x = (input.column_right + 8.0)
                .min(v_right - 32.0)
                .max(v_left + 8.0);
            let y = (input.first_line.y - 2.0)
                .clamp(v_top + 8.0, (v_bottom - 8.0 - h).max(v_top + 8.0));
            (
                PillMode::MarginRail,
                Rectangle::new(Point::new(x, y), Size::new(w, h)),
            )
        } else {
            let w = span;
            let h = PILL_THICKNESS;
            let x = (input.first_line.center_x() - w * 0.5)
                .clamp(v_left + 8.0, (v_right - 8.0 - w).max(v_left + 8.0));
            let above_y = input.first_line.y - 6.0 - h;
            if above_y >= v_top + 8.0 {
                (
                    PillMode::Above,
                    Rectangle::new(Point::new(x, above_y), Size::new(w, h)),
                )
            } else {
                let below_y = (input.last_line.y + input.last_line.height + 6.0)
                    .min((v_bottom - 8.0 - h).max(v_top + 8.0));
                (
                    PillMode::Below,
                    Rectangle::new(Point::new(x, below_y), Size::new(w, h)),
                )
            }
        };

    // Pointer guard: if the pill would land within 8 pt of the pointer, nudge
    // sideways so a quick follow-up click never hits a button by accident.
    if let Some(pointer) = input.pointer {
        let expanded = Rectangle::new(
            Point::new(bounds.x - 8.0, bounds.y - 8.0),
            Size::new(bounds.width + 16.0, bounds.height + 16.0),
        );
        if expanded.contains(pointer) {
            let min_x = v_left + 8.0;
            let max_x = (v_right - 8.0 - bounds.width).max(min_x);
            let try_right = pointer.x + 12.0;
            let try_left = pointer.x - 12.0 - bounds.width;
            if try_right <= max_x {
                bounds.x = try_right;
            } else if try_left >= min_x {
                bounds.x = try_left;
            } else {
                bounds.x = bounds.x.clamp(min_x, max_x);
            }
        }
    }

    Placement { mode, bounds }
}

#[derive(Debug, Clone)]
pub enum PillGlyph {
    /// 12 pt color dot with 1 pt ring representing the active highlight color.
    HighlightDot(Color),
    Icon(Icon),
    /// Accent checkmark shown for 600 ms after Copy.
    CopiedCheck,
}

#[derive(Debug, Clone)]
pub struct PillAction<Message> {
    pub glyph: PillGlyph,
    pub tip: String,
    pub on_press: Message,
}

/// Builds a transparent full-area overlay layer that positions the selection
/// pill at `placement.bounds` without intercepting clicks anywhere outside the
/// pill (and passes ALL clicks through when `shift_faded` is true).
pub fn overlay<'a, Message: Clone + 'a>(
    placement: Placement,
    actions: Vec<PillAction<Message>>,
    shift_faded: bool,
    on_right_click: Option<Message>,
) -> Element<'a, Message> {
    let tip_pos = match placement.mode {
        PillMode::MarginRail => tooltip::Position::Right,
        PillMode::Above => tooltip::Position::Top,
        PillMode::Below => tooltip::Position::Bottom,
    };

    let buttons: Vec<Element<'a, Message>> = actions
        .into_iter()
        .map(|action| pill_button(action, tip_pos, shift_faded))
        .collect();

    let inner: Element<'a, Message> = match placement.mode {
        PillMode::MarginRail => column(buttons).spacing(0).align_x(Alignment::Center).into(),
        PillMode::Above | PillMode::Below => {
            row(buttons).spacing(0).align_y(Alignment::Center).into()
        }
    };

    let alpha = if shift_faded { 0.25 } else { 1.0 };
    let pill = container(inner)
        .padding(PILL_PAD)
        .width(placement.bounds.width)
        .height(placement.bounds.height)
        .style(move |theme| {
            let dark = Scheme::of(theme).dark;
            let bg = if dark {
                Color::from_rgb8(0x2B, 0x2D, 0x31)
            } else {
                Color::WHITE
            }
            .scale_alpha(alpha);
            let border = if dark {
                Color::from_rgb8(0x36, 0x38, 0x3F)
            } else {
                Color::from_rgb8(0xDF, 0xE1, 0xE5)
            }
            .scale_alpha(alpha);
            let shadow_alpha = if dark { 0.32 } else { 0.10 } * alpha;
            container::Style {
                background: Some(bg.into()),
                border: iced::border::rounded(14.0).width(1.0).color(border),
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, shadow_alpha),
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 8.0,
                },
                snap: true,
                ..Default::default()
            }
        });

    let pill: Element<'a, Message> = if let (false, Some(right)) = (shift_faded, on_right_click) {
        mouse_area(pill).on_right_press(right).into()
    } else {
        pill.into()
    };

    Element::new(PositionedPill {
        bounds: placement.bounds,
        pass_through: shift_faded,
        child: pill,
    })
}

fn sf_name_for_icon(icon: Icon) -> Option<&'static str> {
    match icon {
        Icon::ContentCopy => Some("doc.on.doc"),
        Icon::StickyNote => Some("note.text"),
        Icon::Search => Some("character.book.closed"),
        Icon::OpenInNew => Some("arrow.up.right.square"),
        Icon::Check => Some("checkmark"),
        _ => None,
    }
}

fn pill_button<'a, Message: Clone + 'a>(
    action: PillAction<Message>,
    tip_pos: tooltip::Position,
    shift_faded: bool,
) -> Element<'a, Message> {
    let alpha = if shift_faded { 0.25 } else { 1.0 };
    let face: Element<'a, Message> = match action.glyph {
        PillGlyph::HighlightDot(color) => {
            let dot = container(iced::widget::space())
                .width(12.0)
                .height(12.0)
                .style(move |theme| {
                    let dark = Scheme::of(theme).dark;
                    let ring = if dark {
                        Color::from_rgba(1.0, 1.0, 1.0, 0.22 * alpha)
                    } else {
                        Color::from_rgba(0.0, 0.0, 0.0, 0.18 * alpha)
                    };
                    container::Style {
                        background: Some(color.scale_alpha(alpha).into()),
                        border: iced::border::rounded(6.0).width(1.0).color(ring),
                        ..Default::default()
                    }
                });
            container(dot).center(BUTTON_SIZE).into()
        }
        PillGlyph::Icon(icon) => {
            #[cfg(target_os = "macos")]
            if let Some(sf_name) = sf_name_for_icon(icon) {
                return wrap_pill_button(
                    Element::new(SfPillIcon {
                        sf_name,
                        accent: false,
                        alpha,
                    }),
                    action.tip,
                    action.on_press,
                    tip_pos,
                    shift_faded,
                    alpha,
                );
            }
            container(super::icon(icon, 15.0))
                .center(BUTTON_SIZE)
                .into()
        }
        PillGlyph::CopiedCheck => {
            #[cfg(target_os = "macos")]
            {
                return wrap_pill_button(
                    Element::new(SfPillIcon {
                        sf_name: "checkmark",
                        accent: true,
                        alpha,
                    }),
                    action.tip,
                    action.on_press,
                    tip_pos,
                    shift_faded,
                    alpha,
                );
            }
            #[cfg(not(target_os = "macos"))]
            container(super::icon(Icon::Check, 15.0))
                .center(BUTTON_SIZE)
                .style(move |theme| {
                    let dark = Scheme::of(theme).dark;
                    let accent = if dark {
                        Color::from_rgb8(0xE0, 0x68, 0x4D)
                    } else {
                        Color::from_rgb8(0xC9, 0x4D, 0x33)
                    };
                    container::Style::default().color(accent.scale_alpha(alpha))
                })
                .into()
        }
    };

    wrap_pill_button(
        face,
        action.tip,
        action.on_press,
        tip_pos,
        shift_faded,
        alpha,
    )
}

#[cfg(target_os = "macos")]
struct SfPillIcon {
    sf_name: &'static str,
    accent: bool,
    alpha: f32,
}

#[cfg(target_os = "macos")]
impl<Message> Widget<Message, Theme, iced::Renderer> for SfPillIcon {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(BUTTON_SIZE), Length::Fixed(BUTTON_SIZE))
    }

    fn layout(&mut self, _: &mut Tree, _: &iced::Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(BUTTON_SIZE, BUTTON_SIZE))
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _: &iced::advanced::renderer::Style,
        layout: Layout<'_>,
        _: Cursor,
        _: &Rectangle,
    ) {
        use iced::advanced::image::Renderer as _;
        let scheme = Scheme::of(theme);
        let color = if self.accent {
            scheme.primary
        } else {
            scheme.on_surface
        }
        .scale_alpha(self.alpha);
        let Some(handle) = (if self.accent {
            bar::symbols_macos::tinted_sf_symbol_medium(self.sf_name, 12.0, 18, color)
        } else {
            bar::symbols_macos::tinted_sf_symbol(self.sf_name, 13.5, 18, color)
        }) else {
            return;
        };
        let b = layout.bounds();
        let draw_rect = Rectangle::new(
            Point::new(b.x + (b.width - 18.0) * 0.5, b.y + (b.height - 18.0) * 0.5),
            Size::new(18.0, 18.0),
        );
        renderer.draw_image(
            iced::advanced::image::Image::new(handle)
                .filter_method(iced::widget::image::FilterMethod::Linear),
            draw_rect,
            draw_rect,
        );
    }
}

fn wrap_pill_button<'a, Message: Clone + 'a>(
    face: Element<'a, Message>,
    tip: String,
    on_press: Message,
    tip_pos: tooltip::Position,
    shift_faded: bool,
    alpha: f32,
) -> Element<'a, Message> {
    let btn = button(face)
        .width(BUTTON_SIZE)
        .height(BUTTON_SIZE)
        .padding(0)
        .on_press_maybe((!shift_faded).then_some(on_press))
        .style(move |theme, status| {
            let dark = Scheme::of(theme).dark;
            let ink = if dark {
                Color::from_rgb8(0xEC, 0xEE, 0xF2)
            } else {
                Color::from_rgb8(0x1A, 0x1B, 0x1E)
            }
            .scale_alpha(alpha);
            let bg = match status {
                button::Status::Hovered if !shift_faded => {
                    Some(bar::tone(theme, 0xe5e7ea, 0x36383e).into())
                }
                button::Status::Pressed if !shift_faded => {
                    Some(bar::tone(theme, 0xdcdfe4, 0x3f4248).into())
                }
                _ => None,
            };
            button::Style {
                background: bg,
                text_color: ink,
                border: iced::border::rounded(12.0),
                ..Default::default()
            }
        });

    if shift_faded {
        return btn.into();
    }
    tooltip(
        btn,
        container(text(tip).size(11))
            .padding([5, 9])
            .style(|theme| {
                container::Style::default()
                    .background(bar::tone(theme, 0x1c1e21, 0x313338))
                    .color(Color::from_rgb8(0xf7, 0xf8, 0xf9))
                    .border(iced::border::rounded(7))
            }),
        tip_pos,
    )
    .delay(std::time::Duration::from_millis(450))
    .gap(6.0)
    .into()
}

/// Positions `child` at `bounds` inside a full-area transparent layer, forwarding
/// events ONLY when the cursor is inside `bounds` and `!pass_through`.
struct PositionedPill<'a, Message> {
    bounds: Rectangle,
    pass_through: bool,
    child: Element<'a, Message>,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for PositionedPill<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.child)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.child));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let child_limits = layout::Limits::new(Size::ZERO, self.bounds.size());
        let child = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &child_limits)
            .move_to(Point::new(self.bounds.x, self.bounds.y));
        layout::Node::with_children(max, vec![child])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if self.pass_through {
            return;
        }
        let Some(child_layout) = layout.children().next() else {
            return;
        };
        self.child.as_widget_mut().update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.pass_through {
            return mouse::Interaction::None;
        }
        let Some(child_layout) = layout.children().next() else {
            return mouse::Interaction::None;
        };
        if !cursor.is_over(child_layout.bounds()) {
            return mouse::Interaction::None;
        }
        self.child.as_widget().mouse_interaction(
            &tree.children[0],
            child_layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &iced::advanced::renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let Some(child_layout) = layout.children().next() else {
            return;
        };
        let draw_cursor = if self.pass_through {
            Cursor::Unavailable
        } else {
            cursor
        };
        self.child.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            child_layout,
            draw_cursor,
            viewport,
        );
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced_overlay::Element<'b, Message, Theme, iced::Renderer>> {
        if self.pass_through {
            return None;
        }
        let child_layout = layout.children().next()?;
        self.child.as_widget_mut().overlay(
            &mut tree.children[0],
            child_layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Returns `Some(url)` if `text` is a single clean HTTP(S) URL.
pub fn single_bare_url(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.contains(char::is_whitespace) {
        return None;
    }
    (trimmed.starts_with("https://") || trimmed.starts_with("http://")).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_in_margin_rail_by_default_when_room_exists() {
        let res = place(PlacementInput {
            first_line: Rectangle::new(Point::new(120.0, 200.0), Size::new(420.0, 16.0)),
            last_line: Rectangle::new(Point::new(120.0, 222.0), Size::new(400.0, 16.0)),
            viewport: Rectangle::new(Point::ORIGIN, Size::new(900.0, 700.0)),
            column_right: 560.0,
            margin_edge: 720.0,
            button_count: 4,
            pointer: None,
        });
        assert_eq!(res.mode, PillMode::MarginRail);
        assert_eq!(res.bounds.width, 28.0);
        assert_eq!(res.bounds.height, 100.0);
        assert!(res.bounds.x >= 568.0);
        // Does NOT overlap the selected line vertically or horizontally.
        assert!(res.bounds.x > 540.0);
    }

    #[test]
    fn left_column_of_two_column_paper_falls_back_above_instead_of_far_margin() {
        let res = place(PlacementInput {
            first_line: Rectangle::new(Point::new(60.0, 200.0), Size::new(200.0, 16.0)),
            last_line: Rectangle::new(Point::new(60.0, 220.0), Size::new(190.0, 16.0)),
            viewport: Rectangle::new(Point::ORIGIN, Size::new(900.0, 700.0)),
            column_right: 600.0, // > 160 pt away from F.right (260)
            margin_edge: 740.0,
            button_count: 4,
            pointer: None,
        });
        assert_eq!(res.mode, PillMode::Above);
        assert_eq!(res.bounds.width, 100.0);
        assert_eq!(res.bounds.height, 28.0);
        assert_eq!(res.bounds.y, 200.0 - 6.0 - 28.0);
    }

    #[test]
    fn flips_below_when_selection_sits_near_top_of_viewport() {
        let res = place(PlacementInput {
            first_line: Rectangle::new(Point::new(60.0, 18.0), Size::new(200.0, 16.0)),
            last_line: Rectangle::new(Point::new(60.0, 38.0), Size::new(180.0, 16.0)),
            viewport: Rectangle::new(Point::ORIGIN, Size::new(500.0, 700.0)),
            column_right: 480.0, // narrow margin (< 40)
            margin_edge: 500.0,
            button_count: 2,
            pointer: None,
        });
        assert_eq!(res.mode, PillMode::Below);
        assert_eq!(res.bounds.width, 52.0);
        assert_eq!(res.bounds.y, 38.0 + 16.0 + 6.0);
    }

    #[test]
    fn pointer_guard_moves_pill_away_from_cursor() {
        let res = place(PlacementInput {
            first_line: Rectangle::new(Point::new(120.0, 200.0), Size::new(420.0, 16.0)),
            last_line: Rectangle::new(Point::new(120.0, 222.0), Size::new(400.0, 16.0)),
            viewport: Rectangle::new(Point::ORIGIN, Size::new(900.0, 700.0)),
            column_right: 560.0,
            margin_edge: 720.0,
            button_count: 4,
            pointer: Some(Point::new(575.0, 210.0)),
        });
        assert!(
            res.bounds.x >= 575.0 + 10.0 || res.bounds.x + res.bounds.width <= 575.0 - 10.0,
            "expected pointer guard to dodge 575, got {:?}",
            res.bounds
        );
    }
}
