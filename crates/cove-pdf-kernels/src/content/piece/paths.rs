//! Paths and text, from their operators to shapes.
//!
//! A path longer than `LONG` can go on in the next piece. Its coordinates and its scale are at most `FAR`, so
//! that nothing can go wrong with it later. A cubic whose handles both coincide with its ends traces the segment
//! monotonically, but a point curve stays a curve, since the stroke cap may matter. Letters smaller than `TINY`
//! are specks.

use super::*;

/// Longer paths can go on in the next piece.
pub(super) const LONG: usize = 4096;

const FAR: f64 = 1e5;

const TINY: f64 = 0.3;

impl Drawing<'_> {
    /// A cubic whose handles both coincide with endpoints traces the segment monotonically.
    /// Keep a point curve as a curve, since the stroke cap may matter.
    pub(super) fn curve(&mut self, a: Option<Point>, b: Point, end: Point) -> Done {
        let from = match self.path.last().or_else(|| self.open.as_ref()?.last()) {
            Some(Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p)) => Some(*p),
            Some(Segment::Close) | None => None,
        };
        let a = a.or(from).ok_or(Odd)?;
        let straight =
            from.is_some_and(|p| p != end && (a == p || a == end) && (b == p || b == end));
        self.path.push(if straight {
            Segment::Line(end)
        } else {
            Segment::Curve(a, b, end)
        });
        Ok(())
    }

    /// Puts a path aside that is, or will be, too long for one piece.
    pub(super) fn spill(&mut self) -> Done {
        if self.state.clips > 0 || self.state.frame.is_some() {
            return Err(Odd);
        }
        self.need(bits::CLIPS | bits::FRAME);
        let near = |p: &Point| p.0.abs() <= FAR && p.1.abs() <= FAR;
        let placed = self.path.iter().all(|s| match s {
            Segment::Move(p) | Segment::Line(p) => near(p),
            Segment::Curve(a, b, c) => near(a) && near(b) && near(c),
            Segment::Close => true,
        });
        if !placed {
            return Err(Odd);
        }
        self.open.get_or_insert_default().append(&mut self.path);
        Ok(())
    }

    /// How a long path that ends here is painted, if it can be.
    pub(super) fn long(&mut self, fill: Option<Rule>, line: bool) -> Option<How> {
        self.need(bits::CTM);
        let ctm = self.state.ctm;
        let near = ctm.stretch().0 <= FAR && ctm.e.abs().max(ctm.f.abs()) <= FAR;
        match fill {
            _ if !near
                || self.rule.is_some()
                || self.state.clips > 0
                || self.state.frame.is_some() =>
            {
                None
            }
            Some(rule) if !line => {
                self.need(bits::FILL);
                self.state.fill.map(|colour| How {
                    ctm,
                    colour,
                    kind: Kind::Fill(rule),
                })
            }
            None if line && self.thin() => {
                self.need(bits::LINE);
                self.state.line.map(|colour| How {
                    ctm,
                    colour,
                    kind: Kind::Stroke(self.state.stroke),
                })
            }
            _ => None,
        }
    }

    fn cut(&mut self, lines: &[Line], rule: Rule) {
        if !self.is_dry() {
            let shape = clip::Shape::new(lines, rule, self.h);
            self.events.push(Event::Clip(shape));
        }
    }

    /// Ends the path, painted or not.
    pub(super) fn paint(&mut self, fill: Option<Rule>, line: bool) -> Done {
        if self.text.is_some() {
            return Err(Odd);
        }
        if self.open.is_some() {
            let how = self.long(fill, line);
            self.spill()?;
            let path = self.open.take().unwrap_or_default();
            if self.in_head {
                self.head = Some(how.map_or(Head::Other, |how| Head::Painted(path, how)));
                (self.in_head, self.rule) = (false, None);
                return Ok(());
            }
            let Some(How {
                ctm,
                kind: Kind::Stroke(stroke),
                ..
            }) = how
            else {
                return Err(Odd);
            };
            let shapes = self.shapes(true)?;
            hairlines(shapes, &ctm, &stroke, &path);
            if !shapes.end_path() {
                self.outlined(&path, &ctm, &stroke)?;
            }
            self.open_at = None;
            return Ok(());
        }
        if self.path.len() > 1 {
            if let Some(rule) = fill {
                self.fill(rule)?;
                self.shapes.end_path();
            }
            if line {
                self.stroke()?;
                self.shapes.end_path();
            }
        }
        if let Some(rule) = self.rule.take() {
            self.need(bits::CTM | bits::CLIPS | bits::FRAME);
            let ctm = self.state.ctm;
            if self.state.clips == 0
                && let Some(frame) =
                    four_sides(&self.path).and_then(|q| upright(q.map(|p| ctm.apply(p.0, p.1))))
            {
                let [x0, y0, x1, y1] = self.state.frame.unwrap_or(frame);
                let frame = [
                    x0.max(frame[0]),
                    y0.max(frame[1]),
                    x1.min(frame[2]),
                    y1.min(frame[3]),
                ];
                if frame[0] >= frame[2] || frame[1] >= frame[3] {
                    return Err(Odd);
                }
                self.state.frame = Some(frame);
                self.set |= bits::FRAME;
                self.path.clear();
                self.chain = None;
                return Ok(());
            }
            let lines = flatten(&self.path, &ctm, 0.02).ok_or(Odd)?;
            if self.state.clips == 0 {
                self.close_layer();
                if let Some(frame) = self.state.frame {
                    let line = Line {
                        points: corners(frame).to_vec(),
                        closed: true,
                    };
                    self.cut(&[line], Rule::NonZero);
                }
            }
            self.cut(&lines, rule);
            self.state.clips += 1;
            self.set |= bits::CLIPS;
        }
        self.path.clear();
        Ok(())
    }

    /// Whether there is no state left to go back to, and all clips here end with this one. A guess, like everything
    /// taken from the states below.
    pub(super) fn is_outside(&mut self) -> bool {
        let outside = self.stack.is_empty() && self.popped == self.outer.len();
        if outside {
            self.used |= bits::STACK | bits::CLIPS;
            if self.state.clips > 0 {
                self.state.clips = 0;
                self.set |= bits::CLIPS;
                self.events.push(Event::EndOfChain);
                self.chain = None;
            }
        }
        outside
    }

    pub(super) fn restore(&mut self) -> Done {
        self.need(bits::CLIPS);
        let clips = self.state.clips;
        if let Some((state, set)) = self.stack.pop() {
            (self.state, self.set) = (state, set);
        } else {
            let left = self.outer.len().checked_sub(self.popped + 1).ok_or(Odd)?;
            self.popped += 1;
            self.used |= bits::STACK;
            (self.state, self.set) = (self.outer[left].clone(), bits::ALL);
        }
        self.need(bits::CLIPS);
        if self.state.clips != clips {
            if self.state.clips != 0 {
                return Err(Odd);
            }
            self.events.push(Event::EndOfChain);
            self.chain = None;
        }
        Ok(())
    }

    pub(super) fn show(&mut self, string: &[u8]) -> Done {
        self.letters(string)?;
        self.shapes.end_path();
        Ok(())
    }

    pub(super) fn letters(&mut self, string: &[u8]) -> Done {
        self.need(bits::TEXT);
        let mut bytes = std::mem::take(&mut self.bytes);
        bytes.clear();
        unescape(string, &mut bytes)?;
        self.shapes(false)?;
        if self.state.frame.is_some() {
            return Err(Odd);
        }
        let t = self.state.text;
        let fonts = self.fonts;
        let font = fonts.get(t.font.ok_or(Odd)?).ok_or(Odd)?;
        let tm = self.text.ok_or(Odd)?.0;
        let wide = t.size * t.scale;
        let mut m = Matrix::new(wide, 0.0, 0.0, t.size, 0.0, t.rise)
            .then(&tm)
            .then(&self.state.ctm);
        let along = tm.then(&self.state.ctm);
        let mut moved = 0.0;
        let tiny = m.stretch().0 < TINY;
        let area = m.det().abs() as f32;
        for &code in &bytes {
            let glyph = font
                .glyphs
                .get(usize::from(code))
                .and_then(Option::as_ref)
                .ok_or(Odd)?;
            if tiny {
                if glyph.area > 0.0 {
                    self.shapes
                        .speck(m.apply(glyph.middle.0, glyph.middle.1), glyph.area * area);
                }
            } else if !glyph.lines.is_empty() {
                let mut lines = std::mem::take(&mut self.lines);
                lines.resize_with(glyph.lines.len(), Line::default);
                for (to, from) in lines.iter_mut().zip(&glyph.lines) {
                    to.points.clear();
                    to.points
                        .extend(from.points.iter().map(|p| m.apply(p.0, p.1)));
                }
                let (min, max) = extent(lines.iter().flat_map(|l| &l.points));
                if !self.cell(&lines, min, max) {
                    let window = coverage::bounds(
                        &lines,
                        Window {
                            x: 0,
                            y: 0,
                            w: self.w,
                            h: self.h,
                        },
                    );
                    if window.w > 0 && window.h > 0 {
                        self.work += window.w * window.h;
                        let shares = coverage::fill(&lines, Rule::NonZero, window).ok_or(Odd)?;
                        let (x0, y0) = (window.x as usize, window.y as usize);
                        self.shapes.patch(
                            Area {
                                x0,
                                y0,
                                x1: x0 + window.w,
                                y1: y0 + window.h,
                            },
                            shares.into_iter(),
                        );
                    }
                }
                self.lines = lines;
            }
            let space = if code == 32 { t.word } else { 0.0 };
            let step = (glyph.advance * t.size + t.spacing + space) * t.scale;
            moved += step;
            (m.e, m.f) = (m.e + step * along.a, m.f + step * along.b);
        }
        if let Some(text) = &mut self.text {
            text.0 = Matrix::translate(moved, 0.0).then(&tm);
        }
        self.bytes = bytes;
        if self.work > TRIAL && !self.certain {
            Err(Odd)
        } else {
            Ok(())
        }
    }

    pub(super) fn next_line(&mut self, x: f64, y: f64) -> Done {
        let (tm, line) = self.text.as_mut().ok_or(Odd)?;
        *line = Matrix::translate(x, y).then(line);
        *tm = *line;
        Ok(())
    }
}
