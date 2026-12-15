//! Reading-side laser pointer overlay (zero-tessellation GPU ribbon mesh).
//!
//! Ephemeral pointing only: lives completely outside `PdfViewer::edit`, never
//! creates annotations, never touches Undo history, and never modifies or
//! dirties the document on disk. Can be toggled cleanly even while the Markup
//! toolbar is open.
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use iced::advanced::graphics::color;
use iced::advanced::graphics::mesh::{self, Mesh, Renderer as _, SolidVertex2D};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Renderer as _};
use iced::advanced::widget::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::widget::{Column, Row, button, container, space, text};
use iced::{
    Center, Color, Element, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Transformation,
    Vector, mouse, window,
};
use prev_store::settings::{LaserSize, LaserTrailDuration};

use super::{Message, PdfWindow};
use crate::ui::reading as bar;
use crate::ui::{self, Scheme};

mod flight;
use flight::Flight;

// Laser is a presentation tool, like the stroke and its fading tail.
// The default setting for moving panels, pages and menus is off.
// System Reduce Motion still disables flight in every reader on this UI thread.
thread_local! {
    static SYSTEM_MOTION: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

pub fn set_system_motion(allowed: bool) {
    SYSTEM_MOTION.set(allowed);
}

/// Seven vivid laser colors readable over bright white paper and dark themes alike.
pub const PRESETS: [([u8; 3], &str); 7] = [
    ([0xEA, 0x33, 0x23], "Red"),
    ([0xFF, 0x8A, 0x00], "Orange"),
    ([0xFF, 0xD0, 0x00], "Yellow"),
    ([0x28, 0xCD, 0x41], "Green"),
    ([0x0A, 0x84, 0xFF], "Blue"),
    ([0xBF, 0x5A, 0xF2], "Purple"),
    ([0xFF, 0x2D, 0x55], "Pink"),
];

pub const DEFAULT_COLOR: [u8; 3] = PRESETS[0].0;
const MAX_TRAIL_POINTS: usize = 768;
const MIN_STEP: f32 = 1.25;
pub const DOT_RADIUS: f32 = 6.0;
const WAKE_LIFETIME: Duration = Duration::from_millis(160);
const WAKE_MAX_POINTS: usize = 48;
const WAKE_MIN_STEP: f32 = 0.75;
const WAKE_MAX_LENGTH: f32 = 56.0;
const WAKE_RESAMPLE_STEP: f32 = 1.0;
const WAKE_BODY_HALF_W: f32 = 6.0;
const WAKE_BODY_ALPHA: f32 = 0.48;
const WAKE_FEATHER: f32 = 1.25;
const TRAIL_CORE_HALF_W: f32 = 3.0;
const TRAIL_GLOW_HALF_W: f32 = 6.0;
const TRAIL_GLOW_GAP: f32 = 0.75;
const TRAIL_CORE_ALPHA: f32 = 1.0;
const TRAIL_GLOW_ALPHA: f32 = 0.16;
const CATMULL_CHORD_MAX: f32 = 0.5;
const CUSP_ANGLE_RAD: f32 = 100.0 * std::f32::consts::PI / 180.0;
const CUSP_CAP_SEGMENTS: usize = 10;
const LIGHT_DOT_LUMINANCE_THRESHOLD: f32 = 0.45;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Toggle,
    Button,
    CloseOptions,
    SetActive(bool),
    SetColor([u8; 3]),
    SetTail(bool),
    SetGravity(bool),
    SetDuration(LaserTrailDuration),
    SetSize(LaserSize),
    Press(Point),
    Move(Point),
    Release,
    Leave,
}

/// Oldest stroke first. A press always adds its own first point, even if it
/// lands on the end of the previous stroke.
#[derive(Debug, Clone, Default)]
struct Trail {
    strokes: VecDeque<Vec<(Point, Instant)>>,
}

impl Trail {
    fn len(&self) -> usize {
        self.strokes.iter().map(Vec::len).sum()
    }

    fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    fn clear(&mut self) {
        self.strokes.clear();
    }

    fn push(&mut self, pos: Point, now: Instant, new_stroke: bool) {
        if new_stroke || self.strokes.is_empty() {
            self.strokes.push_back(vec![(pos, now)]);
        } else if let Some(stroke) = self.strokes.back_mut() {
            if stroke.last().is_some_and(|(last, _)| last.distance(pos) < MIN_STEP) {
                return;
            }
            stroke.push((pos, now));
        }

        if self.len() > MAX_TRAIL_POINTS {
            let oldest = self.strokes.front_mut().unwrap();
            oldest.remove(0);
            if oldest.is_empty() {
                self.strokes.pop_front();
            }
        }
    }

    fn prune(&mut self, now: Instant, lifetime: Duration) {
        self.strokes.retain_mut(|stroke| {
            stroke.retain(|(_, ts)| now.saturating_duration_since(*ts) < lifetime);
            !stroke.is_empty()
        });
    }

    fn iter(&self) -> impl Iterator<Item = &[(Point, Instant)]> {
        self.strokes.iter().map(Vec::as_slice)
    }
}

#[derive(Debug, Clone)]
pub struct LaserState {
    pub active: bool,
    pub options_open: bool,
    pub color: [u8; 3],
    pub tail: bool,
    pub gravity: bool,
    pub duration: LaserTrailDuration,
    pub size: LaserSize,
    pub cursor: Option<Point>,
    pub dragging: bool,
    trail: Trail,
    /// Deterministic moving orb wake samples for screenshot captures and tests.
    demo_wake: Vec<(Point, Instant)>,
    /// Incremented whenever programmatic state resets (clear/deactivate/tail off)
    /// so widget-local `LaserOverlayState` stays in sync without message overhead.
    clear_seq: u64,
    /// Optional fixed timestamp used only for deterministic screenshot renders.
    frozen_now: Option<Instant>,
    /// From a press on a scroll bar or split control to its release (wish #151):
    /// the Laser draws nothing and `veil` shows the arrow, wherever the
    /// pointer goes. Set by the Laser layer as it sees the press.
    bar_hold: std::cell::Cell<Option<Hold>>,
}

impl Default for LaserState {
    fn default() -> Self {
        Self {
            active: false,
            options_open: false,
            color: DEFAULT_COLOR,
            tail: true,
            gravity: true,
            duration: LaserTrailDuration::default(),
            size: LaserSize::default(),
            cursor: None,
            dragging: false,
            trail: Trail::default(),
            demo_wake: Vec::new(),
            clear_seq: 0,
            frozen_now: None,
            bar_hold: std::cell::Cell::new(None),
        }
    }
}

impl LaserState {
    pub fn trail_lifetime(&self) -> Duration {
        self.duration.duration()
    }

    pub fn dot_radius(&self) -> f32 {
        self.size.dot_radius()
    }

    /// Only request app-level frames when programmatic trail entries exist.
    /// Interactive pointer trails drive their own 120 Hz frames inside
    /// `LaserOverlay::update` with zero `Prev::view()` rebuilds.
    pub fn wants_frames(&self) -> bool {
        self.active && !self.trail.is_empty() && self.frozen_now.is_none()
    }

    pub fn prune(&mut self, now: Instant) {
        if self.frozen_now.is_some() {
            return;
        }
        let lifetime = self.trail_lifetime();
        self.trail.prune(now, lifetime);
    }

    pub fn deactivate(&mut self) {
        self.active = false;
        self.bar_hold.set(None);
        self.options_open = false;
        self.dragging = false;
        self.cursor = None;
        self.trail.clear();
        self.demo_wake.clear();
        self.frozen_now = None;
        self.clear_seq = self.clear_seq.wrapping_add(1);
    }

    pub fn clear_trail(&mut self) {
        self.bar_hold.set(None);
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.frozen_now = None;
        self.clear_seq = self.clear_seq.wrapping_add(1);
    }

    pub fn trail_len(&self) -> usize {
        self.trail.len()
    }

    /// Sets a realistic tapered curve plus a frozen moving orb wake for
    /// deterministic screenshot captures and tests.
    pub fn set_demo_trail(&mut self, points: Vec<Point>) {
        self.active = true;
        self.tail = true;
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.clear_seq = self.clear_seq.wrapping_add(1);
        let now = Instant::now();
        self.frozen_now = Some(now);
        let count = points.len();
        if count == 0 {
            self.cursor = None;
            return;
        }
        let span_ms = (self.trail_lifetime().as_millis() as f32 * 0.72).max(200.0);
        let mut stroke = Vec::with_capacity(count.min(MAX_TRAIL_POINTS));
        for (i, pt) in points.iter().copied().enumerate().skip(count.saturating_sub(MAX_TRAIL_POINTS)) {
            let frac = if count <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (count - 1) as f32)
            };
            let age_ms = (frac * span_ms).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            stroke.push((pt, ts));
        }
        self.trail.strokes.push_back(stroke);
        let wake_start = count.saturating_sub(8);
        let wake_slice = &points[wake_start..];
        let wake_n = wake_slice.len();
        for (i, pt) in wake_slice.iter().copied().enumerate() {
            let frac = if wake_n <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (wake_n - 1) as f32)
            };
            let age_ms = (frac * 140.0).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            self.demo_wake.push((pt, ts));
        }
        self.cursor = points.last().copied();
    }

    /// Sets a deterministic Dot-mode laser pointer (stationary when `wake_points`
    /// is empty, or with a moving orb wake) for offscreen rendering tests.
    pub fn set_demo_dot(&mut self, pos: Point, wake_points: Vec<Point>) {
        self.active = true;
        self.tail = false;
        self.dragging = false;
        self.trail.clear();
        self.demo_wake.clear();
        self.clear_seq = self.clear_seq.wrapping_add(1);
        let now = Instant::now();
        self.frozen_now = Some(now);
        self.cursor = Some(pos);
        let wake_n = wake_points.len();
        for (i, pt) in wake_points.into_iter().enumerate() {
            let frac = if wake_n <= 1 {
                0.0
            } else {
                1.0 - (i as f32 / (wake_n - 1) as f32)
            };
            let age_ms = (frac * 140.0).round() as u64;
            let ts = now
                .checked_sub(Duration::from_millis(age_ms))
                .unwrap_or(now);
            self.demo_wake.push((pt, ts));
        }
    }

    /// Applies a `laser::Event` to `self`, returning `true` when persisted
    /// laser preferences (color, tail, gravity, duration, or size) changed.
    pub fn apply(&mut self, event: Event) -> bool {
        match event {
            Event::Toggle => {
                if self.active {
                    self.deactivate();
                } else {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                }
                false
            }
            Event::Button => {
                if self.active {
                    self.options_open = !self.options_open;
                } else {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                }
                false
            }
            Event::CloseOptions => {
                self.options_open = false;
                false
            }
            Event::SetActive(active) => {
                if active {
                    self.active = true;
                    self.options_open = false;
                    self.clear_trail();
                } else {
                    self.deactivate();
                }
                false
            }
            Event::SetColor(rgb) => {
                self.color = rgb;
                true
            }
            Event::SetGravity(enabled) => {
                self.gravity = enabled;
                true
            }
            Event::SetTail(tail) => {
                self.tail = tail;
                if !tail {
                    self.clear_trail();
                }
                true
            }
            Event::SetDuration(duration) => {
                self.duration = duration;
                true
            }
            Event::SetSize(size) => {
                self.size = size;
                true
            }
            Event::Press(pos) => {
                let now = Instant::now();
                self.cursor = Some(pos);
                self.dragging = true;
                self.frozen_now = None;
                if self.tail {
                    self.trail.push(pos, now, true);
                }
                false
            }
            Event::Move(pos) => {
                let now = Instant::now();
                self.cursor = Some(pos);
                if self.dragging && self.tail {
                    self.trail.push(pos, now, false);
                }
                self.prune(now);
                false
            }
            Event::Release => {
                self.dragging = false;
                false
            }
            Event::Leave => {
                self.cursor = None;
                self.dragging = false;
                false
            }
        }
    }

    fn effective_now(&self) -> Instant {
        self.frozen_now.unwrap_or_else(Instant::now)
    }
}

