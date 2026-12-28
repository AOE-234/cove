//! Paints what is in the pieces that fit together, sorted by tiles. The last shapes of one colour stay open, as
//! they may go on in the next pieces.

use super::*;

/// A part being drawn.
///
/// - `first`: The state it began in, which is also the host's.
/// - `shapes`: The last shapes of one colour, which may go on.
/// - `open`: A long path that has not ended yet.
/// - `mark`: Where that path or chain of clips began.
pub(super) struct Run {
    pub(super) first: State,
    pub(super) state: State,
    pub(super) outer: Vec<State>,
    pub(super) canvas: Layer,
    pub(super) shapes: Union,
    pub(super) colour: [f32; 3],
    pub(super) open: Vec<Vec<Segment>>,
    pub(super) chain: Chain,
    pub(super) mark: Option<Begun>,
}

/// The host gets all of it again if it cannot be drawn.
///
/// - `before`: Its bytes so far, but for those that are still in the buffer from the mark on.
pub(super) struct Begun {
    pub(super) mark: Mark,
    pub(super) before: Vec<(Vec<u8>, Range<usize>)>,
}

impl From<Mark> for Begun {
    fn from(mark: Mark) -> Self {
        Self {
            mark,
            before: Vec::new(),
        }
    }
}

/// - `Path`: One path, in parts.
enum Paint {
    Shapes(Vec<Shape>, [f32; 3]),
    Path(Vec<Shape>, [f32; 3]),
    Layer(Tile, Rgba),
    Pixels(Arc<Vec<Rgba>>),
}

struct Sorter {
    columns: Vec<Vec<Paint>>,
    shapes: Vec<Union>,
    colour: [f32; 3],
}

impl Sorter {
    pub(super) fn shapes(&mut self, union: Union, colour: [f32; 3]) {
        if colour != self.colour {
            self.close();
            self.colour = colour;
        }
        self.shapes.push(union);
    }

    /// A picture as large as the page.
    pub(super) fn pixels(&mut self, pixels: Vec<Rgba>) {
        let pixels = Arc::new(pixels);
        self.columns
            .iter_mut()
            .for_each(|column| column.push(Paint::Pixels(Arc::clone(&pixels))));
    }

    pub(super) fn close(&mut self) {
        let shapes = std::mem::take(&mut self.shapes);
        self.sort(shapes, self.colour, Paint::Shapes);
    }

    fn sort(
        &mut self,
        unions: Vec<Union>,
        colour: [f32; 3],
        paint: fn(Vec<Shape>, [f32; 3]) -> Paint,
    ) {
        let mut of: Vec<Vec<Shape>> = self.columns.iter().map(|_| Vec::new()).collect();
        for union in unions {
            of.iter_mut()
                .zip(union.into_tiles())
                .filter(|(_, s)| !s.is_empty())
                .for_each(|(of, shape)| of.push(shape));
        }
        for (column, shapes) in self
            .columns
            .iter_mut()
            .zip(of)
            .filter(|(_, s)| !s.is_empty())
        {
            column.push(paint(shapes, colour));
        }
    }
}

impl Run {
    pub(super) fn end_chain(&mut self, w: usize, h: usize) {
        if let Some(pixels) = self.chain(w, h) {
            self.canvas.paint(&mut self.shapes, self.colour);
            for (i, tile) in self.canvas.tiles.iter_mut().enumerate() {
                tile.lay_page(&pixels, w, i, self.canvas.base);
            }
        }
    }

    /// The picture of the chain of clips, which ends here.
    pub(super) fn chain(&mut self, w: usize, h: usize) -> Option<Vec<Rgba>> {
        self.mark = None;
        std::mem::replace(&mut self.chain, Chain::new(w, h)).finish()
    }

