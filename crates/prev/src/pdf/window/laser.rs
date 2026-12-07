//! Reading-side Notability-style laser pointer overlay.
//!
//! Ephemeral pointing only: lives completely outside `PdfViewer::edit`, never
//! opens Markup, never creates annotations, never touches Undo history, and
//! never modifies or dirties the document on disk.
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::widget::{Row, button, container, mouse_area, space, stack, text};
use iced::{
    Alignment, Center, Color, Element, Fill, Point, Rectangle, Renderer, Shadow, Theme, Vector,
    mouse,
};

use super::{Message, PdfWindow};
use crate::ui::reading as bar;
use crate::ui::{self, Icon, Scheme};

/// Seven luminous Notability-inspired colors readable over white paper and dark themes.
pub const PRESETS: [([u8; 3], &str); 7] = [
    ([0xFF, 0x45, 0x3A], "Red"),
    ([0xFF, 0x9F, 0x0A], "Orange"),
    ([0xFF, 0xD6, 0x0A], "Yellow"),
    ([0x30, 0xD1, 0x58], "Green"),
    ([0x0A, 0x84, 0xFF], "Blue"),
    ([0xBF, 0x5A, 0xF2], "Purple"),
    ([0xFF, 0x37, 0x5F], "Pink"),
];

pub const DEFAULT_COLOR: [u8; 3] = PRESETS[0].0;
pub const TRAIL_LIFETIME: Duration = Duration::from_millis(850);
const MAX_TRAIL_POINTS: usize = 512;
const MIN_STEP: f32 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Toggle,
    SetActive(bool),
    SetColor([u8; 3]),
    SetTail(bool),
    Press(Point),
    Move(Point),
    Release,
    Leave,
}

#[derive(Debug, Clone)]
pub struct LaserState {
    pub active: bool,
    pub color: [u8; 3],
    pub tail: bool,
    pub cursor: Option<Point>,
    pub dragging: bool,
    pub trail: Vec<(Point, Instant)>,
    /// Optional fixed timestamp used only for deterministic screenshot renders.
    frozen_now: Option<Instant>,
}

impl Default for LaserState {
    fn default() -> Self {
        Self {
            active: false,
            color: DEFAULT_COLOR,
            tail: true,
            cursor: None,
            dragging: false,
            trail: Vec::new(),
            frozen_now: None,
        }
    }
}

impl LaserState {
    /// Only request display-refresh frames while an active trail is still fading.
    /// Zero idle CPU/GPU cost when not dragging or once the tail finishes fading.
    pub fn wants_frames(&self) -> bool {
        self.active && !self.trail.is_empty() && self.frozen_now.is_none()
    }

    pub fn prune(&mut self, now: Instant) {
        if self.frozen_now.is_some() {
            return;
        }
        self.trail
            .retain(|(_, ts)| now.saturating_duration_since(*ts) < TRAIL_LIFETIME);
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.dragging = false;
        self.cursor = None;
        self.trail.clear();
        self.frozen_now = None;
    }

    pub fn clear_trail(&mut self) {
        self.dragging = false;
        self.trail.clear();
        self.frozen_now = None;
    }

    pub fn push_point(&mut self, pos: Point, now: Instant) {
        if !self.tail {
            return;
        }
        self.frozen_now = None;
        if let Some((last, _)) = self.trail.last()
            && last.distance(pos) < MIN_STEP
        {
            return;
        }
        self.trail.push((pos, now));
        if self.trail.len() > MAX_TRAIL_POINTS {
            let extra = self.trail.len() - MAX_TRAIL_POINTS;
            self.trail.drain(0..extra);
        }
    }

    /// Sets a realistic tapered curve for deterministic screenshot captures and tests.
    pub fn set_demo_trail(&mut self, points: Vec<Point>) {
        self.active = true;
        self.tail = true;
        self.dragging = false;
        self.trail.clear();
        let now = Instant::now();
        self.frozen_now = Some(now);
        let count = points.len();
        if count == 0 {
            self.cursor = None;
            return;
        }
        for (i, pt) in points.into_iter().enumerate() {
            let frac = if count <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (count - 1) as f32)
            };
            let age_ms = (frac * 620.0).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            self.trail.push((pt, ts));
        }
        self.cursor = self.trail.last().map(|(p, _)| *p);
    }

    fn effective_now(&self) -> Instant {
        self.frozen_now.unwrap_or_else(Instant::now)
    }
}

fn core_color(rgb: [u8; 3]) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