/// One resampled point along the moving translucent orb wake trailing behind
/// the solid laser dot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WakeSample {
    pub pos: Point,
    pub t: f32,
    pub soft_half_width: f32,
    pub soft_alpha: f32,
    pub body_half_width: f32,
    pub body_alpha: f32,
}

/// Evaluates centripetal Catmull-Rom (`alpha = 0.5`) between `p1` and `p2`
/// given surrounding control points `p0` and `p3`.
fn catmull_rom_centripetal(p0: Point, p1: Point, p2: Point, p3: Point, u: f32) -> Point {
    let knot = |a: Point, b: Point| a.distance(b).max(1e-4).sqrt();
    let t0 = 0.0_f32;
    let t1 = t0 + knot(p0, p1);
    let t2 = t1 + knot(p1, p2);
    let t3 = t2 + knot(p2, p3);
    let t = t1 + (t2 - t1) * u;

    let lerp_pt = |a: Point, b: Point, ta: f32, tb: f32| {
        let denom = (tb - ta).max(1e-5);
        let w = (t - ta) / denom;
        Point::new(a.x + (b.x - a.x) * w, a.y + (b.y - a.y) * w)
    };

    let a1 = lerp_pt(p0, p1, t0, t1);
    let a2 = lerp_pt(p1, p2, t1, t2);
    let a3 = lerp_pt(p2, p3, t2, t3);
    let b1 = lerp_pt(a1, a2, t0, t2);
    let b2 = lerp_pt(a2, a3, t1, t3);
    lerp_pt(b1, b2, t1, t2)
}

/// Deduplicates near-coincident points and evaluates a centripetal Catmull-Rom
/// centerline flattened to chords `<= CATMULL_CHORD_MAX` (0.5 pt).
fn flatten_catmull_rom(raw: &[(Point, f32)]) -> Vec<(Point, f32)> {
    let mut ctrl: Vec<(Point, f32)> = Vec::with_capacity(raw.len());
    for &(pt, age) in raw {
        if let Some((last, last_age)) = ctrl.last_mut()
            && last.distance(pt) < 1e-3
        {
            *last = pt;
            *last_age = age;
            continue;
        }
        ctrl.push((pt, age));
    }
    let n = ctrl.len();
    if n < 2 {
        return ctrl;
    }
    if n == 2 {
        let (p0, a0) = ctrl[0];
        let (p1, a1) = ctrl[1];
        let dist = p0.distance(p1);
        let steps = (dist / CATMULL_CHORD_MAX).ceil().clamp(1.0, 256.0) as usize;
        let mut out = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let u = s as f32 / steps as f32;
            out.push((
                Point::new(p0.x + (p1.x - p0.x) * u, p0.y + (p1.y - p0.y) * u),
                a0 + (a1 - a0) * u,
            ));
        }
        return out;
    }

    let mut out = Vec::with_capacity(n * 4);
    out.push(ctrl[0]);
    for i in 0..(n - 1) {
        let (p1, a1) = ctrl[i];
        let (p2, a2) = ctrl[i + 1];
        let p0 = if i == 0 {
            Point::new(2.0 * p1.x - p2.x, 2.0 * p1.y - p2.y)
        } else {
            ctrl[i - 1].0
        };
        let p3 = if i + 2 >= n {
            Point::new(2.0 * p2.x - p1.x, 2.0 * p2.y - p1.y)
        } else {
            ctrl[i + 2].0
        };
        let chord = p1.distance(p2);
        let steps = (chord / CATMULL_CHORD_MAX).ceil().clamp(1.0, 64.0) as usize;
        for s in 1..=steps {
            let u = s as f32 / steps as f32;
            let pt = if s == steps {
                p2
            } else {
                catmull_rom_centripetal(p0, p1, p2, p3, u)
            };
            out.push((pt, a1 + (a2 - a1) * u));
        }
    }
    out
}

/// Resamples a flattened centerline **backward from the front dot** at exact
/// arc-length interval `step`, optionally stopping at `max_length`.
/// Returns samples in tail-to-front order as `(pos, age_s, dist_from_dot)`.
fn resample_from_front(
    dense: &[(Point, f32)],
    step: f32,
    max_length: Option<f32>,
) -> Vec<(Point, f32, f32)> {
    if dense.len() < 2 || step <= 1e-4 {
        return Vec::new();
    }
    let (front_pt, front_age) = *dense.last().unwrap();
    let mut rev: Vec<(Point, f32, f32)> = Vec::new();
    rev.push((front_pt, front_age, 0.0));

    let mut acc = 0.0_f32;
    let mut next_target = step;
    let mut hit_cap = false;

    for i in (0..(dense.len() - 1)).rev() {
        let (p_hi, a_hi) = dense[i + 1];
        let (p_lo, a_lo) = dense[i];
        let seg = p_hi.distance(p_lo);
        if seg <= 1e-5 {
            continue;
        }
        let seg_end = acc + seg;
        let limit = max_length.map_or(seg_end, |m| m.min(seg_end));

        while next_target <= limit + 1e-4 {
            let u = ((next_target - acc) / seg).clamp(0.0, 1.0);
            let pt = Point::new(p_hi.x + (p_lo.x - p_hi.x) * u, p_hi.y + (p_lo.y - p_hi.y) * u);
            let age = a_hi + (a_lo - a_hi) * u;
            rev.push((pt, age, next_target));
            next_target += step;
        }

        if let Some(max_len) = max_length
            && seg_end >= max_len
        {
            if rev
                .last()
                .is_none_or(|(_, _, d)| (max_len - *d).abs() > 1e-3)
            {
                let u = ((max_len - acc) / seg).clamp(0.0, 1.0);
                let pt =
                    Point::new(p_hi.x + (p_lo.x - p_hi.x) * u, p_hi.y + (p_lo.y - p_hi.y) * u);
                let age = a_hi + (a_lo - a_hi) * u;
                rev.push((pt, age, max_len));
            }
            hit_cap = true;
            break;
        }
        acc = seg_end;
    }

    if !hit_cap {
        let (tail_pt, tail_age) = dense[0];
        if rev
            .last()
            .is_none_or(|(p, _, _)| p.distance(tail_pt) > 0.15 * step)
        {
            rev.push((tail_pt, tail_age, acc));
        }
    }

    if rev.len() < 2 {
        return Vec::new();
    }
    rev.reverse();
    rev
}

/// Computes the dot-anchored, centripetal Catmull-Rom smoothed moving orb wake
/// behind the laser dot from recent pointer samples (`<= 160 ms` old).
pub fn build_wake_ribbon(
    wake: &[(Point, Instant)],
    cursor: Option<Point>,
    now: Instant,
) -> Vec<WakeSample> {
    build_wake_ribbon_scaled(wake, cursor, now, 1.0)
}

fn build_wake_ribbon_scaled(
    wake: &[(Point, Instant)],
    cursor: Option<Point>,
    now: Instant,
    size_scale: f32,
) -> Vec<WakeSample> {
    let lifetime_s = WAKE_LIFETIME.as_secs_f32();
    let max_len = WAKE_MAX_LENGTH * size_scale.max(0.75);
    let body_base = WAKE_BODY_HALF_W * size_scale;
    let feather = WAKE_FEATHER * size_scale.sqrt();

    let mut raw: Vec<(Point, f32)> = wake
        .iter()
        .filter_map(|&(pt, ts)| {
            let age = now.saturating_duration_since(ts);
            (age < WAKE_LIFETIME).then_some((pt, age.as_secs_f32()))
        })
        .collect();
    if let Some(front) = cursor {
        match raw.last_mut() {
            Some((last_pt, last_age)) if last_pt.distance(front) < 0.25 => {
                *last_pt = front;
                *last_age = 0.0;
            }
            _ => raw.push((front, 0.0)),
        }
    }
    if raw.len() < 2 {
        return Vec::new();
    }

    let dense = flatten_catmull_rom(&raw);
    let resampled = resample_from_front(&dense, WAKE_RESAMPLE_STEP, Some(max_len));
    if resampled.len() < 2 {
        return Vec::new();
    }

    // Build samples from the dot backward, stopping once t reaches 1.0 so the
    // wake fades cleanly to alpha 0 without requiring an end cap.
    let mut rev_samples: Vec<WakeSample> = Vec::with_capacity(resampled.len());
    for &(pos, age_s, dist_from_dot) in resampled.iter().rev() {
        let t = (age_s / lifetime_s).max(dist_from_dot / max_len).clamp(0.0, 1.0);
        let fade = (1.0 - t).powf(1.6);
        let taper = 1.0 - 0.6 * t;
        let body_half_width = body_base * taper;
        rev_samples.push(WakeSample {
            pos,
            t,
            soft_half_width: body_half_width + feather,
            soft_alpha: 0.0,
            body_half_width,
            body_alpha: WAKE_BODY_ALPHA * fade,
        });
        if t >= 1.0 {
            break;
        }
    }
    if rev_samples.len() < 2 {
        return Vec::new();
    }
    rev_samples.reverse();
    rev_samples
}

