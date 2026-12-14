//! A circle swipe cuts ink and optionally selected-text annotations.
#[path = "circle_text.rs"]
mod text;
use std::collections::HashMap;

use iced::Task;
use prev_pdf::annotation::{Annotation, Kind};
use prev_pdf::geometry::{Point, Rect};
use prev_store::settings::EraserMode;

use super::{PdfMessage, PdfViewer, Tool, markup};

#[derive(Clone)]
pub(super) struct CircleSwipe {
    pub last: Point,
    pub radius: f32,
    cut: Option<Cut>,
    group: Option<u64>,
    // A later pointer sample may revisit a cut before the document worker
    // has sent the new page snapshot back. Continue from its sent geometry.
    sent: HashMap<usize, HashMap<String, Option<Annotation>>>,
}

impl CircleSwipe {
    pub fn new(last: Point, radius: f32) -> Self {
        Self {
            last,
            radius,
            cut: None,
            group: None,
            sent: HashMap::new(),
        }
    }
}

#[derive(Clone)]
struct Cut {
    page: usize,
    before: Annotation,
    after: Option<Annotation>,
}

#[derive(Debug, Clone)]
pub(super) struct CirclePaint {
    pub after: Option<Annotation>,
    pub order: Option<u64>,
}

#[derive(Debug, PartialEq)]
enum Result {
    Unchanged,
    Trimmed(Box<Annotation>),
    Removed,
}

impl PdfViewer {
    pub fn circle_eraser_radius(&self) -> Option<f32> {
        if self.edit.tool != Tool::Eraser || self.edit.tools.eraser_mode != EraserMode::Circle {
            return None;
        }
        Some(self.edit.circle.as_ref().map_or_else(
            || {
                let diameter =
                    (self.edit.tools.eraser_size.diameter() * self.layout.zoom).clamp(8.0, 120.0);
                diameter / 2.0
            },
            |swipe| swipe.radius / self.points_per_pixel(),
        ))
    }

    pub fn circle_erasing(&self) -> bool {
        self.edit.circle.is_some()
    }

    pub fn object_erasing(&self) -> bool {
        matches!(self.edit.drag, Some(super::Drag::Erase { .. }))
    }

    pub fn eraser_active(&self) -> bool {
        self.circle_erasing() || self.object_erasing()
    }

    pub(in crate::pdf) fn circle_edit_owed(&self) -> bool {
        self.edit
            .circle
            .as_ref()
            .is_some_and(|swipe| swipe.cut.is_some())
    }

