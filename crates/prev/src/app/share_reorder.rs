//! Smooth 120 Hz reorderable list widget for the macOS Share Menu Customizer.
//!
//! Keeps all pointer tracking, 1:1 lifted-row motion, 160 ms sibling glides,
//! 180 ms drop/cancel settle animations, and 28 pt edge auto-scrolling inside
//! widget state so dragging never rebuilds `Prev::view()` or writes settings to
//! disk mid-drag. Emits a single `(from, to)` reorder callback at release.
use std::collections::HashMap;
use std::time::Instant;

use iced::advanced::layout::{Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as _};
use iced::advanced::widget::{self, Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::{
    Background, Color, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme,
    Vector, keyboard, mouse, window,
};
use prev::ui;

const ROW_HEIGHT: f32 = 40.0;
const ROW_GAP: f32 = 4.0;
pub(super) const ROW_PITCH: f32 = ROW_HEIGHT + ROW_GAP;
const PAD_X: f32 = 12.0;
const PAD_Y: f32 = 8.0;
const ROW_PAD_X: f32 = 8.0;
const GRIP_SLOT_W: f32 = 20.0;
const GRIP_TO_BODY_GAP: f32 = 6.0;
const BODY_TO_CONTROLS_GAP: f32 = 6.0;

const LIFT_THRESHOLD: f32 = 3.0;
const SWAP_HYSTERESIS: f32 = 4.0;
const OVERSHOOT_LIMIT: f32 = 20.0;
const LIFT_SHADOW_MS: f32 = 120.0;
const GLIDE_MS: f32 = 160.0;
const SETTLE_MS: f32 = 180.0;
const EDGE_ZONE: f32 = 28.0;
const EDGE_MAX_SPEED: f32 = 600.0;

pub(super) struct ShareRow<'a, M> {
    pub id: String,
    pub body: Element<'a, M>,
    pub controls: Element<'a, M>,
}

pub(super) struct ShareReorderList<'a, M> {
    row_ids: Vec<String>,
    /// Flat `2 * n` children: `2 * i` = body, `2 * i + 1` = controls.
    children: Vec<Element<'a, M>>,
    reduce_motion: bool,
    on_reorder: Box<dyn Fn(usize, usize) -> M + 'a>,
}

impl<'a, M> ShareReorderList<'a, M> {
    pub(super) fn new(
        rows: Vec<ShareRow<'a, M>>,
        reduce_motion: bool,
        on_reorder: impl Fn(usize, usize) -> M + 'a,
    ) -> Self {
        let mut row_ids = Vec::with_capacity(rows.len());
        let mut children = Vec::with_capacity(rows.len() * 2);
        for row in rows {
            row_ids.push(row.id);
            children.push(row.body);
            children.push(row.controls);
        }
        Self {
            row_ids,
            children,
            reduce_motion,
            on_reorder: Box::new(on_reorder),
        }
    }

    fn row_count(&self) -> usize {
        self.row_ids.len()
    }
}

#[derive(Debug, Clone)]
struct GlideAnim {
    start_offset: f32,
    started_at: Instant,
}

impl GlideAnim {
    fn value(&self, now: Instant, reduce_motion: bool) -> (f32, bool) {
        if reduce_motion || self.start_offset.abs() < 0.05 {
            return (0.0, false);
        }
        let elapsed_ms = now.saturating_duration_since(self.started_at).as_secs_f32() * 1000.0;
        if elapsed_ms >= GLIDE_MS {
            (0.0, false)
        } else {
            let t = (elapsed_ms / GLIDE_MS).clamp(0.0, 1.0);
            let eased = ease_out_cubic(t);
            (self.start_offset * (1.0 - eased), true)
        }
    }
}

#[derive(Debug, Clone)]
enum DragPhase {
    Idle,
    Pending {
        origin_idx: usize,
        row_id: String,
        press_y: f32,
        grab_offset_y: f32,
    },
    Dragging {
        origin_idx: usize,
        current_slot: usize,
        row_id: String,
        grab_offset_y: f32,
        pointer_y: f32,
        lift_started_at: Instant,
        last_frame_at: Instant,
    },
    Settling {
        slot: usize,
        row_id: String,
        start_y: f32,
        target_y: f32,
        started_at: Instant,
    },
}

#[derive(Debug, Default)]
struct ShareReorderState {
    phase: Option<DragPhase>,
    glides: HashMap<String, GlideAnim>,
    prev_order: Vec<String>,
    hovered_grab: Option<usize>,
    scroll_y: f32,
}

impl ShareReorderState {
    fn phase(&self) -> &DragPhase {
        self.phase.as_ref().unwrap_or(&DragPhase::Idle)
    }

    fn set_phase(&mut self, phase: DragPhase) {
        self.phase = Some(phase);
    }

    fn glide_offset(&self, id: &str, now: Instant, reduce_motion: bool) -> f32 {
        self.glides
            .get(id)
            .map_or(0.0, |g| g.value(now, reduce_motion).0)
    }

    fn prune_glides(&mut self, now: Instant, reduce_motion: bool) -> bool {
        self.glides
            .retain(|_, g| g.value(now, reduce_motion).1);
        !self.glides.is_empty()
    }