/// Cross-section profile of one sample along a ribbon (`offsets` strictly ascending).
#[derive(Clone, Copy)]
struct Profile<const K: usize> {
    pos: Point,
    offsets: [f32; K],
    alphas: [f32; K],
}

fn unit_vec(dx: f32, dy: f32) -> Option<Vector> {
    let len = (dx * dx + dy * dy).sqrt();
    (len > 1e-5).then_some(Vector::new(dx / len, dy / len))
}

fn perp(v: Vector) -> Vector {
    Vector::new(-v.y, v.x)
}

/// Appends a twist-free, overlap-free ribbon strip (with curvature-clamped inner
/// offsets and 10-segment half-fan caps at cusps `|phi| > 100°`) into `buffers`.
fn append_ribbon_mesh<const K: usize>(
    samples: &[Profile<K>],
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    let n = samples.len();
    if n < 2 {
        return;
    }

    // Segment unit tangents and lengths between consecutive samples.
    let mut seg_t = Vec::with_capacity(n - 1);
    let mut seg_len = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let dx = samples[i + 1].pos.x - samples[i].pos.x;
        let dy = samples[i + 1].pos.y - samples[i].pos.y;
        let len = (dx * dx + dy * dy).sqrt();
        seg_len.push(len);
        let t = if len > 1e-5 {
            Vector::new(dx / len, dy / len)
        } else if let Some(&prev) = seg_t.last() {
            prev
        } else {
            Vector::new(1.0, 0.0)
        };
        seg_t.push(t);
    }

    // Per-sample incoming/outgoing tangents, turn angles, and cusp flags.
    let mut t_in = vec![Vector::new(1.0, 0.0); n];
    let mut t_out = vec![Vector::new(1.0, 0.0); n];
    let mut phi = vec![0.0_f32; n];
    let mut is_cusp = vec![false; n];
    for i in 0..n {
        let ti = if i == 0 { seg_t[0] } else { seg_t[i - 1] };
        let to = if i + 1 >= n { seg_t[n - 2] } else { seg_t[i] };
        t_in[i] = ti;
        t_out[i] = to;
        let cross = ti.x * to.y - ti.y * to.x;
        let dot = (ti.x * to.x + ti.y * to.y).clamp(-1.0, 1.0);
        phi[i] = cross.atan2(dot);
        if i > 0 && i + 1 < n && phi[i].abs() > CUSP_ANGLE_RAD {
            is_cusp[i] = true;
        }
    }

    // Split into contiguous non-cusp runs; emit a 10-segment half-fan cap at each cusp.
    let mut run_start = 0_usize;
    for i in 1..n {
        if is_cusp[i] || i == n - 1 {
            append_contiguous_strip(
                &samples[run_start..=i],
                &seg_t[run_start..i],
                &seg_len[run_start..i],
                rgb,
                buffers,
            );
            if is_cusp[i] {
                append_cusp_cap(&samples[i], t_in[i], t_out[i], rgb, buffers);
                run_start = i;
            }
        }
    }
}

