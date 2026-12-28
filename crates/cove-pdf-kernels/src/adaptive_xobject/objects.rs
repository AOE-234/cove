//! The objects of a form, each with the state it inherits, and the forms they use: in place, as a group, or from
//! a stored picture.
//!
//! A detailed shape that is used small, or one lost inside a pixel, comes from its own stored picture. Blended
//! groups use fewer texels per pixel than fine patterns, so larger ones are reused too, while the stored picture
//! stays within 1024 x 1024.
//!
//! A soft mask is measured over black, where a premultiplied colour is the colour itself.

use super::*;

/// The graphics state an object is drawn with.
#[derive(Clone)]
pub(super) struct Resolved {
    pub(super) fill: f32,
    pub(super) stroke: f32,
    pub(super) blend: Blend,
    pub(super) mask: Option<Arc<Vec<f32>>>,
}

impl Resolved {
    pub(super) const PLAIN: Self = Self {
        fill: 1.0,
        stroke: 1.0,
        blend: Blend::Normal,
        mask: None,
    };

    pub(super) fn is_plain(&self) -> bool {
        self.fill == 1.0 && self.stroke == 1.0 && self.blend == Blend::Normal && self.mask.is_none()
    }
}

impl<'a> Artist<'a> {
    fn resolve(
        &mut self,
        own: &State,
        from: &Resolved,
        ctm: &Matrix,
        clip: &Clip,
        depth: usize,
    ) -> Option<Resolved> {
        let mask = match &own.mask {
            None => from.mask.clone(),
            Some(None) => None,
            Some(Some(m)) => Some(Arc::new(self.soft_mask(m, ctm, clip, depth)?)),
        };
        Some(Resolved {
            fill: own.fill_alpha.unwrap_or(from.fill),
            stroke: own.stroke_alpha.unwrap_or(from.stroke) * own.ink.unwrap_or(1.0),
            blend: own.blend.unwrap_or(from.blend),
            mask,
        })
    }

    fn soft_mask(
        &mut self,
        m: &SoftMask,
        ctm: &Matrix,
        clip: &Clip,
        depth: usize,
    ) -> Option<Vec<f32>> {
        let mut layer = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.place(
            &mut layer,
            m.form,
            &m.matrix.then(ctm),
            &Resolved::PLAIN,
            clip,
            depth,
        )?;
        Some(
            layer
                .iter()
                .map(|c| {
                    if m.luminosity {
                        lum([c[0], c[1], c[2]])
                    } else {
                        c[3]
                    }
                })
                .collect(),
        )
    }

    /// Draws the objects of a form on `layer`, each with the state it inherits.
    pub(super) fn form(
        &mut self,
        layer: &mut [Rgba],
        id: usize,
        ctm: &Matrix,
        state: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let scene = self.s.scene;
        let form = &scene.forms[id];
        let clip = self.boxed(&form.bbox, ctm, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        let small = self.size(&form.bbox, ctm) <= self.s.limit.form;
        (0..form.items.len())
            .try_for_each(|i| self.item(layer, id, i, ctm, state, &clip, small, depth))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn item(
        &mut self,
        layer: &mut [Rgba],
        form: usize,
        i: usize,
        ctm: &Matrix,
        from: &Resolved,
        clip: &Clip,
        small: bool,
        depth: usize,
    ) -> Failed {
        self.spend()?;
        let scene = self.s.scene;
        let item = &scene.forms[form].items[i];
        let state = self.resolve(&item.state, from, ctm, clip, depth)?;
        let m = item.matrix.then(ctm);
        if let Kind::Shape { path, stroke, .. } = &item.kind
            && small
            && item.state.mask.is_none()
            && let detailed = path.len() + item.clips.iter().map(|c| c.0.len()).sum::<usize>() >= 32
            && (detailed || !state.is_plain() && self.size(&scene.forms[form].bbox, ctm) <= 1.0)
        {
            let alpha = if stroke.is_some() {
                state.stroke
            } else {
                state.fill
            };
            return self.paste(
                layer,
                Key::Item(form, i, 0),
                &scene.forms[form].bbox,
                ctm,
                alpha,
                &state,
                clip,
                depth,
            );
        }
        let mut own;
        let mut clip = clip;
        for (path, rule) in &item.clips {
            own = self.clipped(path, *rule, ctm, clip)?;
            clip = &own;
        }
        if clip.is_empty() {
            return Some(());
        }
        match &item.kind {
            Kind::Form(child) => self.place(layer, *child, &m, &state, clip, depth),
            Kind::Shape {
                path,
                rule,
                stroke,
                paint,
            } => {
                let alpha = if stroke.is_some() {
                    state.stroke
                } else {
                    state.fill
                };
                let (lines, rule) = match self.outline(path, stroke.as_ref(), *rule, &m)? {
                    Ok((lines, rule)) => (Some(lines), rule),
                    Err(false) => return Some(()),
                    Err(true) => (None, Rule::NonZero),
                };
                self.paint(
                    layer,
                    lines.as_deref(),
                    rule,
                    paint,
                    &m,
                    ctm,
                    alpha,
                    &state,
                    clip,
                    depth,
                )
            }
        }
    }

    /// Draws a form used by an object: in place, as a group, or from its stored picture.
    pub(super) fn place(
        &mut self,
        layer: &mut [Rgba],
        child: usize,
        m: &Matrix,
        state: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let scene = self.s.scene;
        let form = &scene.forms[child];
        let alone = state.is_plain() && self.s.pure[child];
        if form.group.is_none() && !alone {
            return self.form(layer, child, m, state, clip, depth + 1);
        }
        let clip = &self.boxed(&form.bbox, m, clip)?;
        if clip.is_empty() {
            return Some(());
        }
        let limit = if !self.s.pure[child] {
            self.s.limit.form * 2.0
        } else {
            self.s.limit.form
        };
        if self.size(&form.bbox, m) <= limit && !form.bbox.is_empty() {
            return self.paste(
                layer,
                Key::Form(child, 0),
                &form.bbox,
                m,
                state.fill,
                state,
                clip,
                depth,
            );
        }
        if alone {
            return self.form(layer, child, m, state, clip, depth + 1);
        }
        self.group(layer, child, m, state, clip, depth)
    }

    /// Draws a form by itself and lays the result over `layer`.
    pub(super) fn group(
        &mut self,
        layer: &mut [Rgba],
        child: usize,
        m: &Matrix,
        state: &Resolved,
        clip: &Clip,
        depth: usize,
    ) -> Failed {
        let mut own = vec![[0.0; 4]; self.grid.cols * self.grid.rows];
        self.form(&mut own, child, m, &Resolved::PLAIN, clip, depth + 1)?;
        let cols = self.grid.cols;
        Self::runs(clip, cols, |row, a, b| {
            for p in row * cols + a..row * cols + b {
                if own[p][3] > 0.0 {
                    layer[p] = state
                        .blend
                        .over(layer[p], fade(own[p].map(|v| v * state.fill), state, p));
                }
            }
        });
        Some(())
    }
}