    fn has_active_animation(&self, now: Instant, reduce_motion: bool) -> bool {
        if !reduce_motion && self.glides.values().any(|g| g.value(now, false).1) {
            return true;
        }
        match self.phase() {
            DragPhase::Dragging { lift_started_at, .. } => {
                !reduce_motion
                    && now.saturating_duration_since(*lift_started_at).as_secs_f32() * 1000.0
                        < LIFT_SHADOW_MS
            }
            DragPhase::Settling { started_at, .. } => {
                !reduce_motion
                    && now.saturating_duration_since(*started_at).as_secs_f32() * 1000.0 < SETTLE_MS
            }
            DragPhase::Idle | DragPhase::Pending { .. } => false,
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn content_height(count: usize) -> f32 {
    if count == 0 {
        PAD_Y * 2.0
    } else {
        PAD_Y * 2.0 + count as f32 * ROW_HEIGHT + count.saturating_sub(1) as f32 * ROW_GAP
    }
}

fn max_scroll(count: usize, viewport_h: f32) -> f32 {
    (content_height(count) - viewport_h).max(0.0)
}

fn slot_content_y(slot: usize) -> f32 {
    PAD_Y + slot as f32 * ROW_PITCH
}

fn visual_slot_for(idx: usize, origin_idx: usize, current_slot: usize) -> usize {
    if idx == origin_idx {
        current_slot
    } else if origin_idx < current_slot && idx > origin_idx && idx <= current_slot {
        idx - 1
    } else if current_slot < origin_idx && idx >= current_slot && idx < origin_idx {
        idx + 1
    } else {
        idx
    }
}

fn clamped_lifted_content_y(
    pointer_y: f32,
    grab_offset_y: f32,
    bounds_y: f32,
    scroll_y: f32,
    count: usize,
) -> f32 {
    let raw = pointer_y - grab_offset_y - bounds_y + scroll_y;
    let min_y = slot_content_y(0) - OVERSHOOT_LIMIT;
    let max_y = slot_content_y(count.saturating_sub(1)) + OVERSHOOT_LIMIT;
    raw.clamp(min_y, max_y)
}

/// Computes the target slot for a dragged row using 4 pt hysteresis around the
/// midpoint between neighboring rows to eliminate boundary flicker.
fn compute_target_slot(lifted_content_y: f32, mut current_slot: usize, count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let center = lifted_content_y + ROW_HEIGHT * 0.5;
    while current_slot + 1 < count {
        let boundary = slot_content_y(current_slot) + ROW_HEIGHT + ROW_GAP * 0.5;
        if center >= boundary + SWAP_HYSTERESIS {
            current_slot += 1;
        } else {
            break;
        }
    }
    while current_slot > 0 {
        let boundary = slot_content_y(current_slot - 1) + ROW_HEIGHT + ROW_GAP * 0.5;
        if center <= boundary - SWAP_HYSTERESIS {
            current_slot -= 1;
        } else {
            break;
        }
    }
    current_slot
}

/// Edge auto-scroll velocity in pt/s inside the 28 pt top/bottom hot zones.
fn edge_scroll_velocity(pointer_y: f32, bounds: Rectangle) -> f32 {
    let top_depth = (bounds.y + EDGE_ZONE - pointer_y).clamp(0.0, EDGE_ZONE);
    if top_depth > 0.0 {
        let ratio = top_depth / EDGE_ZONE;
        return -EDGE_MAX_SPEED * ratio * ratio;
    }
    let bottom_depth = (pointer_y - (bounds.y + bounds.height - EDGE_ZONE)).clamp(0.0, EDGE_ZONE);
    if bottom_depth > 0.0 {
        let ratio = bottom_depth / EDGE_ZONE;
        return EDGE_MAX_SPEED * ratio * ratio;
    }
    0.0
}

fn translate_cursor(cursor: mouse::Cursor, dy: f32) -> mouse::Cursor {
    match cursor {
        mouse::Cursor::Available(p) => mouse::Cursor::Available(Point::new(p.x, p.y - dy)),
        mouse::Cursor::Levitating(p) => mouse::Cursor::Levitating(Point::new(p.x, p.y - dy)),
        mouse::Cursor::Unavailable => mouse::Cursor::Unavailable,
    }
}

fn translate_event(event: &Event, dy: f32) -> Event {
    if dy.abs() < 0.01 {
        return event.clone();
    }
    match event {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(position.x, position.y - dy),
            })
        }
        other => other.clone(),
    }
}

fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::from_rgba(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

fn draw_grip(renderer: &mut Renderer, x: f32, y: f32, color: Color) {
    // Three crisp horizontal rounded pill bars centered inside the 20x40 slot.
    let bar_w = 11.0;
    let bar_h = 1.5;
    let gap = 3.25;
    let total_h = 3.0 * bar_h + 2.0 * gap;
    let bx = x + (GRIP_SLOT_W - bar_w) * 0.5;
    let by = y + (ROW_HEIGHT - total_h) * 0.5;
    for i in 0..3 {
        renderer.fill_quad(
            Quad {
                bounds: Rectangle::new(
                    Point::new(bx, by + i as f32 * (bar_h + gap)),
                    Size::new(bar_w, bar_h),
                ),
                border: iced::border::rounded(0.75),
                ..Quad::default()
            },
            Background::Color(color),
        );
    }
}

impl<M> ShareReorderList<'_, M> {
    fn start_slot_change_glides(
        &self,
        state: &mut ShareReorderState,
        origin_idx: usize,
        old_slot: usize,
        new_slot: usize,
        now: Instant,
    ) {
        if self.reduce_motion || old_slot == new_slot {
            return;
        }
        for (i, id) in self.row_ids.iter().enumerate() {
            if i == origin_idx {
                continue;
            }
            let old_vs = visual_slot_for(i, origin_idx, old_slot);
            let new_vs = visual_slot_for(i, origin_idx, new_slot);
            if old_vs != new_vs {
                let current_offset = state.glide_offset(id, now, false);
                let live_y = slot_content_y(old_vs) + current_offset;
                let next_home_y = slot_content_y(new_vs);
                state.glides.insert(
                    id.clone(),
                    GlideAnim {
                        start_offset: live_y - next_home_y,
                        started_at: now,
                    },
                );
            }
        }
    }

    fn row_visual_dy(&self, state: &ShareReorderState, i: usize, now: Instant) -> f32 {
        let base_slot = match state.phase() {
            DragPhase::Dragging {
                origin_idx,
                current_slot,
                ..
            } => visual_slot_for(i, *origin_idx, *current_slot),
            _ => i,
        };
        let home_y = slot_content_y(i);
        let slot_y = slot_content_y(base_slot);
        let glide = state.glide_offset(&self.row_ids[i], now, self.reduce_motion);
        (slot_y - home_y) + glide - state.scroll_y
    }
}

