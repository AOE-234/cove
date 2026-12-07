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

pub const POPOVER_WIDTH: f32 = 264.0;
const SQUARE_W: f32 = 240.0;
const SQUARE_H: f32 = 150.0;
const HUE_W: f32 = 240.0;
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

    pub fn apply(&mut self, action: Action) -> Outcome {
        match action {
            Action::SatVal { sat, val, commit } => {
                self.sat = sat.clamp(0.0, 1.0);
                self.val = val.clamp(0.0, 1.0);
                let rgb = self.rgb();
                self.hex_draft = format_hex(rgb);
                self.hex_invalid = false;
                if commit {
                    Outcome::Commit(rgb)
                } else {
                    Outcome::Preview(rgb)
                }
            }
            Action::Hue { hue, commit } => {
                self.hue = hue.rem_euclid(360.0);
                let rgb = self.rgb();
                self.hex_draft = format_hex(rgb);
                self.hex_invalid = false;
                if commit {
                    Outcome::Commit(rgb)
                } else {
                    Outcome::Preview(rgb)
                }
            }
            Action::HexChanged(draft) => {
                self.hex_draft = draft.clone();
                if let Some(rgb) = parse_hex(&draft) {
                    self.hex_invalid = false;
                    let (h, s, v) = rgb_to_hsv(rgb);
                    if s > 0.001 {
                        self.hue = h;
                    }
                    self.sat = s;
                    self.val = v;
                    Outcome::Preview(rgb)
                } else {
                    self.hex_invalid = !draft.trim().is_empty();
                    Outcome::None
                }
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
    .width(SQUARE_W)
    .height(SQUARE_H);

    let hue_slider = iced::widget::canvas(HueBar {
        hue: state.hue,
        wrap,
    })
    .width(HUE_W)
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
        .width(114)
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

    let mut controls = Row::new().spacing(8).align_y(Center);
    #[cfg(target_os = "macos")]
    {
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
        controls = controls.push(dropper);
    }
    controls = controls.push(preview).push(hex_input);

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
        if state.replace_mode {
            let mut footer = Column::new().spacing(6).push(
                text(crate::fl!("color-picker-replace-hint"))
                    .size(11.5)
                    .style(|theme| text::Style {
                        color: Some(bar::paper_hint(theme)),
                    }),
            );
            let mut row = Row::new().spacing(8).align_y(Center);
            row = row.push(
                button(
                    container(text(crate::fl!("common-cancel")).size(12))
                        .height(24)
                        .align_y(Center),
                )
                .padding([0, 6])
                .on_press(wrap(Action::ToggleReplace))
                .style(|theme, status| bar::menu_row_style(theme, status, false)),
            );
            if has_overrides {
                row = row.push(
                    button(
                        container(text(crate::fl!("color-picker-restore")).size(12))
                            .height(24)
                            .align_y(Center),
                    )
                    .padding([0, 6])
                    .on_press(wrap(Action::RestoreDefaults))
                    .style(|theme, status| {
                        let mut s = bar::menu_row_style(theme, status, false);
                        s.text_color = bar::accent(theme);
                        s
                    }),
                );
            }
            footer = footer.push(row);
            body = body.push(footer);
        } else {
            body = body.push(
                button(
                    container(text(crate::fl!("color-picker-replace")).size(12.5))
                        .height(26)
                        .align_y(Center),
                )
                .padding([0, 6])
                .on_press(wrap(Action::ToggleReplace))
                .style(|theme, status| {
                    let mut s = bar::menu_row_style(theme, status, false);
                    s.text_color = bar::accent(theme);
                    s
                }),
            );
        }
    }

    container(body)
        .width(POPOVER_WIDTH)
        .padding(12)
        .style(|theme: &Theme| {
            let s = crate::ui::Scheme::of(theme);
            container::Style {
                background: Some(s.surface_container_low.into()),
                border: iced::Border {
                    color: s.outline_variant,
                    width: 1.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            }
        })
        .into()
}

#[cfg(target_os = "macos")]
struct EyedropperGlyph;

#[cfg(target_os = "macos")]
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

struct SatValSquare<F> {
    hue: f32,
    sat: f32,
    val: f32,
    wrap: F,
}

impl<M, F: Fn(Action) -> M> canvas::Program<M> for SatValSquare<F> {
    type State = bool;

    fn update(
        &self,
        dragging: &mut bool,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let pick = |pos: Point, commit: bool| {
            let sat = ((pos.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            let val = (1.0 - (pos.y - bounds.y) / bounds.height.max(1.0)).clamp(0.0, 1.0);
            canvas::Action::publish((self.wrap)(Action::SatVal { sat, val, commit })).and_capture()
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                *dragging = true;
                Some(pick(Point::new(bounds.x + pos.x, bounds.y + pos.y), false))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *dragging => {
                let pos = cursor.position()?;
                Some(pick(pos, false))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *dragging => {
                *dragging = false;
                let pos = cursor.position().unwrap_or(Point::new(
                    bounds.x + self.sat * bounds.width,
                    bounds.y + (1.0 - self.val) * bounds.height,
                ));
                Some(pick(pos, true))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &bool,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let rect = Path::rounded_rectangle(Point::ORIGIN, bounds.size(), 8.0.into());
        let [hr, hg, hb] = hsv_to_rgb(self.hue, 1.0, 1.0);
        let pure_hue = Color::from_rgb8(hr, hg, hb);
        let sat_grad = canvas::gradient::Linear::new(Point::ORIGIN, Point::new(bounds.width, 0.0))
            .add_stop(0.0, Color::WHITE)
            .add_stop(1.0, pure_hue);
        let val_grad = canvas::gradient::Linear::new(Point::ORIGIN, Point::new(0.0, bounds.height))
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
        let thumb = Point::new(
            (self.sat * bounds.width).clamp(7.0, bounds.width - 7.0),
            ((1.0 - self.val) * bounds.height).clamp(7.0, bounds.height - 7.0),
        );
        frame.stroke(
            &Path::circle(thumb, 7.0),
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

impl<M, F: Fn(Action) -> M> canvas::Program<M> for HueBar<F> {
    type State = bool;

    fn update(
        &self,
        dragging: &mut bool,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<M>> {
        let pick = |x: f32, commit: bool| {
            let t = ((x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
            canvas::Action::publish((self.wrap)(Action::Hue {
                hue: t * 359.5,
                commit,
            }))
            .and_capture()
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                *dragging = true;
                Some(pick(bounds.x + pos.x, false))
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *dragging => {
                let pos = cursor.position()?;
                Some(pick(pos.x, false))
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *dragging => {
                *dragging = false;
                let x = cursor
                    .position()
                    .map_or(bounds.x + (self.hue / 360.0) * bounds.width, |p| p.x);
                Some(pick(x, true))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &bool,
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
        let grad =
            canvas::gradient::Linear::new(Point::new(0.0, bar_y), Point::new(bounds.width, bar_y))
                .add_stop(0.0, Color::from_rgb8(255, 0, 0))
                .add_stop(1.0 / 6.0, Color::from_rgb8(255, 255, 0))
                .add_stop(2.0 / 6.0, Color::from_rgb8(0, 255, 0))
                .add_stop(3.0 / 6.0, Color::from_rgb8(0, 255, 255))
                .add_stop(4.0 / 6.0, Color::from_rgb8(0, 0, 255))
                .add_stop(5.0 / 6.0, Color::from_rgb8(255, 0, 255))
                .add_stop(1.0, Color::from_rgb8(255, 0, 0));
        frame.fill(&track, grad);
        let thumb_x = ((self.hue / 360.0) * bounds.width).clamp(9.0, bounds.width - 9.0);
        let thumb = Point::new(thumb_x, bounds.height / 2.0);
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
