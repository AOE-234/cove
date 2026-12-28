//! Stored pictures: each is drawn once, with its halvings down to the average, and read by every use.
//!
//! A form whose objects blend is stored at `BLEND_TEXELS` texels per pixel of the page, as if the page itself
//! were drawn with 4 x 4 samples, because blending is not linear. Everything else is stored as finely as it is
//! sampled. Up to `CLOSE` missing texels are not worth a picture of twice the size: sizes that are powers of two
//! come out a little off.
//!
//! Objects never contain themselves, which is checked first, so waiting for another thread's picture cannot
//! deadlock. Threads that need the same picture wait for it, so it is drawn by as many as there are.
//!
//! The colours of a shading may change much faster than its outline, so its picture has more samples to a texel.
//! The cell of a pattern is drawn with every neighbour that reaches into it.

use super::*;

/// What is small enough to come from a stored picture, by its longer side in pixels.
#[derive(Clone, Copy)]
pub(super) struct Stored {
    pub(super) form: f64,
    pub(super) cell: f64,
}

pub(super) const STORED: Stored = Stored {
    form: 128.0,
    cell: 12.0,
};

const BLEND_TEXELS: f64 = 4.0;

/// The least side of the stored picture of an object, and of the cell of a pattern.
pub(super) const MIN_SIDE: usize = 64;

pub(super) const MIN_CELL: usize = 64;

const SHAPE: usize = 1024;

const CLOSE: f64 = 0.01;

/// A stored picture and its halvings, down to the average.
///
/// - `levels`: Side of each level in texels, with its colours.
pub(super) struct Picture {
    pub(super) levels: Vec<(usize, Vec<Rgba>)>,
}

impl Picture {
    pub(super) fn new(side: usize, texels: Vec<Rgba>) -> Self {
        let mut levels = vec![(side, texels)];
        while let Some((side, last)) = levels.last().filter(|l| l.0 > 1) {
            let half = side / 2;
            let mut next = Vec::with_capacity(half * half);
            for y in 0..half {
                for x in 0..half {
                    let at = |i: usize, j: usize| last[(2 * y + i) * side + 2 * x + j];
                    let (a, b, c, d) = (at(0, 0), at(0, 1), at(1, 0), at(1, 1));
                    next.push(std::array::from_fn(|k| (a[k] + b[k] + c[k] + d[k]) / 4.0));
                }
            }
            levels.push((half, next));
        }
        Self { levels }
    }

    /// The coarsest level with at least `side` texels.
    pub(super) fn level(&self, side: f64) -> &(usize, Vec<Rgba>) {
        self.levels
            .iter()
            .rev()
            .find(|l| l.0 as f64 >= side - CLOSE)
            .unwrap_or(&self.levels[0])
    }
}

/// - `Cell`: Tint included: only its colour changes, but few patterns are used with many.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Form(usize, usize),
    Item(usize, usize, usize),
    Cell(usize, [u32; 3], usize),
}

/// - `texels`: Texels per pixel of the page where nothing blends: as many as there are samples to read them.
/// - `pure`: Forms that look the same drawn alone and then pasted: nothing in them mixes with what lies below.
pub(super) struct Shared<'a> {
    pub(super) scene: &'a Scene,
    pub(super) limit: Stored,
    pub(super) texels: f64,
    pub(super) pure: Vec<bool>,
    pub(super) stored: Mutex<HashMap<Key, Arc<OnceLock<Option<Picture>>>>>,
    pub(super) failed: AtomicBool,
}

/// Texels a side of the picture for an object that shows this many: a power of two.
pub(super) fn side(texels: f64, least: usize) -> usize {
    ((texels - CLOSE).ceil() as usize)
        .next_power_of_two()
        .max(least)
}