fn append_contiguous_strip<const K: usize>(
    samples: &[Profile<K>],
    seg_t: &[Vector],
    seg_len: &[f32],
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    let n = samples.len();
    if n < 2 {
        return;
    }

    let mut normals = vec![Vector::new(0.0, 1.0); n];
    let mut phi = vec![0.0_f32; n];
    let mut rho_raw = vec![f32::INFINITY; n];

    for i in 0..n {
        let ti = if i == 0 { seg_t[0] } else { seg_t[i - 1] };
        let to = if i + 1 >= n { seg_t[n - 2] } else { seg_t[i] };
        let sum = Vector::new(ti.x + to.x, ti.y + to.y);
        let bisector = unit_vec(sum.x, sum.y).unwrap_or(to);
        normals[i] = perp(bisector);

        let cross = ti.x * to.y - ti.y * to.x;
        let dot = (ti.x * to.x + ti.y * to.y).clamp(-1.0, 1.0);
        phi[i] = cross.atan2(dot);

        let local_step = match (i > 0, i + 1 < n) {
            (true, true) => seg_len[i - 1].min(seg_len[i]),
            (true, false) => seg_len[i - 1],
            (false, true) => seg_len[i],
            (false, false) => 1.0,
        };
        rho_raw[i] = local_step / phi[i].abs().max(1e-4);
    }

    // Windowed minimum curvature radius over +/- 2 neighboring samples.
    let mut rho = vec![f32::INFINITY; n];
    for (i, radius) in rho.iter_mut().enumerate() {
        let lo = i.saturating_sub(2);
        let hi = (i + 2).min(n - 1);
        let mut r = f32::INFINITY;
        for &cand in &rho_raw[lo..=hi] {
            r = r.min(cand);
        }
        *radius = r;
    }

    // Exact per-side safe offset caps: combine Opus's 0.9 * rho inner-side
    // curvature clamp with exact segment non-inversion limits so every sub-quad
    // preserves strictly positive signed area on U-turns, zigzags, and circles.
    let mut pos_limit = vec![f32::INFINITY; n];
    let mut neg_limit = vec![f32::INFINITY; n];
    for i in 0..n {
        let cap = (0.9 * rho[i]).max(0.08);
        if phi[i] > 1e-4 {
            pos_limit[i] = pos_limit[i].min(cap);
        } else if phi[i] < -1e-4 {
            neg_limit[i] = neg_limit[i].min(cap);
        }
    }
    for i in 0..(n - 1) {
        let d = seg_len[i];
        let t = seg_t[i];
        let n0 = normals[i];
        let n1 = normals[i + 1];
        // Exact 2D triangle signed-area identities for quad (a, b, c, d):
        //   2*Area(a, c, b) = (s_{k+1} - s_k) * [d*(t x n0) + s'_{k+1}*(n1 x n0)]
        //   2*Area(a, d, c) = (s'_{k+1} - s'_k) * [d*(t x n1) + s_k*(n1 x n0)]
        // Bounding the sign-opposing side ensures strictly positive signed area
        // for EVERY sub-quad on EVERY non-cusp path (U-turns, zigzags, circles).
        let t_x_n0 = (t.x * n0.y - t.y * n0.x).max(1e-4);
        let t_x_n1 = (t.x * n1.y - t.y * n1.x).max(1e-4);
        let n1_x_n0 = n1.x * n0.y - n1.y * n0.x;
        if n1_x_n0 < -1e-5 {
            let denom = -n1_x_n0;
            pos_limit[i + 1] = pos_limit[i + 1].min((0.85 * d * t_x_n0 / denom).max(1e-3));
            pos_limit[i] = pos_limit[i].min((0.85 * d * t_x_n1 / denom).max(1e-3));
        } else if n1_x_n0 > 1e-5 {
            let denom = n1_x_n0;
            neg_limit[i + 1] = neg_limit[i + 1].min((0.85 * d * t_x_n0 / denom).max(1e-3));
            neg_limit[i] = neg_limit[i].min((0.85 * d * t_x_n1 / denom).max(1e-3));
        }
    }

    let base_vertex = buffers.vertices.len() as u32;
    for i in 0..n {
        let sample = &samples[i];
        let norm = normals[i];
        let max_pos = sample
            .offsets
            .iter()
            .copied()
            .filter(|&o| o > 0.0)
            .fold(0.0_f32, f32::max);
        let max_neg = sample
            .offsets
            .iter()
            .copied()
            .filter(|&o| o < 0.0)
            .map(f32::abs)
            .fold(0.0_f32, f32::max);
        let pos_scale = if max_pos > 1e-5 && pos_limit[i] < max_pos {
            pos_limit[i] / max_pos
        } else {
            1.0
        };
        let neg_scale = if max_neg > 1e-5 && neg_limit[i] < max_neg {
            neg_limit[i] / max_neg
        } else {
            1.0
        };

        for k in 0..K {
            let raw_off = sample.offsets[k];
            let off = if raw_off > 0.0 {
                raw_off * pos_scale
            } else if raw_off < 0.0 {
                raw_off * neg_scale
            } else {
                0.0
            };
            let px = sample.pos.x + norm.x * off;
            let py = sample.pos.y + norm.y * off;
            let packed = color::pack(rgb.scale_alpha(sample.alphas[k]));
            buffers.vertices.push(SolidVertex2D {
                position: [px, py],
                color: packed,
            });
        }
    }

    let k_u32 = K as u32;
    for i in 0..(n - 1) {
        let row0 = base_vertex + (i as u32) * k_u32;
        let row1 = base_vertex + ((i + 1) as u32) * k_u32;
        for k in 0..(K - 1) {
            let a = row0 + k as u32;
            let b = row0 + (k + 1) as u32;
            let c = row1 + (k + 1) as u32;
            let d = row1 + k as u32;
            buffers.indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
}

/// 10-segment half-fan cap around a sharp cusp (`|phi| > 100°`) using the
/// positive half of the sample's radial profile so the turn rounds cleanly.
fn append_cusp_cap<const K: usize>(
    sample: &Profile<K>,
    t_in: Vector,
    t_out: Vector,
    rgb: Color,
    buffers: &mut mesh::Indexed<SolidVertex2D>,
) {
    // Extract positive-side rings (radius, alpha) from center outward.
    let half = K / 2;
    if half == 0 {
        return;
    }
    let mut rings: [(f32, f32); 4] = [(0.0, 0.0); 4];
    let ring_count = half.min(3);
    rings[0] = (0.0, sample.alphas[half]);
    for r in 0..ring_count {
        rings[r + 1] = (sample.offsets[half + r].abs(), sample.alphas[half + r]);
    }
    let total_rings = ring_count + 1;

    // Fan around the outward bisector direction (opposite the turn interior).
    let apex_dir = unit_vec(t_in.x - t_out.x, t_in.y - t_out.y).unwrap_or(t_in);
    let apex_angle = apex_dir.y.atan2(apex_dir.x);
    let start_angle = apex_angle - std::f32::consts::FRAC_PI_2;

    let base_vertex = buffers.vertices.len() as u32;
    let center_color = color::pack(rgb.scale_alpha(rings[0].1));
    buffers.vertices.push(SolidVertex2D {
        position: [sample.pos.x, sample.pos.y],
        color: center_color,
    });

    for &(radius, alpha) in rings.iter().take(total_rings).skip(1) {
        let packed = color::pack(rgb.scale_alpha(alpha));
        for step in 0..=CUSP_CAP_SEGMENTS {
            let theta =
                start_angle + std::f32::consts::PI * (step as f32 / CUSP_CAP_SEGMENTS as f32);
            let px = sample.pos.x + theta.cos() * radius;
            let py = sample.pos.y + theta.sin() * radius;
            buffers.vertices.push(SolidVertex2D {
                position: [px, py],
                color: packed,
            });
        }
    }

    let stride = (CUSP_CAP_SEGMENTS + 1) as u32;
    let ring1_base = base_vertex + 1;
    for step in 0..(CUSP_CAP_SEGMENTS as u32) {
        buffers
            .indices
            .extend_from_slice(&[base_vertex, ring1_base + step, ring1_base + step + 1]);
    }
    for ring_idx in 1..(total_rings - 1) {
        let inner = base_vertex + 1 + ((ring_idx - 1) as u32) * stride;
        let outer = base_vertex + 1 + (ring_idx as u32) * stride;
        for step in 0..(CUSP_CAP_SEGMENTS as u32) {
            let a = inner + step;
            let b = outer + step;
            let c = outer + step + 1;
            let d = inner + step + 1;
            buffers.indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

/// Convenience entry point for `prev-speed laser` benchmarking of the exact
/// production zero-tessellation GPU ribbon mesh builder (returns `(vertices, triangles)`).
pub fn benchmark_frame_mesh(
    trail_src: &[(Point, Instant)],
    wake_src: &[(Point, Instant)],
    cursor_pos: Point,
    now: Instant,
) -> (usize, usize) {
    let buffers = build_frame_mesh(
        trail_src,
        wake_src,
        Some(cursor_pos),
        true,
        true,
        LaserTrailDuration::Long.duration(),
        DEFAULT_COLOR,
        LaserSize::Medium,
        now,
    );
    (buffers.vertices.len(), buffers.indices.len() / 3)
}

/// Builds the single combined `Mesh::Solid` vertex/index buffer for one frame
/// (trail strip first, then orb wake strip on top) with zero CPU tessellation.
#[expect(clippy::too_many_arguments, reason = "The benchmark supplies independent trail, style and clock inputs")]
pub fn build_frame_mesh(
    trail_src: &[(Point, Instant)],
    wake_src: &[(Point, Instant)],
    cursor_pos: Option<Point>,
    dragging: bool,
    tail_enabled: bool,
    lifetime: Duration,
    rgb_bytes: [u8; 3],
    size: LaserSize,
    now: Instant,
) -> mesh::Indexed<SolidVertex2D> {
    build_strokes_mesh(
        std::iter::once(trail_src), wake_src, cursor_pos, dragging, tail_enabled,
        lifetime, rgb_bytes, size, now,
    )
}

#[expect(clippy::too_many_arguments, reason = "Draw each stroke separately with the same cursor, style and clock")]
fn build_strokes_mesh<'a>(
    strokes: impl Iterator<Item = &'a [(Point, Instant)]>,
    wake_src: &[(Point, Instant)],
    cursor_pos: Option<Point>,
    dragging: bool,
    tail_enabled: bool,
    lifetime: Duration,
    rgb_bytes: [u8; 3],
    size: LaserSize,
    now: Instant,
) -> mesh::Indexed<SolidVertex2D> {
    let mut buffers = mesh::Indexed {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let core = core_color(rgb_bytes);
    let size_scale = size.scale();
    let lifetime_s = lifetime.as_secs_f32().max(0.05);

    // 1. Trail ribbon (6 vertices per sample: glow -> core -> glow).
    let mut strokes = strokes.filter(|_| tail_enabled).peekable();
    while let Some(trail_src) = strokes.next() {
        let mut raw: Vec<(Point, f32)> = trail_src
            .iter()
            .map(|&(pt, ts)| (pt, now.saturating_duration_since(ts).as_secs_f32()))
            .collect();
        if dragging && strokes.peek().is_none() && let Some(pos) = cursor_pos {
            match raw.last_mut() {
                Some((last_pt, last_age)) if last_pt.distance(pos) < 0.25 => {
                    *last_pt = pos;
                    *last_age = 0.0;
                }
                _ => raw.push((pos, 0.0)),
            }
        }
        // Trim expired points from the old end only so the trail never develops holes.
        let first_alive = raw
            .iter()
            .position(|&(_, age)| (1.0 - age / lifetime_s).clamp(0.0, 1.0) > 0.005)
            .unwrap_or(raw.len());
        let active_raw = &raw[first_alive..];
        if active_raw.len() >= 2 {
            let dense = flatten_catmull_rom(active_raw);
            let total_len: f32 = dense.windows(2).map(|w| w[0].0.distance(w[1].0)).sum();
            let delta = (total_len / 1200.0).max(1.5);
            let resampled = resample_from_front(&dense, delta, None);
            let first_live = resampled
                .iter()
                .position(|&(_, age, _)| (1.0 - age / lifetime_s).clamp(0.0, 1.0) > 0.005)
                .unwrap_or(resampled.len());
            let live = &resampled[first_live..];
            if live.len() >= 2 {
                let profiles: Vec<Profile<6>> = live
                    .iter()
                    .map(|&(pos, age, _)| {
                        let l = (1.0 - age / lifetime_s).clamp(0.0, 1.0);
                        let c = TRAIL_CORE_HALF_W * size_scale * (0.24 + 0.76 * l);
                        let g = (TRAIL_GLOW_HALF_W * size_scale * (0.24 + 0.76 * l))
                            .max(c + 1.0 * size_scale.max(0.75));
                        let mid = (c + TRAIL_GLOW_GAP * size_scale.sqrt()).min(g - 0.15);
                        let a_c = TRAIL_CORE_ALPHA * l.powf(0.90);
                        let a_g = TRAIL_GLOW_ALPHA * l.powf(1.30);
                        Profile {
                            pos,
                            offsets: [-g, -mid, -c, c, mid, g],
                            alphas: [0.0, a_g, a_c, a_c, a_g, 0.0],
                        }
                    })
                    .collect();
                append_ribbon_mesh(&profiles, core, &mut buffers);
            }
        }
    }

    // 2. Moving translucent orb wake ribbon (4 vertices per sample).
    let wake_samples = build_wake_ribbon_scaled(wake_src, cursor_pos, now, size_scale);
    if wake_samples.len() >= 2 {
        let profiles: Vec<Profile<4>> = wake_samples
            .iter()
            .map(|s| Profile {
                pos: s.pos,
                offsets: [
                    -s.soft_half_width,
                    -s.body_half_width,
                    s.body_half_width,
                    s.soft_half_width,
                ],
                alphas: [0.0, s.body_alpha, s.body_alpha, 0.0],
            })
            .collect();
        append_ribbon_mesh(&profiles, core, &mut buffers);
    }

    buffers
}

/// WCAG 2.1 relative luminance for an sRGB triple (0.0 = black, 1.0 = white).
pub fn relative_luminance(rgb: [u8; 3]) -> f32 {
    fn channel(byte: u8) -> f32 {
        let s = f32::from(byte) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// High-frequency interactive laser pointer state kept inside `LaserOverlay` so
/// mouse press, 120 Hz drags, moving orb wake, and trail fade animations repaint
/// directly via `shell.request_redraw()` without rebuilding `Prev::view()`.
#[derive(Default)]
struct LaserOverlayState {
    /// The real document pointer is never moved by an animation.
    cursor: Option<Point>,
    last_inside: Option<Point>,
    flight: Option<Flight>,
    dragging: bool,
    trail: Trail,
    wake: VecDeque<(Point, Instant)>,
    seen_clear_seq: u64,
}

/// What a press on a scroll bar's strip took hold of (wish #151).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// A split divider, header or badge owns the gesture through release.
    Control,
    /// The bar itself: the press and the drag go through to it.
    Bar,
    /// A page bar's widened strip, left of where it takes hold: the press
    /// reaches nothing, as without the Laser the page would get it, so what
    /// follows it reaches nothing either.
    Strip,
}

impl LaserOverlayState {
    fn sync(&mut self, clear_seq: u64, tail: bool, paused: bool) {
        if self.seen_clear_seq != clear_seq {
            self.seen_clear_seq = clear_seq;
            self.hide();
            self.trail.clear();
        }
        if !tail {
            self.trail.clear();
        }
        if paused {
            self.hide();
        }
    }

    fn hide(&mut self) {
        self.cursor = None;
        self.last_inside = None;
        self.flight = None;
        self.dragging = false;
        self.wake.clear();
    }

    fn dot(&self) -> Option<Point> {
        self.flight.map(|f| f.point).or(self.cursor)
    }

    /// Crossing a toolbar or the scroll strip alone is not a window exit.
    fn over_controls(&mut self) -> bool {
        if self.cursor.take().is_none() && !self.dragging {
            return false;
        }
        self.dragging = false;
        self.flight = None;
        true
    }

    fn sync_motion(&mut self, enabled: bool) {
        if (!enabled || !SYSTEM_MOTION.get()) && self.flight.take().is_some() {
            self.wake.clear();
        }
    }

    fn leave_window(&mut self, now: Instant, size: Size, enabled: bool) {
        self.dragging = false;
        let last = self.cursor.take().or(self.last_inside.take());
        if !enabled || !SYSTEM_MOTION.get() {
            self.hide();
            return;
        }
        let Some(origin) = last else { return };
        let point = self.flight.map_or(origin, |flight| flight.point);
        let velocity = self.wake.iter().find_map(|&(pos, time)| {
            let dt = now.saturating_duration_since(time).as_secs_f32();
            (0.008..0.095).contains(&dt).then(|| (point - pos) * (1. / dt))
        }).unwrap_or_default();
        self.flight = Some(Flight::launch(point, velocity, size, now));
        self.wake.clear();
    }

    fn animate(&mut self, now: Instant, size: Size, radius: f32) {
        if let Some(flight) = &mut self.flight {
            if !SYSTEM_MOTION.get() || flight.advance(now, size, radius, self.cursor) {
                self.flight = None;
                self.wake.clear();
            } else if flight.moving() {
                let pos = flight.point;
                self.push_wake(pos, now);
            }
        }
    }

    fn push_wake(&mut self, pos: Point, now: Instant) {
        if let Some((last, _)) = self.wake.back()
            && last.distance(pos) < WAKE_MIN_STEP
        {
            return;
        }
        self.wake.push_back((pos, now));
        while self.wake.len() > WAKE_MAX_POINTS {
            self.wake.pop_front();
        }
        self.prune_wake(now);
    }

    fn prune(&mut self, now: Instant, lifetime: Duration) {
        self.trail.prune(now, lifetime);
        self.prune_wake(now);
    }

    fn prune_wake(&mut self, now: Instant) {
        while let Some((_, ts)) = self.wake.front() {
            if now.saturating_duration_since(*ts) >= WAKE_LIFETIME {
                self.wake.pop_front();
            } else {
                break;
            }
        }
    }
}

fn core_color(rgb: [u8; 3]) -> Color {
    Color::from_rgb8(rgb[0], rgb[1], rgb[2])
}

struct LaserOverlay<'a> {
    state: &'a LaserState,
    /// True while a menu, popover, or sheet is open over the page: restores
    /// the normal system cursor and lets clicks go straight to the popover.
    paused: bool,
    #[cfg(target_os = "macos")]
    pinch_zoom: bool,
    /// Where the scroll bars under the Laser sit in the window. Wish #151,
    /// The reader: "i cant use the laser point and then scroll using the scroll
    /// bar". Over a bar the Laser draws nothing and lets the pointer through,
    /// so the bar grows and the pointer shows; a press on the bar and the
    /// drag that follows go to the bar.
    bars: Vec<BarZone>,
    split: Option<SplitCanvases<'a>>,
}

/// One Laser spans both pages. Only the two drawn canvases belong to
/// it, leaving the divider and its adjacent scroll tracks interactive.
struct SplitCanvases<'a> {
    first: &'a std::cell::Cell<Rectangle>,
    second: &'a std::cell::Cell<Rectangle>,
}

impl<'a> From<&'a ui::reading::split::Bounds> for SplitCanvases<'a> {
    fn from(c: &'a ui::reading::split::Bounds) -> Self {
        Self {
            first: &c.first,
            second: &c.second,
        }
    }
}

impl SplitCanvases<'_> {
    fn control(&self, point: Point) -> bool {
        let (a, b) = (self.first.get(), self.second.get());
        ui::reading::split::divider_zone(a, b).is_some_and(|zone| zone.contains(point))
    }
}

/// One scroll bar's place in the window: `over`, where the pointer belongs to
/// it (a page bar widens there), and `grab`, where a press takes hold of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BarZone {
    pub over: Rectangle,
    pub grab: Rectangle,
}

/// The scroll bars one scroller shows, vertical then horizontal, as last laid
/// out. Kept by the window and read when it builds the Laser over them.
pub type NotedBars = std::cell::Cell<[Option<BarZone>; 2]>;

/// How far in from the scroller's edge each of its bars reaches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarReach {
    /// The vertical bar: where the pointer widens it, and where a press holds it.
    pub vertical_over: f32,
    pub vertical_grab: f32,
    /// The horizontal bar along the bottom.
    pub horizontal: f32,
}