fn hot_center(core: Color) -> Color {
    Color::from_rgb(
        core.r + (1.0 - core.r) * 0.65,
        core.g + (1.0 - core.g) * 0.65,
        core.b + (1.0 - core.b) * 0.65,
    )
}

struct LaserCanvas<'a> {
    state: &'a LaserState,
}

impl canvas::Program<Message> for LaserCanvas<'_> {
    type State = ();

    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::Event::Mouse;
        let origin = Vector::new(bounds.x, bounds.y);
        match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = cursor.position_in(bounds)?;
                Some(canvas::Action::publish(Message::Laser(Event::Press(pos))).and_capture())
            }
            Mouse(mouse::Event::CursorMoved { position }) => {
                if bounds.contains(*position) {
                    let pos = *position - origin;
                    // Publish without capturing so floating controls & scroll stay responsive.
                    Some(canvas::Action::publish(Message::Laser(Event::Move(pos))))
                } else if self.state.cursor.is_some() || self.state.dragging {
                    Some(canvas::Action::publish(Message::Laser(Event::Leave)))
                } else {
                    None
                }
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if self.state.dragging => {
                Some(canvas::Action::publish(Message::Laser(Event::Release)).and_capture())
            }
            Mouse(mouse::Event::CursorLeft)
                if self.state.cursor.is_some() || self.state.dragging =>
            {
                Some(canvas::Action::publish(Message::Laser(Event::Leave)))
            }
            // WheelScrolled and other events return None so scrolling/zooming works uninterrupted.
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let core = core_color(self.state.color);
        let hot = hot_center(core);
        let now = self.state.effective_now();
        let lifetime = TRAIL_LIFETIME.as_secs_f32();

        // 1. Seamless tapered luminous ribbon (4 screen-space layers, Chaikin-smoothed,
        //    shared-edge mitered quads so translucent halos never double-blend at joints).
        if self.state.tail && self.state.trail.len() >= 2 {
            let mut raw: Vec<(Point, f32)> = self
                .state
                .trail
                .iter()
                .filter_map(|&(pt, ts)| {
                    let age = now.saturating_duration_since(ts).as_secs_f32();
                    let life = (1.0 - age / lifetime).clamp(0.0, 1.0);
                    (life > 0.005).then_some((pt, life))
                })
                .collect();
            if raw.len() >= 2 {
                // One Chaikin subdivision pass for buttery curves without losing endpoints.
                if raw.len() >= 3 {
                    let mut smooth = Vec::with_capacity(raw.len() * 2);
                    smooth.push(raw[0]);
                    for win in raw.windows(2) {
                        let (a, la) = win[0];
                        let (b, lb) = win[1];
                        smooth.push((
                            Point::new(0.75 * a.x + 0.25 * b.x, 0.75 * a.y + 0.25 * b.y),
                            0.75 * la + 0.25 * lb,
                        ));
                        smooth.push((
                            Point::new(0.25 * a.x + 0.75 * b.x, 0.25 * a.y + 0.75 * b.y),
                            0.25 * la + 0.75 * lb,
                        ));
                    }
                    smooth.push(*raw.last().unwrap());
                    raw = smooth;
                }
                let n = raw.len();
                let mut normals = vec![Vector::new(0.0, 1.0); n];
                for i in 0..n {
                    let prev = raw[i.saturating_sub(1)].0;
                    let next = raw[(i + 1).min(n - 1)].0;
                    let dx = next.x - prev.x;
                    let dy = next.y - prev.y;
                    let len = (dx * dx + dy * dy).sqrt();
                    if len > 1e-4 {
                        normals[i] = Vector::new(-dy / len, dx / len);
                    } else if i > 0 {
                        normals[i] = normals[i - 1];
                    }
                }
                for (color, base_alpha, base_width) in [
                    (core, 0.16_f32, 20.0_f32),
                    (core, 0.32_f32, 11.0_f32),
                    (core, 1.00_f32, 4.0_f32),
                    (hot, 0.95_f32, 1.6_f32),
                ] {
                    for i in 0..(n - 1) {
                        let (p0, l0) = raw[i];
                        let (p1, l1) = raw[i + 1];
                        let life_mid = 0.5 * (l0 + l1);
                        let alpha = base_alpha * life_mid.powf(1.5);
                        if alpha <= 0.002 {
                            continue;
                        }
                        let r0 = 0.5 * base_width * (0.28 + 0.72 * l0);
                        let r1 = 0.5 * base_width * (0.28 + 0.72 * l1);
                        let n0 = normals[i];
                        let n1 = normals[i + 1];
                        let quad = Path::new(|path| {
                            path.move_to(Point::new(p0.x + n0.x * r0, p0.y + n0.y * r0));
                            path.line_to(Point::new(p1.x + n1.x * r1, p1.y + n1.y * r1));
                            path.line_to(Point::new(p1.x - n1.x * r1, p1.y - n1.y * r1));
                            path.line_to(Point::new(p0.x - n0.x * r0, p0.y - n0.y * r0));
                            path.close();
                        });
                        frame.fill(&quad, color.scale_alpha(alpha));
                    }
                }
            }
        }

        // 2. Luminous 4-layer laser dot at pointer position.
        if let Some(pos) = self.state.cursor {
            for (color, a, radius) in [
                (core, 0.16, 18.0),
                (core, 0.32, 11.0),
                (core, 1.00, 5.0),
                (hot, 0.95, 2.0),
            ] {
                frame.fill(&Path::circle(pos, radius), color.scale_alpha(a));
            }
        }

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _: &(),
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        // Return `None` so Iced's `Stack` does not levitate the cursor over
        // the PDF scrollable underneath (keeping wheel scrolling and pinch-zoom
        // native). `PageCanvas` hides the OS cursor while laser is active.
        mouse::Interaction::None
    }
}