impl<M> Widget<M, Theme, Renderer> for ShareReorderList<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<ShareReorderState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(ShareReorderState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
        let state = tree.state.downcast_mut::<ShareReorderState>();
        let now = Instant::now();
        if !state.prev_order.is_empty() && state.prev_order != self.row_ids {
            // If rows reordered while Idle (e.g. ▲/▼ buttons), glide the swapped
            // rows smoothly over 160 ms.
            if matches!(state.phase(), DragPhase::Idle) && !self.reduce_motion {
                for (new_idx, id) in self.row_ids.iter().enumerate() {
                    if let Some(old_idx) = state.prev_order.iter().position(|prev| prev == id)
                        && old_idx != new_idx
                    {
                        let current_offset = state.glide_offset(id, now, false);
                        let live_y = slot_content_y(old_idx) + current_offset;
                        let target_y = slot_content_y(new_idx);
                        state.glides.insert(
                            id.clone(),
                            GlideAnim {
                                start_offset: live_y - target_y,
                                started_at: now,
                            },
                        );
                    }
                }
            } else if let DragPhase::Dragging { row_id, .. } | DragPhase::Pending { row_id, .. } =
                state.phase().clone()
            {
                // External list mutation during a drag: cleanly reset to Idle.
                if !self.row_ids.contains(&row_id) {
                    state.set_phase(DragPhase::Idle);
                }
            } else if let DragPhase::Settling { row_id, slot, .. } = state.phase().clone() {
                // Keep settling smooth if the row sits at its settled slot.
                if self.row_ids.get(slot).map(String::as_str) != Some(row_id.as_str()) {
                    state.set_phase(DragPhase::Idle);
                }
            }
        }
        state.prev_order = self.row_ids.clone();
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let count = self.row_count();
        let max_w = limits.max().width;
        let row_w = (max_w - 2.0 * PAD_X).max(0.0);
        let natural_h = content_height(count);
        let viewport_h = natural_h.min(limits.max().height).max(limits.min().height);

        let state = tree.state.downcast_mut::<ShareReorderState>();
        state.scroll_y = state.scroll_y.clamp(0.0, max_scroll(count, viewport_h));

        let mut child_nodes = Vec::with_capacity(self.children.len());
        for i in 0..count {
            let row_y = slot_content_y(i);
            let controls_idx = i * 2 + 1;
            let controls_limits = Limits::new(Size::ZERO, Size::new(row_w, ROW_HEIGHT));
            let controls_node = self.children[controls_idx].as_widget_mut().layout(
                &mut tree.children[controls_idx],
                renderer,
                &controls_limits,
            );
            let controls_size = controls_node.size();
            let controls_x = PAD_X + row_w - ROW_PAD_X - controls_size.width;
            let controls_y = row_y + (ROW_HEIGHT - controls_size.height) * 0.5;
            let controls_node = controls_node.move_to(Point::new(controls_x, controls_y));

            let body_x = PAD_X + ROW_PAD_X + GRIP_SLOT_W + GRIP_TO_BODY_GAP;
            let body_w = (controls_x - BODY_TO_CONTROLS_GAP - body_x).max(0.0);
            let body_idx = i * 2;
            let body_limits = Limits::new(
                Size::new(body_w, 0.0),
                Size::new(body_w, ROW_HEIGHT),
            );
            let body_node = self.children[body_idx].as_widget_mut().layout(
                &mut tree.children[body_idx],
                renderer,
                &body_limits,
            );
            let body_size = body_node.size();
            let body_y = row_y + (ROW_HEIGHT - body_size.height) * 0.5;
            let body_node = body_node.move_to(Point::new(body_x, body_y));

            child_nodes.push(body_node);
            child_nodes.push(controls_node);
        }

        Node::with_children(Size::new(max_w, viewport_h), child_nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let count = self.row_count();
        let max_s = max_scroll(count, bounds.height);
        let now = Instant::now();
        let child_layouts: Vec<Layout<'_>> = layout.children().collect();

        // Advance animations & edge auto-scroll on redraw ticks.
        if let Event::Window(window::Event::RedrawRequested(frame_now)) = event {
            let state = tree.state.downcast_mut::<ShareReorderState>();
            let mut keep_drawing = state.prune_glides(*frame_now, self.reduce_motion);

            let mut auto_scroll_slot_change: Option<(usize, usize, usize)> = None;
            match state.phase.as_mut() {
                Some(DragPhase::Dragging {
                    origin_idx,
                    current_slot,
                    grab_offset_y,
                    pointer_y,
                    lift_started_at,
                    last_frame_at,
                    ..
                }) => {
                    let dt = frame_now
                        .saturating_duration_since(*last_frame_at)
                        .as_secs_f32()
                        .min(0.05);
                    *last_frame_at = *frame_now;
                    if !self.reduce_motion
                        && frame_now
                            .saturating_duration_since(*lift_started_at)
                            .as_secs_f32()
                            * 1000.0
                            < LIFT_SHADOW_MS
                    {
                        keep_drawing = true;
                    }
                    if max_s > 0.0 {
                        let vel = edge_scroll_velocity(*pointer_y, bounds);
                        if vel.abs() > 0.1 {
                            let prev_s = state.scroll_y;
                            state.scroll_y = (state.scroll_y + vel * dt).clamp(0.0, max_s);
                            if (state.scroll_y - prev_s).abs() > 0.01 {
                                keep_drawing = true;
                                let lifted_content_y = clamped_lifted_content_y(
                                    *pointer_y,
                                    *grab_offset_y,
                                    bounds.y,
                                    state.scroll_y,
                                    count,
                                );
                                let next_slot =
                                    compute_target_slot(lifted_content_y, *current_slot, count);
                                if next_slot != *current_slot {
                                    let old_slot = *current_slot;
                                    *current_slot = next_slot;
                                    auto_scroll_slot_change =
                                        Some((*origin_idx, old_slot, next_slot));
                                }
                            }
                        }
                    }
                }
                Some(DragPhase::Settling { started_at, .. }) => {
                    let done = self.reduce_motion
                        || frame_now
                            .saturating_duration_since(*started_at)
                            .as_secs_f32()
                            * 1000.0
                            >= SETTLE_MS;
                    if done {
                        state.set_phase(DragPhase::Idle);
                        shell.request_redraw();
                    } else {
                        keep_drawing = true;
                    }
                }
                _ => {}
            }
            if let Some((origin_idx, old_slot, new_slot)) = auto_scroll_slot_change {
                self.start_slot_change_glides(state, origin_idx, old_slot, new_slot, *frame_now);
                keep_drawing = true;
            }
            if keep_drawing {
                shell.request_redraw();
            }
        }

        // Handle wheel scrolling inside the list viewport.
        if let Event::Mouse(mouse::Event::WheelScrolled { delta }) = event
            && max_s > 0.0
            && cursor.is_over(bounds)
        {
            let dy = match delta {
                mouse::ScrollDelta::Lines { y, .. } => -y * 36.0,
                mouse::ScrollDelta::Pixels { y, .. } => -y,
            };
            let state = tree.state.downcast_mut::<ShareReorderState>();
            let next_scroll = (state.scroll_y + dy).clamp(0.0, max_s);
            if (next_scroll - state.scroll_y).abs() > 0.01 {
                state.scroll_y = next_scroll;
                if let Some(DragPhase::Dragging {
                    origin_idx,
                    current_slot,
                    grab_offset_y,
                    pointer_y,
                    ..
                }) = state.phase.as_mut()
                {
                    let lifted_content_y = clamped_lifted_content_y(
                        *pointer_y,
                        *grab_offset_y,
                        bounds.y,
                        state.scroll_y,
                        count,
                    );
                    let next_slot = compute_target_slot(lifted_content_y, *current_slot, count);
                    if next_slot != *current_slot {
                        let old_slot = *current_slot;
                        let origin = *origin_idx;
                        *current_slot = next_slot;
                        self.start_slot_change_glides(state, origin, old_slot, next_slot, now);
                    }
                }
                shell.request_redraw();
            }
            shell.capture_event();
            return;
        }

        // Escape cancels an active drag without emitting any reorder message.
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        }) = event
        {
            let state = tree.state.downcast_mut::<ShareReorderState>();
            match state.phase().clone() {
                DragPhase::Pending { .. } => {
                    state.set_phase(DragPhase::Idle);
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                DragPhase::Dragging {
                    origin_idx,
                    current_slot,
                    row_id,
                    grab_offset_y,
                    pointer_y,
                    ..
                } => {
                    let lifted_content_y = clamped_lifted_content_y(
                        pointer_y,
                        grab_offset_y,
                        bounds.y,
                        state.scroll_y,
                        count,
                    );
                    let start_y = bounds.y + lifted_content_y - state.scroll_y;
                    let target_y = bounds.y + slot_content_y(origin_idx) - state.scroll_y;
                    self.start_slot_change_glides(state, origin_idx, current_slot, origin_idx, now);
                    if self.reduce_motion {
                        state.set_phase(DragPhase::Idle);
                    } else {
                        state.set_phase(DragPhase::Settling {
                            slot: origin_idx,
                            row_id,
                            start_y,
                            target_y,
                            started_at: now,
                        });
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                _ => {}
            }
        }

        // Active Pending / Dragging pointer handling (zero Prev::view rebuilds!).
        let phase_snapshot = tree.state.downcast_ref::<ShareReorderState>().phase().clone();
        match phase_snapshot {
            DragPhase::Pending {
                origin_idx,
                row_id,
                press_y,
                grab_offset_y,
            } => match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    if (position.y - press_y).abs() >= LIFT_THRESHOLD {
                        let state = tree.state.downcast_mut::<ShareReorderState>();
                        let lifted_content_y = clamped_lifted_content_y(
                            position.y,
                            grab_offset_y,
                            bounds.y,
                            state.scroll_y,
                            count,
                        );
                        let target_slot = compute_target_slot(lifted_content_y, origin_idx, count);
                        state.hovered_grab = None;
                        state.set_phase(DragPhase::Dragging {
                            origin_idx,
                            current_slot: target_slot,
                            row_id,
                            grab_offset_y,
                            pointer_y: position.y,
                            lift_started_at: now,
                            last_frame_at: now,
                        });
                        if target_slot != origin_idx {
                            self.start_slot_change_glides(
                                state,
                                origin_idx,
                                origin_idx,
                                target_slot,
                                now,
                            );
                        }
                        shell.capture_event();
                        shell.request_redraw();
                    }
                    return;
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    let state = tree.state.downcast_mut::<ShareReorderState>();
                    state.set_phase(DragPhase::Idle);
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                _ => return,
            },
            DragPhase::Dragging {
                origin_idx,
                current_slot,
                row_id,
                grab_offset_y,
                pointer_y,
                ..
            } => match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    let state = tree.state.downcast_mut::<ShareReorderState>();
                    let lifted_content_y = clamped_lifted_content_y(
                        position.y,
                        grab_offset_y,
                        bounds.y,
                        state.scroll_y,
                        count,
                    );
                    let next_slot = compute_target_slot(lifted_content_y, current_slot, count);
                    if let Some(DragPhase::Dragging {
                        pointer_y: py,
                        current_slot: slot,
                        ..
                    }) = state.phase.as_mut()
                    {
                        *py = position.y;
                        *slot = next_slot;
                    }
                    if next_slot != current_slot {
                        self.start_slot_change_glides(state, origin_idx, current_slot, next_slot, now);
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    let state = tree.state.downcast_mut::<ShareReorderState>();
                    let lifted_content_y = clamped_lifted_content_y(
                        pointer_y,
                        grab_offset_y,
                        bounds.y,
                        state.scroll_y,
                        count,
                    );
                    let start_y = bounds.y + lifted_content_y - state.scroll_y;
                    let target_y = bounds.y + slot_content_y(current_slot) - state.scroll_y;

                    if origin_idx != current_slot {
                        let mut next_order = self.row_ids.clone();
                        let moved = next_order.remove(origin_idx);
                        next_order.insert(current_slot, moved);
                        state.prev_order = next_order;
                        shell.publish((self.on_reorder)(origin_idx, current_slot));
                    }

                    if self.reduce_motion {
                        state.set_phase(DragPhase::Idle);
                    } else {
                        state.set_phase(DragPhase::Settling {
                            slot: current_slot,
                            row_id,
                            start_y,
                            target_y,
                            started_at: now,
                        });
                    }
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
                _ => return,
            },
            DragPhase::Settling { .. } => {
                // Allow clicks on controls once Idle; keep settle short and crisp.
                if matches!(event, Event::Mouse(mouse::Event::ButtonPressed(_))) {
                    let state = tree.state.downcast_mut::<ShareReorderState>();
                    state.set_phase(DragPhase::Idle);
                } else {
                    return;
                }
            }
            DragPhase::Idle => {}
        }

        // Idle: hit-test controls first so ▲/▼, Remove, and toggles always click cleanly
        // and NEVER start a drag.
        let scroll_y = tree.state.downcast_ref::<ShareReorderState>().scroll_y;
        let row_dys: Vec<f32> = {
            let state = tree.state.downcast_ref::<ShareReorderState>();
            (0..count)
                .map(|i| self.row_visual_dy(state, i, now))
                .collect()
        };

        let mut hit_controls = false;
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && let Some(pos) = cursor.position()
            && bounds.contains(pos)
        {
            for i in 0..count {
                let dy = row_dys[i];
                let ctrl_bounds = child_layouts[i * 2 + 1].bounds();
                let live_ctrl = Rectangle::new(
                    Point::new(ctrl_bounds.x, ctrl_bounds.y + dy),
                    ctrl_bounds.size(),
                );
                if live_ctrl.contains(pos) {
                    hit_controls = true;
                    break;
                }
            }
        }

        // Forward events to child controls (and bodies) with scroll-translated coordinates.
        for (i, &dy) in row_dys.iter().enumerate().take(count) {
            let child_cursor = if cursor.is_over(bounds) {
                translate_cursor(cursor, dy)
            } else {
                mouse::Cursor::Unavailable
            };
            let child_event = translate_event(event, dy);
            let child_viewport = Rectangle::new(
                Point::new(viewport.x, viewport.y - dy),
                viewport.size(),
            );
            let ctrl_idx = i * 2 + 1;
            self.children[ctrl_idx].as_widget_mut().update(
                &mut tree.children[ctrl_idx],
                &child_event,
                child_layouts[ctrl_idx],
                child_cursor,
                renderer,
                clipboard,
                shell,
                &child_viewport,
            );
            if shell.is_event_captured() {
                if tree
                    .state
                    .downcast_ref::<ShareReorderState>()
                    .has_active_animation(now, self.reduce_motion)
                {
                    shell.request_redraw();
                }
                return;
            }
        }

        // Track grab-zone hover tint & initiate Pending drag on grab-zone press.
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            let mut next_hover = None;
            if bounds.contains(*position) && count >= 2 {
                for i in 0..count {
                    let row_top = bounds.y + slot_content_y(i) + row_dys[i] + scroll_y - scroll_y;
                    let ctrl_x = child_layouts[i * 2 + 1].bounds().x;
                    let grab_rect = Rectangle::new(
                        Point::new(bounds.x + PAD_X, row_top),
                        Size::new((ctrl_x - (bounds.x + PAD_X)).max(0.0), ROW_HEIGHT),
                    );
                    if grab_rect.contains(*position) {
                        next_hover = Some(i);
                        break;
                    }
                }
            }
            let state = tree.state.downcast_mut::<ShareReorderState>();
            if state.hovered_grab != next_hover {
                state.hovered_grab = next_hover;
                shell.request_redraw();
            }
        } else if let Event::Mouse(mouse::Event::CursorLeft) = event {
            let state = tree.state.downcast_mut::<ShareReorderState>();
            if state.hovered_grab.take().is_some() {
                shell.request_redraw();
            }
        } else if !hit_controls
            && count >= 2
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && let Some(pos) = cursor.position()
            && bounds.contains(pos)
        {
            for i in 0..count {
                let row_top = bounds.y + slot_content_y(i) + row_dys[i];
                let ctrl_x = child_layouts[i * 2 + 1].bounds().x;
                let grab_rect = Rectangle::new(
                    Point::new(bounds.x + PAD_X, row_top),
                    Size::new((ctrl_x - (bounds.x + PAD_X)).max(0.0), ROW_HEIGHT),
                );
                if grab_rect.contains(pos) {
                    let state = tree.state.downcast_mut::<ShareReorderState>();
                    state.set_phase(DragPhase::Pending {
                        origin_idx: i,
                        row_id: self.row_ids[i].clone(),
                        press_y: pos.y,
                        grab_offset_y: pos.y - row_top,
                    });
                    shell.capture_event();
                    return;
                }
            }
        }

        if tree
            .state
            .downcast_ref::<ShareReorderState>()
            .has_active_animation(now, self.reduce_motion)
        {
            shell.request_redraw();
        }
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
        let bounds = layout.bounds();
        let count = self.row_count();
        let now = Instant::now();
        let state = tree.state.downcast_ref::<ShareReorderState>();
        let scheme = ui::Scheme::of(theme);
        let child_layouts: Vec<Layout<'_>> = layout.children().collect();
        let row_x = bounds.x + PAD_X;
        let row_w = (bounds.width - 2.0 * PAD_X).max(0.0);
        let clip = bounds.intersection(viewport).unwrap_or(bounds);

        // Identify if a row is currently lifted or settling so we draw its empty
        // hollow slot underneath and the row itself LAST in an elevated top layer.
        let lifted: Option<(usize, usize, f32, f32)> = match state.phase() {
            DragPhase::Dragging {
                origin_idx,
                current_slot,
                grab_offset_y,
                pointer_y,
                lift_started_at,
                ..
            } => {
                let lifted_content_y = clamped_lifted_content_y(
                    *pointer_y,
                    *grab_offset_y,
                    bounds.y,
                    state.scroll_y,
                    count,
                );
                let screen_y = bounds.y + lifted_content_y - state.scroll_y;
                let lift_t = if self.reduce_motion {
                    1.0
                } else {
                    let ms = now
                        .saturating_duration_since(*lift_started_at)
                        .as_secs_f32()
                        * 1000.0;
                    ease_out_cubic(ms / LIFT_SHADOW_MS)
                };
                Some((*origin_idx, *current_slot, screen_y, lift_t))
            }
            DragPhase::Settling {
                slot,
                start_y,
                target_y,
                started_at,
                ..
            } => {
                let settle_t = if self.reduce_motion {
                    1.0
                } else {
                    let ms = now.saturating_duration_since(*started_at).as_secs_f32() * 1000.0;
                    ease_out_cubic(ms / SETTLE_MS)
                };
                let screen_y = start_y + (target_y - start_y) * settle_t;
                Some((*slot, *slot, screen_y, 1.0 - settle_t))
            }
            DragPhase::Idle | DragPhase::Pending { .. } => None,
        };

        // 1. Clipped list layer: empty hollow slot + all resting/gliding rows + scrollbar.
        renderer.with_layer(clip, |renderer| {
            let subtle_tint = scheme
                .on_surface
                .scale_alpha(if scheme.dark { 0.06 } else { 0.04 });

            if let Some((_, hollow_slot, _, _)) = lifted {
                let hollow_y = bounds.y + slot_content_y(hollow_slot) - state.scroll_y;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(row_x + 2.0, hollow_y),
                            Size::new((row_w - 4.0).max(0.0), ROW_HEIGHT),
                        ),
                        border: iced::border::rounded(10.0),
                        ..Quad::default()
                    },
                    Background::Color(subtle_tint),
                );
            }

            for i in 0..count {
                if lifted.is_some_and(|(idx, _, _, _)| idx == i) {
                    continue;
                }
                let dy = self.row_visual_dy(state, i, now);
                let live_y = bounds.y + slot_content_y(i) + dy;
                if live_y + ROW_HEIGHT < clip.y - 2.0 || live_y > clip.y + clip.height + 2.0 {
                    continue;
                }
                if lifted.is_none() && state.hovered_grab == Some(i) {
                    renderer.fill_quad(
                        Quad {
                            bounds: Rectangle::new(
                                Point::new(row_x, live_y),
                                Size::new(row_w, ROW_HEIGHT),
                            ),
                            border: iced::border::rounded(10.0),
                            ..Quad::default()
                        },
                        Background::Color(subtle_tint),
                    );
                }
                draw_grip(renderer, row_x + ROW_PAD_X, live_y, scheme.hint);

                let child_cursor = if lifted.is_none() && cursor.is_over(bounds) {
                    translate_cursor(cursor, dy)
                } else {
                    mouse::Cursor::Unavailable
                };
                let child_clip = Rectangle::new(
                    Point::new(clip.x, clip.y - dy),
                    clip.size(),
                );
                renderer.with_translation(Vector::new(0.0, dy), |renderer| {
                    for child_idx in [i * 2, i * 2 + 1] {
                        self.children[child_idx].as_widget().draw(
                            &tree.children[child_idx],
                            renderer,
                            theme,
                            style,
                            child_layouts[child_idx],
                            child_cursor,
                            &child_clip,
                        );
                    }
                });
            }

            // Sleek macOS-style scroll indicator when the app list overflows.
            let max_s = max_scroll(count, bounds.height);
            if max_s > 0.0 {
                let total_h = content_height(count);
                let track_h = (bounds.height - 12.0).max(20.0);
                let thumb_h = ((bounds.height / total_h) * track_h).clamp(24.0, track_h);
                let ratio = (state.scroll_y / max_s).clamp(0.0, 1.0);
                let thumb_y = bounds.y + 6.0 + ratio * (track_h - thumb_h);
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(bounds.x + bounds.width - 6.0, thumb_y),
                            Size::new(3.5, thumb_h),
                        ),
                        border: iced::border::rounded(2.0),
                        ..Quad::default()
                    },
                    Background::Color(scheme.on_surface.scale_alpha(0.24)),
                );
            }
        });

        // 2. Elevated top layer for the lifted/settling row (expanded by 24 pt so
        //    the drop shadow never clips and the row always floats above siblings).
        if let Some((idx, _, screen_y, lift_t)) = lifted
            && idx < count
        {
            let expanded = Rectangle::new(
                Point::new(bounds.x - 24.0, bounds.y - 24.0),
                Size::new(bounds.width + 48.0, bounds.height + 48.0),
            );
            let home_screen_y = bounds.y + slot_content_y(idx);
            let dy = screen_y - home_screen_y;
            let shadow_alpha = (if scheme.dark { 0.50 } else { 0.18 }) * lift_t;

            renderer.with_layer(expanded, |renderer| {
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(row_x, screen_y),
                            Size::new(row_w, ROW_HEIGHT),
                        ),
                        border: iced::border::rounded(10.0)
                            .width(if lift_t > 0.01 { 1.0 } else { 0.0 })
                            .color(scheme.outline_variant.scale_alpha(lift_t)),
                        shadow: Shadow {
                            color: Color::from_rgba(0.0, 0.0, 0.0, shadow_alpha),
                            offset: Vector::new(0.0, 6.0 * lift_t),
                            blur_radius: 18.0 * lift_t,
                        },
                        ..Quad::default()
                    },
                    Background::Color(scheme.menu),
                );

                let grip_color = mix_color(scheme.hint, scheme.primary, lift_t);
                draw_grip(renderer, row_x + ROW_PAD_X, screen_y, grip_color);

                let child_clip = Rectangle::new(
                    Point::new(expanded.x, expanded.y - dy),
                    expanded.size(),
                );
                renderer.with_translation(Vector::new(0.0, dy), |renderer| {
                    for child_idx in [idx * 2, idx * 2 + 1] {
                        self.children[child_idx].as_widget().draw(
                            &tree.children[child_idx],
                            renderer,
                            theme,
                            style,
                            child_layouts[child_idx],
                            mouse::Cursor::Unavailable,
                            &child_clip,
                        );
                    }
                });
            });
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<ShareReorderState>();
        match state.phase() {
            DragPhase::Dragging { .. } => return mouse::Interaction::Grabbing,
            DragPhase::Pending { .. } | DragPhase::Settling { .. } => {
                return mouse::Interaction::Grab;
            }
            DragPhase::Idle => {}
        }
        let bounds = layout.bounds();
        if !cursor.is_over(bounds) {
            return mouse::Interaction::None;
        }
        let now = Instant::now();
        let child_layouts: Vec<Layout<'_>> = layout.children().collect();
        for i in 0..self.row_count() {
            let dy = self.row_visual_dy(state, i, now);
            let child_cursor = translate_cursor(cursor, dy);
            let child_viewport = Rectangle::new(
                Point::new(viewport.x, viewport.y - dy),
                viewport.size(),
            );
            let ctrl_idx = i * 2 + 1;
            let interaction = self.children[ctrl_idx].as_widget().mouse_interaction(
                &tree.children[ctrl_idx],
                child_layouts[ctrl_idx],
                child_cursor,
                &child_viewport,
                renderer,
            );
            if interaction != mouse::Interaction::None {
                return interaction;
            }
        }
        if state.hovered_grab.is_some() {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layouts: Vec<Layout<'_>> = layout.children().collect();
        for (i, child) in self.children.iter_mut().enumerate() {
            child
                .as_widget_mut()
                .operate(&mut tree.children[i], child_layouts[i], renderer, operation);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let state = tree.state.downcast_ref::<ShareReorderState>();
        if !matches!(state.phase(), DragPhase::Idle) {
            return None;
        }
        let now = Instant::now();
        let count = self.row_count();
        let row_dys: Vec<f32> = (0..count)
            .map(|i| self.row_visual_dy(state, i, now))
            .collect();
        let child_layouts: Vec<Layout<'b>> = layout.children().collect();
        let overlays: Vec<overlay::Element<'b, M, Theme, Renderer>> = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(child_layouts)
            .enumerate()
            .filter_map(|(idx, ((child, child_tree), child_layout))| {
                let dy = row_dys[idx / 2];
                child.as_widget_mut().overlay(
                    child_tree,
                    child_layout,
                    renderer,
                    viewport,
                    translation + Vector::new(0.0, dy),
                )
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

impl<'a, M: 'a> From<ShareReorderList<'a, M>> for Element<'a, M> {
    fn from(list: ShareReorderList<'a, M>) -> Self {
        Element::new(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::renderer::Headless;
    use iced::widget::{button, text};
    use iced_runtime::user_interface::{Cache, UserInterface};

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Msg {
        Reorder(usize, usize),
        Clicked(usize),
    }

    fn make_list<'a>(ids: &[&str], reduce_motion: bool) -> Element<'a, Msg> {
        let rows = ids
            .iter()
            .enumerate()
            .map(|(i, id)| ShareRow {
                id: (*id).to_owned(),
                body: text((*id).to_owned()).size(13.5).into(),
                controls: button(text("Up"))
                    .width(44)
                    .height(24)
                    .on_press(Msg::Clicked(i))
                    .into(),
            })
            .collect();
        ShareReorderList::new(rows, reduce_motion, Msg::Reorder).into()
    }

    fn build_ui(
        ids: &[&str],
        cache: Cache,
        renderer: &mut Renderer,
        size: Size,
    ) -> UserInterface<'static, Msg, Theme, Renderer> {
        UserInterface::build(make_list(ids, false), size, cache, renderer)
    }

    #[test]
    fn share_reorder_button_clicks_never_drag_and_drag_emits_once_on_release_and_zero_on_esc() {
        let ids = ["airdrop", "mail", "messages"];
        let size = Size::new(440.0, 200.0);
        let mut renderer = iced::futures::executor::block_on(Renderer::new(
            ui::font::TEXT,
            iced::Pixels(14.0),
            Some("tiny-skia"),
        ))
        .unwrap();
        let mut clipboard = iced::advanced::clipboard::Null;
        let mut cache = Cache::default();

        // 1. Pressing on a right-side button clicks cleanly and NEVER starts a drag.
        {
            let mut ui = build_ui(&ids, cache, &mut renderer, size);
            let mut messages = Vec::new();
            let btn_pos = Point::new(400.0, PAD_Y + 20.0);
            let (_, _) = ui.update(
                &[
                    Event::Mouse(mouse::Event::CursorMoved { position: btn_pos }),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    Event::Mouse(mouse::Event::CursorMoved {
                        position: Point::new(400.0, PAD_Y + 70.0),
                    }),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                ],
                mouse::Cursor::Available(btn_pos),
                &mut renderer,
                &mut clipboard,
                &mut messages,
            );
            assert!(
                !messages.iter().any(|m| matches!(m, Msg::Reorder(_, _))),
                "pressing a control button must never trigger a drag reorder: {messages:?}"
            );
            cache = ui.into_cache();
        }

        // 2. Dragging across rows emits ZERO messages while moving, and EXACTLY ONE
        //    Reorder(0, 2) message on release.
        {
            let mut ui = build_ui(&ids, cache, &mut renderer, size);
            let start = Point::new(100.0, PAD_Y + 20.0);
            let mid = Point::new(100.0, PAD_Y + 20.0 + ROW_PITCH);
            let end = Point::new(100.0, PAD_Y + 20.0 + ROW_PITCH * 2.0);

            let mut move_msgs = Vec::new();
            let _ = ui.update(
                &[
                    Event::Mouse(mouse::Event::CursorMoved { position: start }),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                ],
                mouse::Cursor::Available(start),
                &mut renderer,
                &mut clipboard,
                &mut move_msgs,
            );
            let _ = ui.update(
                &[Event::Mouse(mouse::Event::CursorMoved { position: mid })],
                mouse::Cursor::Available(mid),
                &mut renderer,
                &mut clipboard,
                &mut move_msgs,
            );
            let _ = ui.update(
                &[Event::Mouse(mouse::Event::CursorMoved { position: end })],
                mouse::Cursor::Available(end),
                &mut renderer,
                &mut clipboard,
                &mut move_msgs,
            );
            assert!(
                move_msgs.is_empty(),
                "moving during drag must emit ZERO app messages: {move_msgs:?}"
            );

            let mut release_msgs = Vec::new();
            let _ = ui.update(
                &[Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))],
                mouse::Cursor::Available(end),
                &mut renderer,
                &mut clipboard,
                &mut release_msgs,
            );
            assert_eq!(
                release_msgs,
                vec![Msg::Reorder(0, 2)],
                "release must emit exactly one Reorder(0, 2) message"
            );
            cache = ui.into_cache();
        }

        // 3. Pressing Esc during a drag cancels cleanly and emits ZERO messages.
        {
            let mut ui = build_ui(&ids, Cache::default(), &mut renderer, size);
            let start = Point::new(100.0, PAD_Y + 20.0);
            let dragged = Point::new(100.0, PAD_Y + 20.0 + ROW_PITCH * 2.0);
            let mut msgs = Vec::new();
            let _ = ui.update(
                &[
                    Event::Mouse(mouse::Event::CursorMoved { position: start }),
                    Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                ],
                mouse::Cursor::Available(start),
                &mut renderer,
                &mut clipboard,
                &mut msgs,
            );
            let _ = ui.update(
                &[
                    Event::Mouse(mouse::Event::CursorMoved { position: dragged }),
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(keyboard::key::Named::Escape),
                        modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                        physical_key: keyboard::key::Physical::Code(
                            keyboard::key::Code::Escape,
                        ),
                        location: keyboard::Location::Standard,
                        modifiers: keyboard::Modifiers::empty(),
                        text: None,
                        repeat: false,
                    }),
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                ],
                mouse::Cursor::Available(dragged),
                &mut renderer,
                &mut clipboard,
                &mut msgs,
            );
            assert!(
                msgs.is_empty(),
                "Esc during drag must cancel cleanly and emit ZERO messages: {msgs:?}"
            );
            let _ = cache;
        }
    }

    #[test]
    fn edge_scroll_velocity_and_hysteresis_match_spec() {
        let bounds = Rectangle::new(Point::new(0.0, 100.0), Size::new(440.0, 300.0));
        assert_eq!(edge_scroll_velocity(250.0, bounds), 0.0);
        // Halfway into top 28 pt hot zone -> -600 * 0.25 = -150 pt/s
        assert!((edge_scroll_velocity(114.0, bounds) + 150.0).abs() < 0.01);
        // At bottom edge -> +600 pt/s
        assert!((edge_scroll_velocity(400.0, bounds) - 600.0).abs() < 0.01);

        // 4 pt hysteresis around slot 0/1 boundary (y = 8 + 40 + 2 = 50 -> center 50)
        // Center = 53 (< 54) stays at 0; center = 54.5 advances to 1.
        assert_eq!(compute_target_slot(33.0, 0, 3), 0);
        assert_eq!(compute_target_slot(34.5, 0, 3), 1);
        // Once at 1, moving back slightly to center = 47 (> 46) stays at 1; center = 45.5 returns to 0.
        assert_eq!(compute_target_slot(27.0, 1, 3), 1);
        assert_eq!(compute_target_slot(25.5, 1, 3), 0);
    }
}