/// `component::thin_scrollbar`: 6 points wide with a 2-point margin each side.
pub const THIN_BAR: f32 = 10.;

/// Photo and SVG: thin bars both ways.
pub const THIN: BarReach = BarReach {
    vertical_over: THIN_BAR,
    vertical_grab: THIN_BAR,
    horizontal: THIN_BAR,
};

/// PDF and Markdown pages: the warm reading bar on the right, which widens
/// from 22 points and takes presses within 14, and a thin bar along the
/// bottom of a PDF zoomed wider than the window.
#[cfg(target_os = "macos")]
pub const READING: BarReach = BarReach {
    vertical_over: super::reading_scroll::ZONE,
    vertical_grab: super::reading_scroll::GRAB,
    horizontal: THIN_BAR,
};
#[cfg(not(target_os = "macos"))]
pub const READING: BarReach = THIN;

impl BarReach {
    /// The bars a scroller laid out at `layout` shows: a vertical one when its
    /// content is taller than it, a horizontal one when wider.
    fn zones(self, layout: Layout<'_>) -> [Option<BarZone>; 2] {
        let bounds = layout.bounds();
        let Some(content) = layout.children().next().map(|c| c.bounds()) else {
            return [None, None];
        };
        let right = |width: f32| Rectangle {
            x: bounds.x + bounds.width - width,
            width,
            ..bounds
        };
        let vertical = (content.height > bounds.height).then(|| BarZone {
            over: right(self.vertical_over),
            grab: right(self.vertical_grab),
        });
        let horizontal = (content.width > bounds.width).then(|| {
            let strip = Rectangle {
                y: bounds.y + bounds.height - self.horizontal,
                height: self.horizontal,
                ..bounds
            };
            BarZone {
                over: strip,
                grab: strip,
            }
        });
        [vertical, horizontal]
    }
}

/// `scroller`, noting in `noted` where its scroll bars are each time it
/// handles an event or is drawn. It passes everything else straight through.
pub fn note_bars<'a, M: 'a>(
    scroller: impl Into<Element<'a, M>>,
    reach: BarReach,
    noted: &'a NotedBars,
) -> Element<'a, M> {
    Element::new(NoteBars {
        content: scroller.into(),
        reach,
        noted,
    })
}

struct NoteBars<'a, M> {
    content: Element<'a, M>,
    reach: BarReach,
    noted: &'a NotedBars,
}

impl<M> Widget<M, Theme, Renderer> for NoteBars<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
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
        // After the scroller, so a bar that just appeared or went is noted.
        self.noted.set(self.reach.zones(layout));
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.noted.set(self.reach.zones(layout));
        self.content
            .as_widget()
            .draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

/// The bars noted in `noted`, for the Laser over them.
pub fn bars(noted: &[&NotedBars]) -> Vec<BarZone> {
    noted.iter().flat_map(|n| n.get()).flatten().collect()
}

fn over_bar(bars: &[BarZone], p: Point) -> bool {
    bars.iter().any(|z| z.over.contains(p))
}

impl Widget<Event, Theme, Renderer> for LaserOverlay<'_> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<LaserOverlayState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(LaserOverlayState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Event>,
        _viewport: &Rectangle,
    ) {
        use iced::Event::{Mouse, Window};
        let local = tree.state.downcast_mut::<LaserOverlayState>();
        local.sync(self.state.clear_seq, self.state.tail, self.paused);
        local.sync_motion(self.state.gravity);
        let bounds = layout.bounds();
        // Wish #151: a press on the scroll bar's strip, and everything up to
        // its release, belong to the bar, not the Laser. The reader, reopening it:
        // "there is a bug when grabbing the scroll bar with the laser on the
        // cursor for some reason joins the laser as well".
        // The veil and overlay must agree even if a menu or a change of
        // pane rebuilds the widget tree in the middle of a drag.
        if self.paused || matches!(event, Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))) {
            self.state.bar_hold.set(None);
        }
        if let Some(hold) = self.state.bar_hold.get() {
            // Any button: after a firm press on a trackpad (a force click)
            // the force click's release stands in for the ordinary one.
            if matches!(
                event,
                Mouse(mouse::Event::ButtonReleased(_)) | Window(window::Event::Unfocused)
            ) {
                self.state.bar_hold.set(None);
            }
            match event {
                Window(window::Event::RedrawRequested(_)) => {}
                Mouse(mouse::Event::CursorMoved { position })
                    if hold == Hold::Strip && !bounds.contains(*position) =>
                {
                    return;
                }
                Mouse(_) if hold == Hold::Strip => {
                    shell.capture_event();
                    return;
                }
                _ => return,
            }
        }
        if let Some(split) = &self.split {
            let point = match event {
                Mouse(mouse::Event::CursorMoved { position }) => Some(*position),
                Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_)) => cursor.land().position(),
                _ => None,
            };
            if point.is_some_and(|p| bounds.contains(p) && split.control(p)) {
                if matches!(event, Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))) {
                    self.state.bar_hold.set(Some(Hold::Control));
                }
                local.hide();
                shell.request_redraw();
                return;
            }
        }
        if !self.paused && !self.bars.is_empty() {
            let in_strip = |p: Point| bounds.contains(p) && over_bar(&self.bars, p);
            let on_grab = |p: Point| in_strip(p) && self.bars.iter().any(|z| z.grab.contains(p));
            match event {
                Mouse(mouse::Event::CursorMoved { position }) if in_strip(*position) => {
                    if local.over_controls() {
                        local.prune(Instant::now(), self.state.trail_lifetime());
                        shell.request_redraw();
                    }
                    return;
                }
                // A press on the bar goes through to it. Farther in on a page
                // bar's widening zone, a press still reaches the page under
                // the bar (wish #136), which with the Laser on is the Laser's:
                // take it, so it neither selects text nor starts a stroke.
                // Either way, until it is let go the Laser draws nothing,
                // even once the pointer has left the bar for the page.
                Mouse(mouse::Event::ButtonPressed(button))
                    if cursor.land().position().is_some_and(in_strip) =>
                {
                    let grips = *button == mouse::Button::Left
                        && cursor.land().position().is_some_and(on_grab);
                    local.hide();
                    if *button == mouse::Button::Left {
                        self.state.bar_hold.set(Some(if grips { Hold::Bar } else { Hold::Strip }));
                    }
                    if !grips {
                        shell.capture_event();
                    }
                    shell.request_redraw();
                    return;
                }
                _ => {}
            }
        }
        // A popover can dismiss itself and pass the same press down the stack.
        // Pausing hides the laser, but the document still belongs to it.
        let page_gesture = match event {
            Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_)) =>
                cursor.land().position().is_none_or(|p| bounds.contains(p)),
            Mouse(mouse::Event::CursorMoved { position }) => bounds.contains(*position),
            iced::Event::Touch(touch) => {
                use iced::touch::Event::*;
                let (FingerPressed { position, .. } | FingerMoved { position, .. }
                    | FingerLifted { position, .. } | FingerLost { position, .. }) = touch;
                bounds.contains(*position)
            }
            _ => false,
        };
        // The PDF and image canvases normally arm native pinch zoom on hover.
        // They do not see a move consumed here, so retain that routing.
        #[cfg(target_os = "macos")]
        if page_gesture && matches!(event, Mouse(mouse::Event::CursorMoved { .. })) {
            winit::platform::pinch::set_zooms(self.pinch_zoom && cursor.is_over(bounds));
        }
        if page_gesture {
            shell.capture_event();
        }
        if self.paused {
            return;
        }
        let lifetime = self.state.trail_lifetime();
        let origin = Vector::new(bounds.x, bounds.y);
        match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let Some(pos) = cursor.position_in(bounds) else {
                    return;
                };
                let now = Instant::now();
                local.flight = None;
                local.cursor = Some(pos);
                local.last_inside = Some(pos);
                local.dragging = true;
                if self.state.tail {
                    local.wake.clear();
                    local.trail.push(pos, now, true);
                }
                local.push_wake(pos, now);
                shell.request_redraw();
            }
            Mouse(mouse::Event::CursorMoved { position }) => {
                let now = Instant::now();
                if bounds.contains(*position) {
                    let pos = *position - origin;
                    local.cursor = Some(pos);
                    local.last_inside = Some(pos);
                    if let Some(flight) = &mut local.flight {
                        flight.attract(pos, now);
                    } else {
                        local.push_wake(pos, now);
                    }
                    if local.dragging && self.state.tail {
                        local.trail.push(pos, now, false);
                    }
                    local.prune(now, lifetime);
                    // Repaint without rebuilding the document view.
                    shell.request_redraw();
                } else if local.over_controls() {
                    local.prune(now, lifetime);
                    shell.request_redraw();
                }
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if local.dragging => {
                local.dragging = false;
                shell.capture_event();
                shell.request_redraw();
            }
            Mouse(mouse::Event::CursorLeft) => {
                local.leave_window(Instant::now(), bounds.size(), self.state.gravity);
                shell.request_redraw();
            }
            Window(window::Event::Unfocused) if local.dragging => {
                // A release in a different window may never reach us.
                local.dragging = false;
                shell.request_redraw();
            }
            Window(window::Event::RedrawRequested(now))
                if local.flight.is_some() || !local.trail.is_empty() || !local.wake.is_empty() =>
            {
                local.animate(*now, bounds.size(), self.state.dot_radius());
                local.prune(*now, lifetime);
                if local.flight.is_some_and(|f| f.moving())
                    || !local.trail.is_empty() || !local.wake.is_empty()
                {
                    shell.request_redraw();
                }
            }
            // A native pinch is a Command-wheel. Leave it to the document
            // scrollable underneath, which consumes locked zoom before any
            // axis can move and reports the block to the owning pane.
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        if self.paused && self.state.frozen_now.is_none() {
            return;
        }
        let bounds = layout.bounds();
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return;
        }
        let local = tree.state.downcast_ref::<LaserOverlayState>();
        let use_local = self.state.frozen_now.is_none()
            && local.seen_clear_seq == self.state.clear_seq
            && (local.dot().is_some() || !local.trail.is_empty() || !local.wake.is_empty());
        let local_wake_vec: Vec<(Point, Instant)>;
        let (trail_src, wake_src, cursor_pos, dragging, now) = if use_local {
            local_wake_vec = local.wake.iter().copied().collect();
            (
                &local.trail,
                local_wake_vec.as_slice(),
                local.dot(),
                local.dragging,
                Instant::now(),
            )
        } else {
            (
                &self.state.trail,
                self.state.demo_wake.as_slice(),
                self.state.cursor,
                self.state.dragging,
                self.state.effective_now(),
            )
        };

        let buffers = build_strokes_mesh(
            trail_src.iter(),
            wake_src,
            cursor_pos,
            dragging,
            self.state.tail,
            self.state.trail_lifetime(),
            self.state.color,
            self.state.size,
            now,
        );

        let core = core_color(self.state.color);
        let dot_radius = self.state.dot_radius();

        // 1. Single GPU Mesh::Solid draw call for trail + moving orb wake (also
        //    supported in `iced_tiny_skia` software rendering).
        if !buffers.indices.is_empty() {
            renderer.with_layer(bounds, |renderer| {
                renderer.draw_mesh(Mesh::Solid {
                    buffers,
                    transformation: Transformation::translate(bounds.x, bounds.y),
                    clip_bounds: Rectangle::with_size(bounds.size()),
                });
            });
        }

        // A brief squash on a bounce. The usual pointer stays circular.
        if let Some(pos) = cursor_pos {
            renderer.with_layer(bounds, |renderer| {
                let d = dot_radius * 2.0;
                let stretch = if use_local {
                    local.flight.map_or(1., |f| 1. + 0.28 * f.squash)
                } else {
                    1.
                };
                let border = if relative_luminance(self.state.color) > LIGHT_DOT_LUMINANCE_THRESHOLD
                {
                    let rim = Color::from_rgba(core.r * 0.62, core.g * 0.62, core.b * 0.62, 0.70);
                    iced::border::rounded(dot_radius).width(1.0).color(rim)
                } else {
                    iced::border::rounded(dot_radius)
                };
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + pos.x - dot_radius * stretch,
                                bounds.y + pos.y + dot_radius - d / stretch),
                            Size::new(d * stretch, d / stretch),
                        ),
                        border,
                        ..Default::default()
                    },
                    core,
                );
            });
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        // Over a scroll bar too: `veil` shows the pointer there, from
        // outside the stack (wish #151).
        // Return `None` so Iced's `Stack` does not levitate the cursor over the
        // scrollable underneath (keeping wheel scrolling and pinch-zoom native).
        // `PageCanvas` (PDF) and `laser::veil` (Markdown, Photo, SVG) hide the
        // OS cursor while Laser is active and not paused.
        mouse::Interaction::None
    }
}