fn srgb_luminance(c: Color) -> f64 {
    let lin = |x: f32| {
        let x = f64::from(x.clamp(0.0, 1.0));
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn contrast_ratio(a: Color, b: Color) -> f64 {
    let la = srgb_luminance(a);
    let lb = srgb_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn color_dot<'a>(rgb: [u8; 3], name: &'static str, selected: bool) -> Element<'a, Message> {
    let color = core_color(rgb);
    let dot = container(space())
        .width(14.0)
        .height(14.0)
        .style(move |theme: &Theme| {
            let dark = theme.extended_palette().is_dark;
            let bg = bar::menu_fill(theme);
            let low_contrast = contrast_ratio(color, bg) < 3.2;
            let (width, ring) = if low_contrast {
                (
                    1.25,
                    if dark {
                        Color::WHITE.scale_alpha(0.58)
                    } else {
                        Color::BLACK.scale_alpha(0.58)
                    },
                )
            } else if dark {
                (1.0, Color::WHITE.scale_alpha(0.24))
            } else {
                (1.0, Color::BLACK.scale_alpha(0.20))
            };
            container::Style::default()
                .background(color)
                .border(iced::border::rounded(7.0).width(width).color(ring))
        });
    let btn = button(container(dot).center(22.0))
        .width(22.0)
        .height(22.0)
        .padding(0)
        .on_press(Message::Laser(Event::SetColor(rgb)))
        .style(move |theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Color::TRANSPARENT.into()),
                border: iced::border::rounded(11.0)
                    .width(if selected {
                        2.0
                    } else if hovered {
                        1.25
                    } else {
                        0.0
                    })
                    .color(if selected {
                        bar::title(theme)
                    } else {
                        bar::ink(theme).scale_alpha(0.4)
                    }),
                ..Default::default()
            }
        });
    bar::hover(btn, name.to_owned())
}

fn tail_segment<'a>(
    label: String,
    tip: String,
    selected: bool,
    tail: bool,
) -> Element<'a, Message> {
    let btn = button(
        container(text(label).size(11.5).font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        }))
        .height(22.0)
        .padding([0, 8])
        .align_y(Center),
    )
    .height(22.0)
    .padding(0)
    .on_press(Message::Laser(Event::SetTail(tail)))
    .style(move |theme, status| bar::segment_style(theme, status, selected));
    bar::hover(btn, tip)
}