    pub(super) fn circle_segment(&mut self, point: Point) -> Task<PdfMessage> {
        let Some(mut swipe) = self.edit.circle.take() else {
            return Task::none();
        };
        let previous = std::mem::replace(&mut swipe.last, point);
        let visible = Rect::new(
            self.view.x,
            self.view.y,
            self.view.right(),
            self.view.bottom(),
        );
        let mut tasks = Vec::new();
        if !self.page_change_pending()
            && let Some((a, b)) = markup::clip_segment(visible, previous, point)
        {
            for page in self.layout.visible_pages(&self.view) {
                let size = self.info.page_sizes[page];
                let Some((a, b)) = markup::clip_segment(
                    Rect::new(0.0, 0.0, size.width, size.height),
                    self.page_point(page, a.x, a.y),
                    self.page_point(page, b.x, b.y),
                ) else {
                    continue;
                };
                let make_cut = |annotation: &Annotation| trim(annotation, a, b, swipe.radius);
                if let Some(cut) = &mut swipe.cut
                    && cut.page == page
                    && let Some(after) = &cut.after
                {
                    let mut changed = false;
                    match make_cut(after) {
                        Result::Unchanged => {}
                        Result::Trimmed(survivors) => {
                            cut.after = Some(*survivors);
                            changed = true;
                        }
                        Result::Removed => {
                            cut.after = None;
                            changed = true;
                        }
                    }
                    if changed {
                        tasks.push(self.paint_circle_cut(cut));
                    }
                }
                let hits: Vec<_> = self
                    .markup
                    .get(&page)
                    .into_iter()
                    .flat_map(|data| &data.annotations)
                    .filter(|annotation| {
                        (matches!(annotation.kind, Kind::Ink(_))
                            || !self.edit.image_mode
                                && self.edit.tools.erase_highlights
                                && matches!(annotation.kind, Kind::Markup { .. }))
                            && !swipe.cut.as_ref().is_some_and(|cut| {
                                cut.page == page && cut.before.id == annotation.id
                            })
                    })
                    .filter_map(|snapshot| {
                        let before = match swipe
                            .sent
                            .get(&page)
                            .and_then(|sent| sent.get(&snapshot.id))
                        {
                            Some(latest) => latest.as_ref()?,
                            None if self.pending_erase(page, &snapshot.id) => return None,
                            None => snapshot,
                        };
                        let after = match make_cut(before) {
                            Result::Unchanged => return None,
                            Result::Trimmed(survivors) => Some(*survivors),
                            Result::Removed => None,
                        };
                        Some(Cut {
                            page,
                            before: before.clone(),
                            after,
                        })
                    })
                    .collect();
                for hit in hits {
                    if let Some(previous) = swipe.cut.take() {
                        if !self.edit.image_mode {
                            swipe
                                .sent
                                .entry(previous.page)
                                .or_default()
                                .insert(previous.before.id.clone(), previous.after.clone());
                        }
                        tasks.push(self.commit_circle_cut(previous, &mut swipe.group));
                    }
                    tasks.push(self.lift_background_only(hit.page, &hit.before));
                    tasks.push(self.paint_circle_cut(&hit));
                    swipe.cut = Some(hit);
                }
            }
        }
        self.edit.circle = Some(swipe);
        Task::batch(tasks)
    }

    fn paint_circle_cut(&mut self, cut: &Cut) -> Task<PdfMessage> {
        if let Some(lift) = self.edit.lift.as_mut()
            && lift.page == cut.page
            && lift.id == cut.before.id
        {
            lift.circle = Some(CirclePaint {
                after: cut.after.clone(),
                order: None,
            });
            if cut
                .after
                .as_ref()
                .is_some_and(|a| matches!(a.kind, Kind::Markup { .. }))
            {
                return self.request_draft();
            }
        }
        Task::none()
    }

    fn commit_circle_cut(&mut self, cut: Cut, group: &mut Option<u64>) -> Task<PdfMessage> {
        let page = cut.page;
        let id = cut.before.id.clone();
        let order = self.edit.history.next_edit();
        if let Some(lift) = self.edit.lift.as_mut()
            && lift.page == page
            && lift.id == id
            && let Some(paint) = &mut lift.circle
        {
            paint.order = Some(order);
            lift.placed = Some(cut.before.rect);
        }
        if !self.edit.image_mode {
            let group = *group.get_or_insert(self.edit.history.recorded());
            self.edit.history.resume_group(group);
        }
        let task = if let Some(after) = cut.after {
            self.change_erased_geometry(page, cut.before, after)
        } else {
            self.remove_id(page, id)
        };
        if !self.edit.image_mode {
            self.edit.history.end_group();
        }
        task
    }

    pub(in crate::pdf) fn finish_circle_erase(&mut self) -> Task<PdfMessage> {
        let Some(mut swipe) = self.edit.circle.take() else {
            return Task::none();
        };
        swipe.cut.map_or_else(Task::none, |cut| {
            self.commit_circle_cut(cut, &mut swipe.group)
        })
    }

    pub fn circle_lift(
        &self,
        page: usize,
    ) -> Option<(&super::ImageHandle, Rect, Option<&Annotation>)> {
        let lift = self.edit.lift.as_ref().filter(|lift| lift.page == page)?;
        let paint = lift.circle.as_ref()?;
        if let Some(after) = &paint.after
            && matches!(after.kind, Kind::Markup { .. })
        {
            // The native draft includes the text underneath: PDF Multiply
            // blending cannot be reproduced by painting a translucent quad.
            let draft = lift.draft.as_ref()?;
            return Some((&draft.image, draft.area, Some(&draft.shape)));
        }
        let (background, _) = lift.images.as_ref()?;
        Some((background, lift.area, paint.after.as_ref()))
    }
}