/// Transparent cursor-hiding wrapper for Markdown, Photo, and SVG bodies.
/// Passes every event, layout, draw, and overlay straight through to its child
/// and overrides `mouse_interaction` to `Hidden` only while `enabled` and the
/// cursor is inside `bounds`.
struct CursorVeil<'a, M> {
    content: Element<'a, M>,
    enabled: bool,
    /// Scroll bars, over which the pointer shows as an arrow (wish #151).
    /// Empty while the Laser is paused.
    bars: Vec<BarZone>,
    /// The Laser, whose press on a bar shows the arrow until it is let go.
    laser: &'a LaserState,
    split: Option<SplitCanvases<'a>>,
}

impl<M> Widget<M, Theme, Renderer> for CursorVeil<'_, M> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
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
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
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
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.position().is_some_and(|p| over_bar(&self.bars, p))
            || (self.laser.active && self.laser.bar_hold.get().is_some() && cursor.is_over(layout.bounds()))
        {
            return mouse::Interaction::Idle;
        }
        let on_control = cursor
            .position()
            .is_some_and(|p| self.split.as_ref().is_some_and(|split| split.control(p)));
        if self.enabled && !on_control && cursor.is_over(layout.bounds()) {
            return mouse::Interaction::Hidden;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<iced::advanced::overlay::Element<'b, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Wraps a reading body stack (content + laser overlay) so the system cursor
/// hides cleanly over the document while Laser is active and unpaused, and
/// shows as the arrow over a scroll bar and for the whole of a press on one.
pub(crate) fn veil<'a, M: 'a>(
    content: Element<'a, M>,
    enabled: bool,
    bars: Vec<BarZone>,
    laser: &'a LaserState,
    controls: Option<&'a ui::reading::split::Bounds>,
) -> Element<'a, M> {
    Element::new(CursorVeil {
        split: controls.map(Into::into),
        content,
        enabled,
        bars,
        laser,
    })
}

fn options_hairline(theme: &Theme) -> Color {
    bar::ink(theme).scale_alpha(if theme.extended_palette().is_dark {
        0.18
    } else {
        0.14
    })
}

fn section_heading<'a>(label: String) -> Element<'a, Event> {
    text(label)
        .size(bar::MENU_HEADING_SIZE)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..ui::font::TEXT
        })
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        })
        .into()
}

fn section<'a>(label: String, values: impl Into<Element<'a, Event>>) -> Element<'a, Event> {
    Column::new()
        .spacing(8)
        .push(section_heading(label))
        .push(values)
        .into()
}

fn color_dot<'a>(rgb: [u8; 3], name: &'static str, selected: bool) -> Element<'a, Event> {
    let color = core_color(rgb);
    // 26×26 cell, 18 pt dot; 2 pt outer ring with 2 pt gap on selected (matches palette::dot).
    let dot = container(space())
        .width(18.0)
        .height(18.0)
        .style(move |_theme: &Theme| {
            container::Style::default()
                .background(color)
                .border(iced::border::rounded(9.0))
        });
    let btn = button(container(dot).center(26.0))
        .width(26.0)
        .height(26.0)
        .padding(0)
        .on_press(Event::SetColor(rgb))
        .style(move |theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Color::TRANSPARENT.into()),
                border: iced::border::rounded(13.0)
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
                        bar::ink(theme).scale_alpha(0.35)
                    }),
                ..Default::default()
            }
        });
    bar::hover(btn, name.to_owned())
}

fn segment_button<'a>(
    label: String,
    tip: String,
    selected: bool,
    message: Event,
) -> Element<'a, Event> {
    let btn = button(
        container(text(label).size(bar::MENU_OPTION_SIZE).font(iced::Font {
            weight: iced::font::Weight::Medium,
            ..ui::font::TEXT
        }))
        .width(Fill)
        .height(24.0)
        .center_x(Fill)
        .center_y(24.0),
    )
    .width(Fill)
    .height(24.0)
    .padding(0)
    .on_press(message)
    .style(move |theme, status| bar::segment_style(theme, status, selected));
    bar::popover::explanation(btn, tip, bar::FilePlacement::Menu)
}

fn duration_label(duration: LaserTrailDuration) -> (String, &'static str) {
    match duration {
        LaserTrailDuration::Short => (crate::fl!("laser-short"), "0.7 s"),
        LaserTrailDuration::Medium => (crate::fl!("laser-medium"), "1.5 s"),
        LaserTrailDuration::Long => (crate::fl!("laser-long"), "3 s"),
    }
}

fn size_label(size: LaserSize) -> (String, &'static str) {
    match size {
        LaserSize::Small => (crate::fl!("laser-size-small"), "Small dot & trail"),
        LaserSize::Medium => (crate::fl!("laser-size-medium"), "Standard dot & trail"),
        LaserSize::Large => (crate::fl!("laser-size-large"), "Large presentation dot & trail"),
    }
}

