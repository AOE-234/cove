//! Universal Color Picker popover and conic spectrum swatch slot.
//!
//! Shared across Settings ▸ Appearance ▸ Custom, PDF Pen / Highlight / Note /
//! Shape / Text, and Photo markup. Offers a 240×150 saturation–brightness
//! square, a 240×12 hue spectrum slider, native macOS `NSColorSampler`
//! eyedropper, validated `#RRGGBB` hex input, recent custom colors, and a
//! progressive-disclosure "Replace a Swatch…" flow.

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{Column, Row, button, container, space, text, text_input};
use iced::{Center, Color, Element, Event, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::ui::Scheme;
use crate::ui::reading as bar;

const WIDTH: f32 = 264.0;
const SQUARE_H: f32 = 150.0;
const HUE_H: f32 = 12.0;

/// Live state for an open universal color picker.
#[derive(Debug, Clone)]
pub struct State {
    pub hue: f32,
    pub sat: f32,
    pub val: f32,
    pub hex_draft: String,
    pub hex_invalid: bool,
    pub replace_mode: bool,
    pub sampling: bool,
}

impl State {
    pub fn from_rgb(rgb: [u8; 3]) -> Self {
        let (hue, sat, val) = rgb_to_hsv(rgb);
        Self {
            hue,
            sat,
            val,
            hex_draft: format_hex(rgb),
            hex_invalid: false,
            replace_mode: false,
            sampling: false,
        }
    }

    pub fn rgb(&self) -> [u8; 3] {
        hsv_to_rgb(self.hue, self.sat, self.val)
    }

    pub fn color(&self) -> Color {
        let [r, g, b] = self.rgb();
        Color::from_rgb8(r, g, b)
    }

    pub fn set_rgb(&mut self, rgb: [u8; 3]) {
        let (h, s, v) = rgb_to_hsv(rgb);
        if s > 0.001 {
            self.hue = h;
        }
        self.sat = s;
        self.val = v;
        self.hex_draft = format_hex(rgb);
        self.hex_invalid = false;
    }

    fn finish_hsv(&mut self, commit: bool) -> Outcome {
        let rgb = self.rgb();
        self.hex_draft = format_hex(rgb);
        self.hex_invalid = false;
        if commit {
            Outcome::Commit(rgb)
        } else {
            Outcome::Preview(rgb)
        }
    }

    pub fn apply(&mut self, action: Action) -> Outcome {
        match action {
            Action::SatVal { sat, val, commit } => {
                self.sat = sat.clamp(0.0, 1.0);
                self.val = val.clamp(0.0, 1.0);
                self.finish_hsv(commit)
            }
            Action::Hue { hue, commit } => {
                self.hue = hue.rem_euclid(360.0);
                self.finish_hsv(commit)
            }
            Action::HexChanged(draft) => {
                let outcome = if let Some(rgb) = parse_hex(&draft) {
                    self.set_rgb(rgb);
                    Outcome::Preview(rgb)
                } else {
                    self.hex_invalid = !draft.trim().is_empty();
                    Outcome::None
                };
                self.hex_draft = draft;
                outcome
            }
            Action::HexSubmitted => {
                if let Some(rgb) = parse_hex(&self.hex_draft) {
                    self.set_rgb(rgb);
                    Outcome::Commit(rgb)
                } else {
                    self.hex_invalid = true;
                    Outcome::None
                }
            }
            Action::RecentPicked(rgb) => {
                self.set_rgb(rgb);
                Outcome::Commit(rgb)
            }
            Action::StartEyedropper => {
                self.sampling = true;
                Outcome::StartEyedropper
            }
            Action::ToggleReplace => {
                self.replace_mode = !self.replace_mode;
                Outcome::None
            }
            Action::RestoreDefaults => {
                self.replace_mode = false;
                Outcome::RestoreDefaults
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum Action {
    SatVal { sat: f32, val: f32, commit: bool },
    Hue { hue: f32, commit: bool },
    HexChanged(String),
    HexSubmitted,
    RecentPicked([u8; 3]),
    StartEyedropper,
    ToggleReplace,
    RestoreDefaults,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    None,
    Preview([u8; 3]),
    Commit([u8; 3]),
    StartEyedropper,
    RestoreDefaults,
}

pub fn format_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Parses `#RGB`, `RGB`, `#RRGGBB`, or `RRGGBB`.
pub fn parse_hex(input: &str) -> Option<[u8; 3]> {
    let trimmed = input.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => {
            let expand = |i: usize| -> Option<u8> {
                let d = u8::from_str_radix(&hex[i..i + 1], 16).ok()?;
                Some(d * 17)
            };
            Some([expand(0)?, expand(1)?, expand(2)?])
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some([r, g, b])
        }
        _ => None,
    }
}

pub fn rgb_to_hsv([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    let sat = if max <= 1e-6 { 0.0 } else { delta / max };
    (hue.rem_euclid(360.0), sat, max)
}

pub fn hsv_to_rgb(hue: f32, sat: f32, val: f32) -> [u8; 3] {
    let h = hue.rem_euclid(360.0);
    let s = sat.clamp(0.0, 1.0);
    let v = val.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h {
        h if h < 60.0 => (c, x, 0.0),
        h if h < 120.0 => (x, c, 0.0),
        h if h < 180.0 => (0.0, c, x),
        h if h < 240.0 => (0.0, x, c),
        h if h < 300.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_u8 = |u: f32| ((u + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    [to_u8(r1), to_u8(g1), to_u8(b1)]
}

/// The conic rainbow spectrum ring button used as the final swatch slot in
/// every palette. Shows `custom_dot` in the middle if set, or a `+` mark.
pub fn spectrum_slot<'a, M: Clone + 'a>(
    custom_dot: Option<[u8; 3]>,
    selected: bool,
    cell: f32,
    ring_diameter: f32,
    on_press: M,
) -> Element<'a, M> {
    let glyph = iced::widget::canvas(SpectrumRing {
        custom_dot,
        diameter: ring_diameter,
    })
    .width(ring_diameter)
    .height(ring_diameter);
    let btn = button(container(glyph).center(cell))
        .width(cell)
        .height(cell)
        .padding(0)
        .on_press(on_press)
        .style(move |theme, status| {
            let mut style = bar::choice_style(theme, status, false);
            if selected {
                style.border = iced::border::rounded(cell / 2.0)
                    .width(2.0)
                    .color(bar::title(theme));
            }
            style
        });
    bar::hover(btn, crate::fl!("color-picker-custom"))
}

struct SpectrumRing {
    custom_dot: Option<[u8; 3]>,
    diameter: f32,
}

impl<M> canvas::Program<M> for SpectrumRing {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = (self.diameter / 2.0 - 1.5).max(3.0);
        let segments = 36;
        let step = std::f32::consts::TAU / segments as f32;
        for i in 0..segments {
            let a0 = i as f32 * step;
            let a1 = (i + 1) as f32 * step + 0.04;
            let [r, g, b] = hsv_to_rgb(i as f32 * (360.0 / segments as f32), 0.90, 0.95);
            let p0 = Point::new(center.x + radius * a0.cos(), center.y + radius * a0.sin());
            let p1 = Point::new(center.x + radius * a1.cos(), center.y + radius * a1.sin());
            frame.stroke(
                &Path::line(p0, p1),
                Stroke::default()
                    .with_width(3.0)
                    .with_color(Color::from_rgb8(r, g, b))
                    .with_line_cap(canvas::LineCap::Round),
            );
        }
        if let Some([r, g, b]) = self.custom_dot {
            let inner_r = (radius - 3.5).max(2.5);
            frame.fill(&Path::circle(center, inner_r), Color::from_rgb8(r, g, b));
        } else {
            let arm = (radius - 5.0).clamp(2.5, 4.5);
            let stroke = Stroke::default()
                .with_width(1.4)
                .with_color(bar::ink(theme))
                .with_line_cap(canvas::LineCap::Round);
            frame.stroke(
                &Path::line(
                    Point::new(center.x - arm, center.y),
                    Point::new(center.x + arm, center.y),
                ),
                stroke,
            );
            frame.stroke(
                &Path::line(
                    Point::new(center.x, center.y - arm),
                    Point::new(center.x, center.y + arm),
                ),
                stroke,
            );
        }
        vec![frame.into_geometry()]
    }
}

/// Renders the universal 264 pt color picker popover card.
pub fn popover_card<'a, M: Clone + 'a>(
    state: &'a State,
    recent: &'a [String],
    has_overrides: bool,
    allow_replace: bool,
    wrap: impl Fn(Action) -> M + Copy + 'a,
) -> Element<'a, M> {
    if state.sampling {
        // Hidden while NSColorSampler samples the screen so the popover never blocks it.
        return space().width(0).height(0).into();
    }

    let square = iced::widget::canvas(SatValSquare {
        hue: state.hue,
        sat: state.sat,
        val: state.val,
        wrap,
    })
    .width(WIDTH)
    .height(SQUARE_H);

    let hue_slider = iced::widget::canvas(HueBar {
        hue: state.hue,
        wrap,
    })
    .width(WIDTH)
    .height(HUE_H + 6.0);

    let current = state.color();
    let preview = container(space().width(30).height(30)).style(move |theme| {
        container::Style::default().background(current).border(
            iced::border::rounded(8)
                .width(1.0)
                .color(bar::hairline(theme)),
        )
    });

    let invalid = state.hex_invalid;
    let hex_input = text_input("#RRGGBB", &state.hex_draft)
        .size(13)
        .padding([5, 10])
        .width(iced::Fill)
        .on_input(move |s| wrap(Action::HexChanged(s)))
        .on_submit(wrap(Action::HexSubmitted))
        .style(move |theme, status| {
            let s = Scheme::of(theme);
            let mut style = bar::search_input_style(theme, status);
            style.background = s.surface_container_highest.into();
            style.selection = s.selection;
            style.border = iced::border::rounded(15).width(1.0).color(if invalid {
                s.error
            } else if matches!(status, text_input::Status::Focused { .. }) {
                bar::search_focus_ring(theme)
            } else {
                bar::hairline(theme)
            });
            style
        });

    let dropper_glyph = iced::widget::canvas(EyedropperGlyph).width(16).height(16);
    let dropper = bar::hover(
        button(container(dropper_glyph).center(30))
            .width(30)
            .height(30)
            .padding(0)
            .on_press(wrap(Action::StartEyedropper))
            .style(|theme, status| bar::choice_style(theme, status, false)),
        crate::fl!("color-picker-eyedropper"),
    );
    let controls = Row::new()
        .spacing(8)
        .align_y(Center)
        .push(dropper)
        .push(preview)
        .push(hex_input);

    let mut body = Column::new()
        .spacing(10)
        .push(square)
        .push(hue_slider)
        .push(controls);

    let recents: Vec<[u8; 3]> = recent
        .iter()
        .filter_map(|hex| parse_hex(hex))
        .take(8)
        .collect();
    if !recents.is_empty() {
        let mut dots = Row::new().spacing(4).align_y(Center);
        for rgb in recents {
            let c = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
            let hex = format_hex(rgb);
            let dot = container(space().width(16).height(16)).style(move |theme: &Theme| {
                container::Style::default().background(c).border(
                    iced::border::rounded(8).width(1.0).color(
                        if theme.extended_palette().is_dark {
                            Color::WHITE.scale_alpha(0.22)
                        } else {
                            Color::BLACK.scale_alpha(0.12)
                        },
                    ),
                )
            });
            dots = dots.push(bar::hover(
                button(container(dot).center(22))
                    .width(22)
                    .height(22)
                    .padding(0)
                    .on_press(wrap(Action::RecentPicked(rgb)))
                    .style(|theme, status| bar::choice_style(theme, status, false)),
                hex,
            ));
        }
        body = body.push(
            Column::new()
                .spacing(6)
                .push(
                    text(crate::fl!("color-picker-recent"))
                        .size(11)
                        .style(|theme| text::Style {
                            color: Some(bar::paper_hint(theme)),
                        }),
                )
                .push(dots),
        );
    }

    if allow_replace {
        let footer_btn = |label: String, size: f32, height: f32, accent: bool, msg: M| {
            button(
                container(text(label).size(size))
                    .height(height)
                    .align_y(Center),
            )
            .padding([0, 6])
            .on_press(msg)
            .style(move |theme, status| {
                let mut s = bar::menu_row_style(theme, status, false);
                if accent {
                    s.text_color = bar::accent(theme);
                }
                s
            })
        };
        if state.replace_mode {
            let mut footer = Column::new().spacing(6).push(
                text(crate::fl!("color-picker-replace-hint"))
                    .size(11.5)
                    .style(|theme| text::Style {
                        color: Some(bar::paper_hint(theme)),
                    }),
            );
            let mut row = Row::new().spacing(8).align_y(Center).push(footer_btn(
                crate::fl!("common-cancel"),
                12.0,
                24.0,
                false,
                wrap(Action::ToggleReplace),
            ));
            if has_overrides {
                row = row.push(footer_btn(
                    crate::fl!("color-picker-restore"),
                    12.0,
                    24.0,
                    true,
                    wrap(Action::RestoreDefaults),
                ));
            }
            footer = footer.push(row);
            body = body.push(footer);
        } else {
            body = body.push(footer_btn(
                crate::fl!("color-picker-replace"),
                12.5,
                26.0,
                true,
                wrap(Action::ToggleReplace),
            ));
        }
    }

    container(body).width(WIDTH).padding([4, 0]).into()
}

struct EyedropperGlyph;

impl<M> canvas::Program<M> for EyedropperGlyph {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let ink = bar::ink(theme);
        let stroke = Stroke::default()
            .with_width(1.35)
            .with_color(ink)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round);
        // Clean diagonal pipette silhouette (tip bottom-left, bulb top-right).
        let body = Path::new(|p| {
            p.move_to(Point::new(2.5, 13.5));
            p.line_to(Point::new(4.2, 10.2));
            p.line_to(Point::new(9.6, 4.8));
            p.line_to(Point::new(11.2, 6.4));
            p.line_to(Point::new(5.8, 11.8));
            p.close();
        });
        frame.stroke(&body, stroke);
        // Collar + bulb
        frame.stroke(
            &Path::line(Point::new(8.2, 3.4), Point::new(12.6, 7.8)),
            stroke.with_width(1.5),
        );
        frame.fill(&Path::circle(Point::new(12.2, 3.8), 2.3), ink);
        vec![frame.into_geometry()]
    }
}

/// How far each knob's middle stays inside its track.
const SQUARE_INSET: f32 = 7.0;
const HUE_INSET: f32 = 9.0;
const MOST_HUE: f32 = 359.5;

fn knob_at(value: f32, length: f32, inset: f32) -> f32 {
    inset + value.clamp(0.0, 1.0) * (length - 2.0 * inset)
}

fn value_at(at: f32, length: f32, inset: f32) -> f32 {
    ((at - inset) / (length - 2.0 * inset).max(1.0)).clamp(0.0, 1.0)
}

/// Follows a drag of the knob drawn at `knob`, telling `pick` where in the
/// track its middle goes. A press on the knob holds it where it was taken,
/// so a click there leaves its value.
fn drag_canvas<M>(
    held: &mut Option<iced::Vector>,
    event: &Event,
    bounds: Rectangle,
    cursor: mouse::Cursor,
    (knob, radius): (Point, f32),
    pick: impl FnOnce(Point, bool) -> M,
) -> Option<canvas::Action<M>> {
    let moved = |held: iced::Vector| {
        let at = cursor.position()? - iced::Vector::new(bounds.x, bounds.y);
        Some(at + held)
    };
    let (at, commit) = match (event, *held) {
        (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), _) => {
            let at = cursor.position_in(bounds)?;
            let from = if at.distance(knob) <= radius {
                knob - at
            } else {
                iced::Vector::ZERO
            };
            *held = Some(from);
            (at + from, false)
        }
        (Event::Mouse(mouse::Event::CursorMoved { .. }), Some(held)) => (moved(held)?, false),
        (Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), Some(from)) => {
            *held = None;
            (moved(from).unwrap_or(knob), true)
        }
        // The release goes to the window that took over.
        (Event::Window(iced::window::Event::Unfocused), Some(_)) => {
            *held = None;
            (knob, true)
        }
        _ => return None,
    };
    Some(canvas::Action::publish(pick(at, commit)).and_capture())
}

struct SatValSquare<F> {
    hue: f32,
    sat: f32,
    val: f32,
    wrap: F,
}

impl<F> SatValSquare<F> {
    fn knob(&self, size: Size) -> Point {
        Point::new(
            knob_at(self.sat, size.width, SQUARE_INSET),
            knob_at(1.0 - self.val, size.height, SQUARE_INSET),
        )
    }
}

impl<M, F: Fn(Action) -> M> canvas::Program<M> for SatValSquare<F> {
    type State = Option<iced::Vector>;

    fn update(
        &self,
        held: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let knob = (self.knob(bounds.size()), SQUARE_INSET);
        drag_canvas(held, event, bounds, cursor, knob, |at, commit| {
            let sat = value_at(at.x, bounds.width, SQUARE_INSET);
            let val = 1.0 - value_at(at.y, bounds.height, SQUARE_INSET);
            (self.wrap)(Action::SatVal { sat, val, commit })
        })
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let rect = Path::rounded_rectangle(Point::ORIGIN, bounds.size(), 8.0.into());
        let [hr, hg, hb] = hsv_to_rgb(self.hue, 1.0, 1.0);
        let pure_hue = Color::from_rgb8(hr, hg, hb);
        let sat_grad = canvas::gradient::Linear::new(
            Point::new(SQUARE_INSET, 0.0),
            Point::new(bounds.width - SQUARE_INSET, 0.0),
        )
        .add_stop(0.0, Color::WHITE)
        .add_stop(1.0, pure_hue);
        let val_grad = canvas::gradient::Linear::new(
            Point::new(0.0, SQUARE_INSET),
            Point::new(0.0, bounds.height - SQUARE_INSET),
        )
        .add_stop(0.0, Color::TRANSPARENT)
        .add_stop(1.0, Color::BLACK);
        frame.fill(&rect, sat_grad);
        frame.fill(&rect, val_grad);
        frame.stroke(
            &rect,
            Stroke::default()
                .with_width(1.0)
                .with_color(bar::hairline(theme)),
        );
        let thumb = self.knob(bounds.size());
        frame.stroke(
            &Path::circle(thumb, SQUARE_INSET),
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::BLACK.scale_alpha(0.30)),
        );
        frame.stroke(
            &Path::circle(thumb, 5.5),
            Stroke::default().with_width(2.0).with_color(Color::WHITE),
        );
        vec![frame.into_geometry()]
    }
}

