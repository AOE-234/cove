//! A Laser that holds still, for the picture tests: its dot, wake and trail
//! as they are at one moment.
use super::*;

#[derive(Debug, Clone)]
pub(super) struct Demo {
    pub dot: Option<Point>,
    pub trail: Trail,
    pub wake: Vec<(Point, Instant)>,
    pub now: Instant,
}

/// `points` as a pointer passed them, evenly, over the `span_ms` before `now`.
fn passed(points: &[Point], span_ms: f32, now: Instant) -> Vec<(Point, Instant)> {
    let last = points.len().saturating_sub(1);
    points
        .iter()
        .enumerate()
        .map(|(i, &point)| {
            let ago = if last == 0 {
                0.0
            } else {
                1.0 - i as f32 / last as f32
            };
            let ago = Duration::from_millis((ago * span_ms).round() as u64);
            (point, now.checked_sub(ago).unwrap_or(now))
        })
        .collect()
}

impl LaserState {
    /// A trail through `points`, with the dot and its wake at the end.
    pub fn set_demo_trail(&mut self, points: Vec<Point>) {
        self.active = true;
        self.tail = true;
        self.clear_trail();
        let now = Instant::now();
        let span_ms = (self.trail_lifetime().as_millis() as f32 * 0.72).max(200.0);
        let mut trail = Trail::default();
        if !points.is_empty() {
            trail.strokes.push_back(passed(&points, span_ms, now));
        }
        self.demo = Some(Demo {
            dot: points.last().copied(),
            trail,
            wake: passed(&points[points.len().saturating_sub(8)..], 140.0, now),
            now,
        });
    }

    /// A dot with no trail: at rest, or with a wake through `wake_points`.
    pub fn set_demo_dot(&mut self, pos: Point, wake_points: Vec<Point>) {
        self.active = true;
        self.tail = false;
        self.clear_trail();
        let now = Instant::now();
        self.demo = Some(Demo {
            dot: Some(pos),
            trail: Trail::default(),
            wake: passed(&wake_points, 140.0, now),
            now,
        });
    }

    /// Adds to a trail sent as messages. The Laser takes its strokes straight
    /// from the pointer; only the app's tests send them.
    pub(super) fn demo_stroke(&mut self, pos: Point, new_stroke: bool) {
        if self.tail {
            let now = Instant::now();
            self.demo
                .get_or_insert_with(|| Demo {
                    dot: None,
                    trail: Trail::default(),
                    wake: Vec::new(),
                    now,
                })
                .trail
                .push(pos, now, new_stroke);
        }
    }

    pub fn trail_len(&self) -> usize {
        self.demo.as_ref().map_or(0, |demo| demo.trail.len())
    }
}