/// Shared Pen-style Laser Options popover card anchored under the top-bar Laser
/// button across PDF, Markdown, Photo, and SVG (Wishes #116 & #131).
pub fn options_card<'a>(state: &'a LaserState) -> Element<'a, Event> {
    let mut dots = Row::new().spacing(4).align_y(Center);
    for (rgb, name) in PRESETS {
        dots = dots.push(color_dot(rgb, name, state.color == rgb));
    }

    let well_style = |theme: &Theme| {
        container::Style::default()
            .background(Scheme::of(theme).tab_well)
            .border(
                iced::border::rounded(8.0)
                    .width(1.0)
                    .color(bar::hairline(theme)),
            )
    };

    let mode_well = container(bar::pill::track(
        Row::new()
            .spacing(2)
            .align_y(Center)
            .push(segment_button(
                crate::fl!("laser-trail"),
                crate::fl!("laser-trail-hint"),
                state.tail,
                Event::SetTail(true),
            ))
            .push(segment_button(
                crate::fl!("laser-dot"),
                crate::fl!("laser-dot-hint"),
                !state.tail,
                Event::SetTail(false),
            )),
        2,
        Some(usize::from(!state.tail)),
    ))
    .width(Fill)
    .padding(2)
    .style(well_style);

    let mut size_row = Row::new().spacing(2).align_y(Center);
    for sz in LaserSize::ALL {
        let (label, tip) = size_label(sz);
        size_row = size_row.push(segment_button(
            label,
            tip.to_owned(),
            state.size == sz,
            Event::SetSize(sz),
        ));
    }
    let size_well = container(bar::pill::track(
        size_row,
        LaserSize::ALL.len(),
        LaserSize::ALL.iter().position(|&size| size == state.size),
    )).width(Fill).padding(2).style(well_style);

    let mut panel = Column::new()
        .spacing(12)
        .push(section(crate::fl!("markup-section-color"), dots))
        .push(section(crate::fl!("laser-section-style"), mode_well))
        .push(section(crate::fl!("laser-section-size"), size_well));

    if state.tail {
        let mut dur_row = Row::new().spacing(2).align_y(Center);
        for d in LaserTrailDuration::ALL {
            let (label, tip) = duration_label(d);
            dur_row = dur_row.push(segment_button(
                label,
                tip.to_owned(),
                state.duration == d,
                Event::SetDuration(d),
            ));
        }
        panel = panel.push(section(
            crate::fl!("laser-section-length"),
            container(bar::pill::track(
                dur_row,
                LaserTrailDuration::ALL.len(),
                LaserTrailDuration::ALL
                    .iter()
                    .position(|&duration| duration == state.duration),
            )).width(Fill).padding(2).style(well_style),
        ));
    }

    panel = panel.push(section(
        crate::fl!("laser-edge-bounce"),
        container(bar::pill::track(
            iced::widget::row![
                segment_button(
                    "On".into(),
                    "Let the laser dot bounce and settle at the window edge.".into(),
                    state.gravity,
                    Event::SetGravity(true)
                ),
                segment_button(
                    "Off".into(),
                    "Hide the laser dot when the pointer leaves the window.".into(),
                    !state.gravity,
                    Event::SetGravity(false)
                ),
            ]
            .spacing(2),
            2,
            Some(usize::from(!state.gravity)),
        ))
        .width(Fill)
        .padding(2)
        .style(well_style),
    ));

    let hint = text(crate::fl!("laser-hint"))
        .size(10.5)
        .style(|theme| text::Style {
            color: Some(bar::paper_hint(theme)),
        });

    let divider = container(space())
        .width(Fill)
        .height(1.0)
        .style(|theme| container::Style::default().background(bar::hairline(theme)));

    let turn_off = button(
        Row::new()
            .height(Fill)
            .align_y(Center)
            .spacing(7)
            .push(bar::laser_icon(15, bar::SymbolTint::Ink))
            .push(text(crate::fl!("laser-turn-off")).size(12.0))
            .push(iced::widget::space::horizontal())
            .push(text(crate::shortcuts::label(crate::shortcuts::Action::LaserPointer).unwrap_or_default()).size(bar::MENU_SHORTCUT_SIZE).style(|theme| text::Style {
                color: Some(bar::paper_hint(theme)),
            })),
    )
    .width(Fill)
    .height(28.0)
    .padding([0, 7])
    .style(|theme, status| bar::menu_row_style(theme, status, false))
    .on_press(Event::SetActive(false));

    panel = panel.push(hint).push(divider).push(turn_off);

    container(panel)
        .width(236.0)
        .padding(14)
        .style(|theme| {
            let mut style = bar::menu_surface(theme);
            style.border.color = options_hairline(theme);
            style.shadow.offset.y = 6.0;
            style.shadow.blur_radius = 18.0;
            style
        })
        .into()
}

/// Shared transparent laser drawing overlay for PDF, Markdown, Photo, and SVG.
/// `bars` are the scroll bars under it, which it leaves to the pointer.
pub fn overlay<'a>(state: &'a LaserState, paused: bool, bars: Vec<BarZone>) -> Element<'a, Event> {
    overlay_with_pinch_zoom(state, paused, false, bars, None)
}

pub(crate) fn overlay_with_pinch_zoom<'a>(
    state: &'a LaserState,
    paused: bool,
    _pinch_zoom: bool,
    bars: Vec<BarZone>,
    controls: Option<&'a ui::reading::split::Bounds>,
) -> Element<'a, Event> {
    if !state.active {
        return space().into();
    }
    Element::new(LaserOverlay {
        state,
        paused,
        #[cfg(target_os = "macos")]
        pinch_zoom: _pinch_zoom,
        bars,
        split: controls.map(Into::into),
    })
}

impl PdfWindow {
    /// Whether an interactive menu, popover, or sheet is currently covering the
    /// PDF canvas (so Laser must restore the system pointer and step aside).
    pub(in crate::pdf::window) fn laser_paused_by_overlay(&self) -> bool {
        if self.reading.split_options {
            return true;
        }
        #[cfg(target_os = "macos")]
        {
            self.laser.options_open
                || self.menu.is_some()
                || self.overflow.is_some()
                || self.color_picker.is_some()
                || self.name_popover.is_some()
                || self.tips
                || self.customizing.is_some()
                || self.markup_customizing.is_some()
                || self.editing_bookmark.is_some()
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.laser.options_open || self.menu.is_some() || self.editing_bookmark.is_some()
        }
    }