fn trim(annotation: &Annotation, a: Point, b: Point, radius: f32) -> Result {
    if let Kind::Markup { style, quads } = &annotation.kind {
        return text::trim(annotation, *style, quads, a, b, radius);
    }
    let Kind::Ink(strokes) = &annotation.kind else {
        return Result::Unchanged;
    };
    let half_width = annotation.style.line_width.max(0.0) / 2.0;
    let reach = radius + half_width;
    if markup::clip_segment(markup::expand(annotation.rect, reach), a, b).is_none() {
        return Result::Unchanged;
    }
    let mut changed = false;
    let mut kept = Vec::new();
    for stroke in strokes {
        match cut_stroke(stroke, a, b, reach) {
            None => kept.push(stroke.clone()),
            Some(pieces) => {
                changed = true;
                kept.extend(pieces);
            }
        }
    }
    if !changed {
        return Result::Unchanged;
    }
    kept.retain(|stroke| !stroke.is_empty());
    if kept.is_empty() {
        return Result::Removed;
    }
    for stroke in &mut kept {
        if stroke.len() == 1 {
            stroke.push(stroke[0]);
        }
    }
    let inner = kept
        .iter()
        .map(|stroke| markup::bounds(stroke))
        .reduce(|a, b| a.union(&b))
        .unwrap();
    let mut after = annotation.clone();
    after.kind = Kind::Ink(kept);
    after.rect = markup::expand(inner, half_width + 1.0);
    Result::Trimmed(Box::new(after))
}

/// None means the original polyline is untouched, even if it is short.
fn cut_stroke(points: &[Point], a: Point, b: Point, radius: f32) -> Option<Vec<Vec<Point>>> {
    let distance = |point| distance_squared(point, a, b);
    let threshold = f64::from(radius).powi(2);
    if let [dot] = points {
        return (distance(*dot) <= threshold).then(Vec::new);
    }
    if let Some(first) = points.first()
        && points.iter().all(|point| point == first)
    {
        return (distance(*first) <= threshold).then(Vec::new);
    }
    let mut changed = false;
    let mut kept = Vec::new();
    let mut strand = Vec::new();
    for pair in points.windows(2) {
        let [from, to] = [pair[0], pair[1]];
        let push = |strand: &mut Vec<Point>, point| {
            if strand.last() != Some(&point) {
                strand.push(point);
            }
        };
        let piece = |t| interpolate(from, to, t);
        if let Some((enter, leave)) = crossing(from, to, a, b, threshold) {
            changed = true;
            if enter > 0.0 {
                push(&mut strand, from);
                push(&mut strand, piece(enter));
            }
            finish_strand(&mut strand, &mut kept);
            if leave < 1.0 {
                push(&mut strand, piece(leave));
                push(&mut strand, to);
            }
        } else {
            push(&mut strand, from);
            push(&mut strand, to);
        }
    }
    finish_strand(&mut strand, &mut kept);
    changed.then_some(kept)
}

fn finish_strand(strand: &mut Vec<Point>, kept: &mut Vec<Vec<Point>>) {
    let length = strand
        .windows(2)
        .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y))
        .sum::<f32>();
    if length >= 0.5 {
        kept.push(std::mem::take(strand));
    } else {
        strand.clear();
    }
}

