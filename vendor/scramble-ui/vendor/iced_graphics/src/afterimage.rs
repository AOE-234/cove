//! Fade a group of drawings, and draw again what a closed element last drew.
//!
//! Cove's movements never hold back what the app does: a menu is gone from
//! the widget tree the moment it closes. What fades is its picture. While an
//! element is shown its drawing is noted with [`record`]; once it is gone the
//! [`Picture`] is drawn again, weaker each frame, with nothing under the
//! pointer to press.
//!
//! The renderers apply [`alpha`] to every primitive as it is recorded, so a
//! group fades without a texture of its own.
use crate::core::{
    Background, Color, Image, Point, Rectangle, Text, Transformation,
    renderer::Quad,
};
use crate::text::Paragraph;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

thread_local! {
    static ALPHA: Cell<f32> = const { Cell::new(1.0) };
    static RECORDING: RefCell<Vec<Vec<Op>>> = const { RefCell::new(Vec::new()) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static GEOMETRY: RefCell<Option<Rc<dyn Any>>> = const { RefCell::new(None) };
}

/// One drawing call, as the renderer was given it.
#[derive(Clone)]
#[allow(missing_docs)]
pub enum Op {
    StartLayer(Rectangle),
    EndLayer,
    StartTransformation(Transformation),
    EndTransformation,
    Quad(Quad, Background),
    Paragraph(Paragraph, Point, Color, Rectangle),
    Text(Text, Point, Color, Rectangle),
    Image(Image, Rectangle, Rectangle),
    /// Canvas drawings, in the renderer's own form. See [`geometry`].
    Geometry(Rc<dyn Any>),
}

/// What an element drew, cheap to clone and to drop.
#[derive(Clone, Default)]
pub struct Picture(Rc<[Op]>);

impl Picture {
    /// The calls, in order.
    pub fn ops(&self) -> &[Op] {
        &self.0
    }

    /// Whether nothing was drawn.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({} ops)", self.0.len())
    }
}

/// How strongly what is drawn now shows, from 0 to 1.
pub fn alpha() -> f32 {
    ALPHA.get()
}

/// Runs `draw` with everything in it at `alpha` of its strength.
pub fn with_alpha<T>(alpha: f32, draw: impl FnOnce() -> T) -> T {
    let before = ALPHA.get();
    ALPHA.set(before * alpha.clamp(0.0, 1.0));
    let result = draw();
    ALPHA.set(before);
    result
}

/// Runs `draw`, noting what it draws.
pub fn record(draw: impl FnOnce()) -> Picture {
    RECORDING.with_borrow_mut(|stack| stack.push(Vec::new()));
    ACTIVE.set(true);
    draw();
    let ops = RECORDING.with_borrow_mut(|stack| {
        let ops = stack.pop().unwrap_or_default();
        // An outer recording keeps what an inner one saw.
        if let Some(outer) = stack.last_mut() {
            outer.extend(ops.iter().cloned());
        }
        ACTIVE.set(!stack.is_empty());
        ops
    });
    Picture(ops.into())
}

/// Called by the renderers: notes one drawing call while recording.
pub fn note(op: impl FnOnce() -> Op) {
    if ACTIVE.get() {
        RECORDING.with_borrow_mut(|stack| {
            if let Some(ops) = stack.last_mut() {
                ops.push(op());
            }
        });
    }
}

/// Runs `draw`, an empty canvas drawing, so the renderer draws `recorded`
/// in its place. Only a renderer knows the form its canvases take.
pub fn replay_geometry(recorded: &Rc<dyn Any>, draw: impl FnOnce()) {
    GEOMETRY.set(Some(Rc::clone(recorded)));
    draw();
    GEOMETRY.set(None);
}

/// Called by the renderers: the canvas drawing to draw for `given`.
pub fn geometry<G: Clone + 'static>(given: G) -> G {
    GEOMETRY
        .take()
        .and_then(|recorded| recorded.downcast_ref::<G>().cloned())
        .unwrap_or(given)
}

/// `quad` and `background` at [`alpha`].
pub fn quad(mut quad: Quad, background: Background) -> (Quad, Background) {
    let alpha = alpha();
    if alpha >= 1.0 {
        return (quad, background);
    }
    quad.border.color = quad.border.color.scale_alpha(alpha);
    // Less of it than of the rest: it would show through the panel above.
    quad.shadow.color = quad.shadow.color.scale_alpha(alpha * alpha);
    (quad, background.scale_alpha(alpha))
}

/// `color` at [`alpha`].
pub fn color(color: Color) -> Color {
    let alpha = alpha();
    if alpha >= 1.0 {
        color
    } else {
        color.scale_alpha(alpha)
    }
}

/// `image` at [`alpha`].
pub fn image(mut image: Image) -> Image {
    image.opacity *= alpha();
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_fade_together_and_come_back() {
        let half = with_alpha(0.5, || with_alpha(0.5, alpha));
        assert_eq!(half, 0.25);
        assert_eq!(alpha(), 1.0);
    }

    #[test]
    fn an_inner_recording_stays_in_the_outer_one() {
        note(|| unreachable!("nothing is being recorded"));
        let mut inner = Picture::default();
        let outer = record(|| {
            note(|| Op::EndLayer);
            inner = record(|| note(|| Op::EndTransformation));
        });
        assert_eq!(inner.ops().len(), 1);
        assert_eq!(outer.ops().len(), 2);
    }
}