    /// Transparent laser drawing overlay over the PDF viewport.
    /// Returns an empty slot when inactive so the canvas tree never shifts.
    pub(in crate::pdf::window) fn laser_overlay<'a>(&'a self) -> Element<'a, Message> {
        self.page_laser_overlay(None)
    }

    pub(super) fn release_laser_controls(&self) {
        self.laser.bar_hold.set(None);
    }

    pub(super) fn laser_on_page(&self) -> bool {
        self.laser.active && !self.image_mode && !self.laser_paused_by_overlay()
    }

    pub(super) fn page_laser_overlay<'a>(&'a self, peer: Option<&'a Self>) -> Element<'a, Message> {
        if !self.laser.active || self.image_mode {
            return space().into();
        }
        let split = if self.slideshow.is_some() {
            None
        } else if let Some(other) = peer {
            Some(SplitCanvases {
                first: &self.canvas_bounds,
                second: &other.canvas_bounds,
            })
        } else {
            self.split_viewer.as_ref().map(|_| SplitCanvases {
                first: &self.canvas_bounds,
                second: &self.split_canvas_bounds,
            })
        };
        Element::new(LaserOverlay {
            state: &self.laser,
            paused: self.laser_paused_by_overlay(),
            #[cfg(target_os = "macos")]
            pinch_zoom: true,
            bars: self.laser_bars(peer),
            split,
        }).map(Message::Laser)
    }

    /// The scroll bars the Laser leaves to the pointer (wish #151): the
    /// page's, and the split pane's while it is open. None in a slideshow,
    /// which has no bar, or while the Laser is off or paused.
    pub(in crate::pdf::window) fn laser_bars(&self, peer: Option<&Self>) -> Vec<BarZone> {
        if !self.laser.active
            || self.image_mode
            || self.slideshow.is_some()
            || self.laser_paused_by_overlay()
        {
            return Vec::new();
        }
        if peer.is_some() || self.active_split().is_some() {
            Vec::new()
        } else {
            bars(&[&self.canvas_bars])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_signed_area(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
        0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
    }

    fn assert_mesh_has_no_twists(buffers: &mesh::Indexed<SolidVertex2D>, label: &str) {
        assert!(
            !buffers.indices.is_empty(),
            "{label}: expected non-empty mesh"
        );
        assert_eq!(
            buffers.indices.len() % 3,
            0,
            "{label}: indices must be a multiple of 3"
        );
        let mut ref_sign = 0.0_f32;
        for (tri_idx, tri) in buffers.indices.as_chunks::<3>().0.iter().enumerate() {
            let a = buffers.vertices[tri[0] as usize].position;
            let b = buffers.vertices[tri[1] as usize].position;
            let c = buffers.vertices[tri[2] as usize].position;
            let area = tri_signed_area(a, b, c);
            assert!(
                area.abs() > 1e-6,
                "{label}: triangle {tri_idx} collapsed to zero area ({area})"
            );
            if ref_sign == 0.0 {
                ref_sign = area.signum();
            } else {
                assert_eq!(
                    area.signum(),
                    ref_sign,
                    "{label}: triangle {tri_idx} flipped winding (area={area}, expected sign={ref_sign})"
                );
            }
        }
    }

    #[test]
    fn separate_laser_strokes_leave_a_gap_and_expire_independently() {
        let mut laser = LaserState::default();
        laser.apply(Event::Toggle);
        for x in [20., 260.] {
            laser.apply(Event::Press(Point::new(x, 80.)));
            laser.apply(Event::Move(Point::new(x + 40., 80.)));
            laser.apply(Event::Release);
        }

        // Fix the sample ages so this also checks expiration without sleeping.
        let now = Instant::now();
        let lifetime = laser.trail_lifetime();
        for (index, stroke) in laser.trail.strokes.iter_mut().enumerate() {
            for (_, ts) in stroke {
                *ts = if index == 0 { now - lifetime / 2 } else { now };
            }
        }
        let mesh_at = |laser: &LaserState, at| build_strokes_mesh(
            laser.trail.iter(), &[], laser.cursor, laser.dragging, laser.tail,
            lifetime, laser.color, laser.size, at,
        );
        let mesh = mesh_at(&laser, now);
        let xs: Vec<_> = mesh.vertices.iter().map(|v| v.position[0]).collect();
        assert!(xs.iter().any(|&x| x <= 60.) && xs.iter().any(|&x| x >= 260.));
        assert!(xs.iter().all(|&x| x <= 60. || x >= 260.));
        for tri in mesh.indices.as_chunks::<3>().0 {
            assert!(tri.iter().all(|&i| xs[i as usize] <= 60.)
                || tri.iter().all(|&i| xs[i as usize] >= 260.));
        }
        laser.prune(now + lifetime / 2);
        let later = mesh_at(&laser, now + lifetime / 2);
        assert!(!later.indices.is_empty());
        assert!(later.vertices.iter().all(|v| v.position[0] >= 260.));
        laser.prune(now + lifetime);
        assert!(mesh_at(&laser, now + lifetime).indices.is_empty());
        assert!(!laser.wants_frames());
    }

    #[test]
    fn repeated_laser_presses_share_one_point_budget() {
        let mut laser = LaserState::default();
        laser.apply(Event::Toggle);
        let point = Point::new(4., 8.);
        for _ in 0..MAX_TRAIL_POINTS + 12 {
            laser.apply(Event::Press(point));
            laser.apply(Event::Move(Point::new(10., 8.)));
            laser.apply(Event::Release);
        }
        assert_eq!(laser.trail_len(), MAX_TRAIL_POINTS);
        assert_eq!(laser.trail.strokes.len(), MAX_TRAIL_POINTS / 2);
        laser.apply(Event::SetTail(false));
        assert!(laser.trail.is_empty());
    }

    #[test]
    fn wake_ribbon_caps_length_opacity_and_expires_after_160ms() {
        let now = Instant::now();
        // Fast 300 pt horizontal flick over 80 ms
        let wake: Vec<(Point, Instant)> = (0..=15)
            .map(|i| {
                let frac = i as f32 / 15.0;
                let age_ms = ((1.0 - frac) * 80.0).round() as u64;
                (
                    Point::new(frac * 300.0, 100.0),
                    now - Duration::from_millis(age_ms),
                )
            })
            .collect();
        let front = Point::new(300.0, 100.0);
        let samples = build_wake_ribbon(&wake, Some(front), now);
        assert!(samples.len() >= 10, "expected smooth resampled wake");

        // Total arc length must never exceed 56 pt
        let arc_len: f32 = samples
            .windows(2)
            .map(|w| w[0].pos.distance(w[1].pos))
            .sum();
        assert!(
            arc_len <= WAKE_MAX_LENGTH + 0.01,
            "wake length {arc_len} must stay <= {WAKE_MAX_LENGTH}"
        );

        // Opacity at the dot is <= 0.48 (body) and radius matches DOT_RADIUS
        let tip = samples.last().unwrap();
        assert!(tip.body_alpha <= 0.4801, "body alpha {}", tip.body_alpha);
        assert!((tip.body_half_width - DOT_RADIUS).abs() < 0.05);

        // Nothing remains 160 ms after the pointer stops moving
        let later = now + WAKE_LIFETIME;
        assert!(
            build_wake_ribbon(&wake, Some(front), later).is_empty(),
            "wake must vanish completely 160 ms after pointer stops"
        );
    }

    #[test]
    fn wake_samples_stay_dot_anchored_without_crawl_across_frames() {
        let t0 = Instant::now();
        let speed = 600.0_f32; // pt/s rightward
        let mut baseline_rel: Option<Vec<f32>> = None;
        for frame in 0..10 {
            let now = t0 + Duration::from_millis(frame * 8);
            let front_x = 400.0 + speed * (frame as f32 * 0.008);
            let wake: Vec<(Point, Instant)> = (0..24)
                .map(|i| {
                    let dt = (23 - i) as f32 * 0.004;
                    (
                        Point::new(front_x - speed * dt, 200.0),
                        now - Duration::from_secs_f32(dt),
                    )
                })
                .collect();
            let samples = build_wake_ribbon(&wake, Some(Point::new(front_x, 200.0)), now);
            assert!(samples.len() >= 20, "expected >= 20 wake samples");
            let rel: Vec<f32> = samples
                .iter()
                .rev()
                .take(20)
                .map(|s| front_x - s.pos.x)
                .collect();
            if let Some(base) = &baseline_rel {
                for (k, (&a, &b)) in base.iter().zip(&rel).enumerate() {
                    assert!(
                        (a - b).abs() <= 0.01,
                        "frame {frame} sample {k} drifted: {a} vs {b}"
                    );
                }
            } else {
                baseline_rel = Some(rel);
            }
        }
    }

    #[test]
    fn ribbon_mesh_has_no_twists_on_sharp_turns_zigzags_cusps_and_tight_circles() {
        let now = Instant::now();
        let make_timed = |pts: Vec<Point>| -> Vec<(Point, Instant)> {
            let n = pts.len().max(1);
            pts.into_iter()
                .enumerate()
                .map(|(i, p)| {
                    let age = ((n - 1 - i) as u64) * 5;
                    (p, now - Duration::from_millis(age))
                })
                .collect()
        };

        // 1. U-turn of radius 2 pt
        let mut uturn = Vec::new();
        for i in 0..=8 {
            uturn.push(Point::new(100.0 + i as f32 * 2.0, 100.0));
        }
        for i in 1..=8 {
            let theta = -std::f32::consts::FRAC_PI_2
                + std::f32::consts::PI * (i as f32 / 8.0);
            uturn.push(Point::new(
                116.0 + 2.0 * theta.cos(),
                102.0 + 2.0 * theta.sin(),
            ));
        }
        for i in 1..=8 {
            uturn.push(Point::new(116.0 - i as f32 * 2.0, 104.0));
        }
        let m = build_frame_mesh(
            &make_timed(uturn),
            &[],
            None,
            false,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        assert_mesh_has_no_twists(&m, "U-turn radius 2pt");

        // 2. +/-60° zigzag every 4 pt
        let mut zigzag = Vec::new();
        let mut x = 50.0_f32;
        let mut y = 100.0_f32;
        zigzag.push(Point::new(x, y));
        for i in 0..14 {
            let ang = if i % 2 == 0 {
                60.0_f32.to_radians()
            } else {
                -60.0_f32.to_radians()
            };
            x += 4.0 * ang.cos();
            y += 4.0 * ang.sin();
            zigzag.push(Point::new(x, y));
        }
        let m = build_frame_mesh(
            &make_timed(zigzag),
            &[],
            None,
            false,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        assert_mesh_has_no_twists(&m, "+/-60 deg zigzag");

        // 3. 180° cusp
        let mut cusp = Vec::new();
        for i in 0..=10 {
            cusp.push(Point::new(50.0 + i as f32 * 4.0, 150.0));
        }
        for i in 1..=10 {
            cusp.push(Point::new(90.0 - i as f32 * 4.0, 150.05));
        }
        let m = build_frame_mesh(
            &make_timed(cusp),
            &[],
            None,
            false,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        assert_mesh_has_no_twists(&m, "180 deg cusp");

        // 4. Circle of radius 4 pt
        let circle: Vec<Point> = (0..=24)
            .map(|i| {
                let th = std::f32::consts::TAU * (i as f32 / 24.0);
                Point::new(200.0 + 4.0 * th.cos(), 200.0 + 4.0 * th.sin())
            })
            .collect();
        let m = build_frame_mesh(
            &make_timed(circle),
            &[],
            None,
            false,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Medium,
            now,
        );
        assert_mesh_has_no_twists(&m, "circle radius 4pt");
    }

    #[test]
    fn trail_joins_dot_and_size_scales_radius_cleanly() {
        let now = Instant::now();
        let trail = vec![
            (Point::new(10.0, 10.0), now - Duration::from_millis(100)),
            (Point::new(40.0, 10.0), now - Duration::from_millis(50)),
        ];
        let cursor = Point::new(72.5, 10.0);
        let mesh_small = build_frame_mesh(
            &trail,
            &[],
            Some(cursor),
            true,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Small,
            now,
        );
        let mesh_large = build_frame_mesh(
            &trail,
            &[],
            Some(cursor),
            true,
            true,
            Duration::from_millis(1500),
            DEFAULT_COLOR,
            LaserSize::Large,
            now,
        );
        let max_x = mesh_small
            .vertices
            .iter()
            .map(|v| v.position[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (max_x - cursor.x).abs() < 0.05,
            "trail front {max_x} must join cursor.x {}",
            cursor.x
        );
        let span_y = |m: &mesh::Indexed<SolidVertex2D>| {
            let lo = m
                .vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::INFINITY, f32::min);
            let hi = m
                .vertices
                .iter()
                .map(|v| v.position[1])
                .fold(f32::NEG_INFINITY, f32::max);
            hi - lo
        };
        assert!(
            span_y(&mesh_large) > span_y(&mesh_small) * 1.5,
            "Large laser ribbon should be visibly thicker than Small"
        );
    }

    #[test]
    fn software_renderer_draws_laser_wake_and_trail_behind_dot() {
        use iced::advanced::renderer::Headless;
        use iced_runtime::user_interface::{Cache, UserInterface};

        let mut renderer = iced::futures::executor::block_on(iced::Renderer::new(
            crate::ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut state = LaserState::default();
        state.apply(Event::SetActive(true));
        state.set_demo_trail(vec![
            Point::new(60.0, 120.0),
            Point::new(110.0, 120.0),
            Point::new(160.0, 120.0),
            Point::new(210.0, 120.0),
            Point::new(260.0, 120.0),
        ]);
        let size = Size::new(340.0, 240.0);
        let theme = crate::ui::scheme::theme(
            "Cove".into(),
            crate::ui::scheme::COVE_SEED,
            false,
            true,
        );
        let mut ui = UserInterface::build(
            overlay(&state, false, Vec::new()),
            size,
            Cache::new(),
            &mut renderer,
        );
        ui.draw(
            &mut renderer,
            &theme,
            &iced::advanced::renderer::Style::default(),
            mouse::Cursor::Unavailable,
        );
        let rgba = renderer.screenshot(
            Size::new(340, 240),
            1.0,
            Color::WHITE,
        );
        // Sample the wake/trail strip well behind the dot (x = 80..240, y = 105..135).
        let mut tinted = 0usize;
        for y in 105..135usize {
            for x in 80..240usize {
                let i = (y * 340 + x) * 4;
                if rgba[i] > rgba[i + 1].saturating_add(12) && rgba[i] > rgba[i + 2].saturating_add(12) {
                    tinted += 1;
                }
            }
        }
        assert!(
            tinted >= 200,
            "tiny-skia software renderer must draw the laser trail/wake mesh behind the dot (only {tinted} tinted pixels)"
        );
    }

    #[test]
    fn dot_mode_keeps_trail_empty_while_yellow_only_triggers_rim() {
        let mut state = LaserState::default();
        state.apply(Event::SetActive(true));
        state.apply(Event::SetTail(false));
        state.apply(Event::Press(Point::new(10.0, 10.0)));
        state.apply(Event::Move(Point::new(40.0, 20.0)));
        state.apply(Event::Move(Point::new(80.0, 30.0)));
        state.apply(Event::Release);
        assert!(state.trail.is_empty(), "Dot mode must leave trail empty");

        for (rgb, name) in PRESETS {
            let lum = relative_luminance(rgb);
            if name == "Yellow" {
                assert!(
                    lum > LIGHT_DOT_LUMINANCE_THRESHOLD,
                    "Yellow luminance {lum} should exceed rim threshold"
                );
            } else {
                assert!(
                    lum <= LIGHT_DOT_LUMINANCE_THRESHOLD,
                    "{name} luminance {lum} should not trigger light-dot rim"
                );
            }
        }
    }
}