fn interpolate(a: Point, b: Point, t: f64) -> Point {
    let interpolate = |a: f32, b: f32| (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as f32;
    Point::new(interpolate(a.x, b.x), interpolate(a.y, b.y))
}

fn distance_squared(point: Point, a: Point, b: Point) -> f64 {
    distance_xy(f64::from(point.x), f64::from(point.y), a, b)
}

fn distance_xy(x: f64, y: f64, a: Point, b: Point) -> f64 {
    let (x, y) = (x - f64::from(a.x), y - f64::from(a.y));
    let (dx, dy) = (
        f64::from(b.x) - f64::from(a.x),
        f64::from(b.y) - f64::from(a.y),
    );
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 {
        ((x * dx + y * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x - t * dx).powi(2) + (y - t * dy).powi(2)
}

fn crossing(from: Point, to: Point, a: Point, b: Point, threshold: f64) -> Option<(f64, f64)> {
    let radius = threshold.sqrt() as f32;
    let sweep = markup::expand(markup::normalized(a, b), radius);
    markup::clip_segment(sweep, from, to)?;
    let x = f64::from(from.x);
    let y = f64::from(from.y);
    let dx = f64::from(to.x) - x;
    let dy = f64::from(to.y) - y;
    let d = |t| distance_xy(x + dx * t, y + dy * t, a, b);
    let d0 = d(0.0);
    let d1 = d(1.0);
    // Distance squared to a line segment is convex along `from..to`, so if both
    // endpoints are already inside the eraser reach, the entire segment is cut.
    if d0 <= threshold && d1 <= threshold {
        return Some((0.0, 1.0));
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let delta = (high - low) / 3.0;
        let (left, right) = (low + delta, high - delta);
        if d(left) < d(right) {
            high = right;
        } else {
            low = left;
        }
    }
    let middle = (low + high) / 2.0;
    if d(middle) >= threshold {
        return None;
    }
    let boundary = |mut outside, mut inside| {
        for _ in 0..18 {
            let t = (outside + inside) / 2.0;
            if d(t) > threshold {
                outside = t;
            } else {
                inside = t;
            }
        }
        outside
    };
    let enter = if d0 <= threshold {
        0.0
    } else {
        boundary(0.0, middle)
    };
    let leave = if d1 <= threshold {
        1.0
    } else {
        boundary(1.0, middle)
    };
    Some((enter, leave))
}

#[cfg(test)]
mod tests {
    use super::*;
    use prev_pdf::annotation::Style;

    fn line() -> Annotation {
        Annotation::new(
            "line",
            Kind::Ink(vec![vec![Point::new(0.0, 50.0), Point::new(100.0, 50.0)]]),
            Rect::new(-1.0, 49.0, 101.0, 51.0),
        )
    }

    #[test]
    fn cuts_fast_swipes_between_pointer_samples() {
        let old = line();
        let Result::Trimmed(new) = trim(&old, Point::new(50.0, 0.0), Point::new(50.0, 100.0), 12.0)
        else {
            panic!("stroke should split")
        };
        let Kind::Ink(strokes) = new.kind else {
            unreachable!()
        };
        assert_eq!(new.id, old.id);
        assert_eq!(new.style, old.style);
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[0][0], Point::new(0.0, 50.0));
        assert_eq!(strokes[1][1], Point::new(100.0, 50.0));
        assert!((strokes[0][1].x - 37.0).abs() < 0.001);
        assert!((strokes[1][0].x - 63.0).abs() < 0.001);
        assert_eq!(new.rect, Rect::new(-2.0, 48.0, 102.0, 52.0));
    }

    #[test]
    fn full_erase_leaves_non_ink_untouched() {
        let a = Point::new(0.0, 50.0);
        let b = Point::new(100.0, 50.0);
        let line = line();
        assert_eq!(trim(&line, a, b, 22.0), Result::Removed);
        for kind in [Kind::Note, Kind::FreeText, Kind::Square] {
            let a_mark = Annotation {
                kind,
                ..line.clone()
            };
            assert_eq!(trim(&a_mark, a, b, 22.0), Result::Unchanged);
        }
    }

    #[test]
    fn keeps_an_untouched_dot_and_drops_a_cut_speck() {
        let a = Point::new(11.6, 50.0);
        let mark = Annotation {
            kind: Kind::Ink(vec![
                vec![Point::new(50.0, 60.0)],
                vec![Point::new(0.0, 50.0), Point::new(30.0, 50.0)],
            ]),
            style: Style {
                line_width: 2.0,
                ..Style::default()
            },
            ..line()
        };
        let Result::Trimmed(new) = trim(&mark, a, a, 10.2) else {
            panic!("some ink should survive")
        };
        let Kind::Ink(strokes) = new.kind else {
            unreachable!()
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[0], vec![Point::new(50.0, 60.0); 2]);
        assert!(strokes[1][0].x >= 22.8);
    }
}