    /// Paints what is in the pieces.
    pub(super) fn gather(
        &mut self,
        pieces: Vec<Piece>,
        w: usize,
        h: usize,
        host: &mut impl Host,
    ) -> Option<()> {
        let mut sorter = Sorter {
            columns: self.canvas.tiles.iter().map(|_| Vec::new()).collect(),
            shapes: vec![std::mem::replace(&mut self.shapes, Union::new(w, h))],
            colour: self.colour,
        };
        let mut base = self.canvas.base;
        for piece in pieces {
            match piece.head {
                Some(Head::Open(path)) => self.open.push(path),
                Some(Head::Painted(path, How { ctm, colour, kind })) => {
                    self.open.push(path);
                    let path = std::mem::take(&mut self.open);
                    self.mark = None;
                    match kind {
                        Kind::Stroke(stroke) => {
                            let parts = par::map(path.len(), |i| {
                                let mut lines = Union::new(w, h);
                                hairlines(&mut lines, &ctm, &stroke, &path[i]);
                                let tracks = std::mem::take(&mut lines.tracks);
                                lines.end_path();
                                (lines, tracks)
                            });
                            let (lines, tracks): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
                            if !Tracks::all_apart(&tracks) {
                                return None;
                            }
                            sorter.close();
                            sorter.sort(lines, colour, Paint::Path);
                        }
                        Kind::Fill(rule) => {
                            let shares = host.cover(&path, &ctm, rule, w, h)?;
                            sorter.close();
                            let pixels = shares
                                .into_iter()
                                .map(|a| [colour[0] * a, colour[1] * a, colour[2] * a, a])
                                .collect();
                            sorter.pixels(pixels);
                        }
                    }
                }
                _ => {}
            }
            for event in piece.events {
                match event {
                    Event::Shapes(union, colour) => sorter.shapes(union, colour),
                    Event::Layer(layer) => {
                        sorter.close();
                        let own = layer.base;
                        if own != [0.0; 4] {
                            base = own;
                        }
                        for (column, tile) in sorter.columns.iter_mut().zip(layer.tiles) {
                            if own != [0.0; 4] || !tile.is_empty() {
                                column.push(Paint::Layer(tile, own));
                            }
                        }
                    }
                    Event::Clip(shape) => self.chain.push(Step::Clip(shape)),
                    Event::Flood(colour) => self.chain.push(Step::Paint(colour)),
                    Event::EndOfChain => {
                        if let Some(pixels) = self.chain(w, h) {
                            sorter.close();
                            sorter.pixels(pixels);
                        }
                    }
                }
            }
            if let Some((path, mark)) = piece.tail {
                self.open.push(path);
                self.mark = Some(mark.into());
            }
            if let Some(mark) = piece.chain {
                self.mark = Some(mark.into());
            }
        }
        (self.shapes, self.colour) = (Union::of(sorter.shapes, w, h), sorter.colour);
        let before = std::mem::replace(&mut self.canvas.base, base);
        let mut all: Vec<_> = self
            .canvas
            .tiles
            .iter_mut()
            .zip(sorter.columns)
            .enumerate()
            .collect();
        par::chunks_mut(
            &mut all,
            4,
            || (),
            |(), _, some| {
                for (i, (tile, column)) in some {
                    let mut base = before;
                    for paint in column.drain(..) {
                        match paint {
                            Paint::Shapes(shapes, colour) => {
                                let mut one = Shape::default();
                                shapes.into_iter().for_each(|s| one.absorb(s));
                                tile.paint(&one, colour, base);
                            }
                            Paint::Path(parts, colour) => {
                                let mut one = Shape::default();
                                parts.into_iter().for_each(|s| one.extend(s));
                                tile.paint(&one, colour, base);
                            }
                            Paint::Layer(top, own) => {
                                if own != [0.0; 4] {
                                    **tile = Tile::default();
                                    base = own;
                                }
                                tile.lay(top, base);
                            }
                            Paint::Pixels(pixels) => tile.lay_page(&pixels, w, *i, base),
                        }
                    }
                }
            },
        );
        Some(())
    }
}