fn controls_row<'a>(state: &'a LaserState) -> Element<'a, Message> {
    let lead = bar::hover(
        container(bar::sf_symbol(
            "laser.burst",
            Icon::Circle,
            13.5,
            18,
            false,
            bar::SymbolTint::Active,
        ))
        .center(22.0),
        crate::fl!("laser-hint"),
    );

    let mut dots = Row::new().spacing(2).align_y(Center);
    for (rgb, name) in PRESETS {
        dots = dots.push(color_dot(rgb, name, state.color == rgb));
    }

    let divider = || {
        container(space())
            .width(1.0)
            .height(16.0)
            .style(|theme| container::Style::default().background(bar::hairline(theme)))
    };

    let mode_well = container(
        Row::new()
            .spacing(2)
            .align_y(Center)
            .push(tail_segment(
                crate::fl!("laser-trail"),
                crate::fl!("laser-trail-hint"),
                state.tail,
                true,
            ))
            .push(tail_segment(
                crate::fl!("laser-dot"),
                crate::fl!("laser-dot-hint"),
                !state.tail,
                false,
            )),
    )
    .padding(2)
    .style(|theme| {
        container::Style::default()
            .background(bar::field(theme))
            .border(
                iced::border::rounded(8.0)
                    .width(1.0)
                    .color(bar::hairline(theme)),
            )
    });

    let close = bar::hover(
        button(
            container(bar::sf_symbol(
                "xmark",
                Icon::Close,
                11.0,
                16,
                true,
                bar::SymbolTint::Ink,
            ))
            .center(24.0),
        )
        .width(24.0)
        .height(24.0)
        .padding(0)
        .on_press(Message::Laser(Event::SetActive(false)))
        .style(|theme, status| {
            let s = Scheme::of(theme);
            let bg = match status {
                button::Status::Pressed => s.pressed,
                button::Status::Hovered => s.hover,
                _ => Color::TRANSPARENT,
            };
            button::Style {
                background: Some(bg.into()),
                border: iced::border::rounded(12.0),
                ..Default::default()
            }
        }),
        crate::fl!("laser-close"),
    );

    Row::new()
        .spacing(8)
        .align_y(Center)
        .push(lead)
        .push(dots)
        .push(divider())
        .push(mode_well)
        .push(divider())
        .push(close)
        .into()
}

fn pill_view<'a>(state: &'a LaserState) -> Element<'a, Message> {
    let pill = container(controls_row(state))
        .padding(iced::Padding {
            top: 5.0,
            right: 8.0,
            bottom: 5.0,
            left: 8.0,
        })
        .style(|theme| {
            let dark = theme.extended_palette().is_dark;
            container::Style {
                background: Some(bar::menu_fill(theme).into()),
                border: iced::border::rounded(18.0)
                    .width(1.0)
                    .color(bar::hairline(theme)),
                shadow: Shadow {
                    color: Color::BLACK.scale_alpha(if dark { 0.42 } else { 0.16 }),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 16.0,
                },
                ..Default::default()
            }
        });

    // Entering the pill restores the normal system cursor by clearing the canvas laser cursor.
    let interactive_pill = mouse_area(pill).on_enter(Message::Laser(Event::Leave));

    // In slideshow mode, dock cleanly at bottom-center over the black presentation backdrop.
    container(interactive_pill)
        .width(Fill)
        .height(Fill)
        .padding(iced::Padding {
            top: 0.0,
            right: 12.0,
            bottom: 14.0,
            left: 12.0,
        })
        .align_x(Alignment::Center)
        .align_y(Alignment::End)
        .into()
}

impl PdfWindow {
    /// Slim 38 pt reading-side Laser control strip docked cleanly below the reading bar
    /// so active laser controls NEVER cover any PDF page text.
    pub(in crate::pdf::window) fn laser_bar_strip<'a>(&'a self) -> Element<'a, Message> {
        let strip = container(controls_row(&self.laser))
            .width(Fill)
            .height(38.0)
            .center_x(Fill)
            .center_y(38.0)
            .style(|theme| {
                container::Style::default()
                    .background(bar::menu_fill(theme))
                    .border(iced::Border {
                        color: bar::hairline(theme),
                        width: 0.0,
                        radius: 0.0.into(),
                    })
            });
        let rule = container(space())
            .width(Fill)
            .height(1.0)
            .style(|theme| container::Style::default().background(bar::hairline(theme)));
        mouse_area(iced::widget::column![strip, rule].width(Fill))
            .on_enter(Message::Laser(Event::Leave))
            .into()
    }

    /// Transparent laser drawing overlay over the PDF viewport (with floating pill
    /// only in slideshow mode where the top chrome is hidden).
    /// Returns an empty slot when inactive so the canvas tree never shifts.
    pub(in crate::pdf::window) fn laser_overlay<'a>(
        &'a self,
        floating_pill: bool,
    ) -> Element<'a, Message> {
        if !self.laser.active || self.image_mode {
            return space().into();
        }
        let canvas = iced::widget::canvas(LaserCanvas { state: &self.laser })
            .width(Fill)
            .height(Fill);
        if floating_pill {
            stack![canvas, pill_view(&self.laser)]
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            canvas.into()
        }
    }
}