struct HueBar<F> {
    hue: f32,
    wrap: F,
}

impl<F> HueBar<F> {
    fn knob(&self, size: Size) -> Point {
        let x = knob_at(self.hue / MOST_HUE, size.width, HUE_INSET);
        Point::new(x, size.height / 2.0)
    }
}

impl<M, F: Fn(Action) -> M> canvas::Program<M> for HueBar<F> {
    type State = Option<iced::Vector>;

    fn update(
        &self,
        held: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let knob = (self.knob(bounds.size()), HUE_INSET);
        drag_canvas(held, event, bounds, cursor, knob, |at, commit| {
            let hue = value_at(at.x, bounds.width, HUE_INSET) * MOST_HUE;
            (self.wrap)(Action::Hue { hue, commit })
        })
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let bar_y = (bounds.height - HUE_H) / 2.0;
        let track = Path::rounded_rectangle(
            Point::new(0.0, bar_y),
            Size::new(bounds.width, HUE_H),
            (HUE_H / 2.0).into(),
        );
        let grad = canvas::gradient::Linear::new(
            Point::new(HUE_INSET, bar_y),
            Point::new(bounds.width - HUE_INSET, bar_y),
        )
        .add_stop(0.0, Color::from_rgb8(255, 0, 0))
        .add_stop(1.0 / 6.0, Color::from_rgb8(255, 255, 0))
        .add_stop(2.0 / 6.0, Color::from_rgb8(0, 255, 0))
        .add_stop(3.0 / 6.0, Color::from_rgb8(0, 255, 255))
        .add_stop(4.0 / 6.0, Color::from_rgb8(0, 0, 255))
        .add_stop(5.0 / 6.0, Color::from_rgb8(255, 0, 255))
        .add_stop(1.0, Color::from_rgb8(255, 0, 0));
        frame.fill(&track, grad);
        let thumb = self.knob(bounds.size());
        frame.fill(&Path::circle(thumb, 8.5), Color::WHITE);
        frame.stroke(
            &Path::circle(thumb, 8.5),
            Stroke::default()
                .with_width(1.0)
                .with_color(Color::BLACK.scale_alpha(0.20)),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_on_a_knob_leaves_its_color() {
        use canvas::Program;
        let bounds = Rectangle::new(Point::new(40., 60.), Size::new(200., 150.));
        let press = |button| Event::Mouse(mouse::Event::ButtonPressed(button));
        let left = mouse::Button::Left;
        for value in [0.0, 0.3, 1.0] {
            let hue = value * MOST_HUE;
            let bar = HueBar { hue, wrap: |a| a };
            let square = SatValSquare {
                hue,
                sat: value,
                val: value,
                wrap: |a| a,
            };
            let near = iced::Vector::new(bounds.x + 4., bounds.y - 3.);
            let on_bar = mouse::Cursor::Available(bar.knob(bounds.size()) + near);
            let on_square = mouse::Cursor::Available(square.knob(bounds.size()) + near);
            let mut held = None;
            for event in [
                press(left),
                Event::Mouse(mouse::Event::ButtonReleased(left)),
                press(left),
                Event::Window(iced::window::Event::Unfocused),
            ] {
                let action = bar.update(&mut held, &event, bounds, on_bar).unwrap();
                let Some(Action::Hue { hue: now, .. }) = action.into_inner().0 else {
                    panic!("no hue")
                };
                assert!((now - hue).abs() < 0.1, "{now} for {hue}");
                let mut grip = held;
                let _ = square.update(&mut grip, &event, bounds, on_square);
            }
            assert_eq!(held, None);
            let action = square.update(&mut held, &press(left), bounds, on_square);
            let Some(Action::SatVal { sat, val, .. }) = action.unwrap().into_inner().0 else {
                panic!("no color")
            };
            assert!((sat - value).abs() < 0.001 && (val - value).abs() < 0.001);
        }
    }

    #[test]
    fn hex_and_hsv_round_trip_cleanly() {
        assert_eq!(parse_hex("#B8573B"), Some([0xB8, 0x57, 0x3B]));
        assert_eq!(parse_hex("b8573b"), Some([0xB8, 0x57, 0x3B]));
        assert_eq!(parse_hex("#F80"), Some([0xFF, 0x88, 0x00]));
        assert_eq!(parse_hex("not-hex"), None);
        let orig = [0xEE, 0x6A, 0x4D];
        let (h, s, v) = rgb_to_hsv(orig);
        let back = hsv_to_rgb(h, s, v);
        for i in 0..3 {
            assert!(orig[i].abs_diff(back[i]) <= 1, "{orig:?} vs {back:?}");
        }
    }
}