impl Shared<'_> {
    pub(super) fn density(&self, key: Key) -> f64 {
        match key {
            Key::Form(f, _) if self.pure[f] => self.texels,
            Key::Cell(..) => self.texels,
            _ => BLEND_TEXELS,
        }
    }

    pub(super) fn picture(&self, key: Key, depth: usize) -> Option<Arc<OnceLock<Option<Picture>>>> {
        if depth > 2 * MAX_DEPTH {
            return None;
        }
        let slot = Arc::clone(self.stored.lock().ok()?.entry(key).or_default());
        slot.get_or_init(|| self.draw(key, depth + 1));
        Some(slot)
    }

    pub(super) fn draw(&self, key: Key, depth: usize) -> Option<Picture> {
        let scene = self.scene;
        let (area, side) = match key {
            Key::Form(f, side) | Key::Item(f, _, side) => (scene.forms[f].bbox, side),
            Key::Cell(p, _, side) => {
                let (b, s) = (
                    &scene.forms[scene.patterns[p].cell].bbox,
                    scene.patterns[p].step,
                );
                (
                    Rect::new(b.x0, b.y0, b.x0 + s.0.abs(), b.y0 + s.1.abs()),
                    side,
                )
            }
        };
        let least = if matches!(key, Key::Cell(..)) {
            MIN_CELL
        } else {
            MIN_SIDE
        };
        let q = Quality {
            across: 2,
            down: if side > least { 2 } else { 4 },
        };
        let n = SHAPE / side;
        let q = if matches!(key, Key::Item(..)) && n > 2 {
            Quality { across: n, down: n }
        } else {
            q
        };
        let to = Matrix::translate(-area.x0, -area.y0).then(&Matrix::scale(
            side as f64 / area.width(),
            side as f64 / area.height(),
        ));
        let bands = par::map(side.div_ceil(TILE), |band| {
            let top = band * TILE;
            let grid = Grid::new(0, top, side, TILE.min(side - top), q);
            let mut a = Artist::new(self, grid, 1.0 / self.density(key));
            let mut layer = vec![[0.0; 4]; grid.cols * grid.rows];
            let whole = a.whole();
            match key {
                Key::Form(f, _) => a.form(&mut layer, f, &to, &Resolved::PLAIN, &whole, depth)?,
                Key::Item(f, i, _) => {
                    let clip = a.boxed(&scene.forms[f].bbox, &to, &whole)?;
                    let plain = Resolved {
                        mask: None,
                        ..Resolved::PLAIN
                    };
                    a.alone(&mut layer, f, i, &to, &plain, &clip, depth)?;
                }
                Key::Cell(p, tint, _) => {
                    let pattern = &scene.patterns[p];
                    let (b, s) = (
                        scene.forms[pattern.cell].bbox,
                        (pattern.step.0.abs(), pattern.step.1.abs()),
                    );
                    let over = |size: f64, step: f64| (size / step - 1e-9).ceil() as i64 - 1;
                    let (nx, ny) = (over(b.width(), s.0).max(0), over(b.height(), s.1).max(0));
                    if nx.saturating_mul(ny) > 4096 {
                        return None;
                    }
                    for j in -ny..=0 {
                        for i in -nx..=0 {
                            let at = Matrix::translate(i as f64 * s.0, j as f64 * s.1).then(&to);
                            a.cell(&mut layer, p, tint.map(f32::from_bits), &at, &whole, depth)?;
                        }
                    }
                }
            }
            let mut texels = Vec::with_capacity(side * TILE);
            average(&layer, &grid, |c| texels.push(c));
            Some(texels)
        });
        Some(Picture::new(
            side,
            bands.into_iter().collect::<Option<Vec<_>>>()?.concat(),
        ))
    }
}

/// Averages the samples of each pixel, in reading order.
pub(super) fn average(layer: &[Rgba], grid: &Grid, mut f: impl FnMut(Rgba)) {
    let Quality { across, down } = grid.q;
    let k = 1.0 / (across * down) as f32;
    for y in 0..grid.rows / down {
        for x in 0..grid.cols / across {
            let mut sums = [[0.0f32; 4]; 4];
            let add = |sum: &mut Rgba, c: &Rgba| {
                *sum = [sum[0] + c[0], sum[1] + c[1], sum[2] + c[2], sum[3] + c[3]]
            };
            for row in 0..down {
                let from = (y * down + row) * grid.cols + x * across;
                let (fours, rest) = layer[from..from + across].as_chunks::<4>();
                for four in fours {
                    sums.iter_mut().zip(four).for_each(|(sum, c)| add(sum, c));
                }
                sums.iter_mut().zip(rest).for_each(|(sum, c)| add(sum, c));
            }
            let [mut sum, others @ ..] = sums;
            others.iter().for_each(|other| add(&mut sum, other));
            f(sum.map(|v| v * k));
        }
    }
}
