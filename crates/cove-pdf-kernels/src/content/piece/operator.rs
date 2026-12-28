//! One operator (ISO 32000, annex A). Those that change nothing on the page are passed over.
//!
//! A dictionary replaces its tag, but must not hide an optional-content tag: marked content paints nothing
//! itself, but a layer can hide what is in it.

use super::*;

/// The operands in front of an operator.
///
/// - `optional`: A dictionary replaces its tag, but must not hide an optional-content tag.
pub(super) struct Operands<'a> {
    pub(super) numbers: [f64; 8],
    pub(super) count: usize,
    pub(super) optional: bool,
    pub(super) other: Option<Token<'a>>,
    pub(super) more: bool,
}

impl<'a> Operands<'a> {
    pub(super) fn clear(&mut self) {
        (self.count, self.other, self.more, self.optional) = (0, None, false, false);
    }

    pub(super) fn numbers<const N: usize>(&self) -> Result<[f64; N], Odd> {
        match self.numbers.first_chunk::<N>() {
            Some(n) if self.count == N && self.other.is_none() => Ok(*n),
            _ => Err(Odd),
        }
    }

    fn name(&self) -> Result<&'a [u8], Odd> {
        match self.other {
            Some(Token::Name(name)) if self.count == 0 && !self.more => Ok(name),
            _ => Err(Odd),
        }
    }

    pub(super) fn string(&self, numbers: usize) -> Result<&'a [u8], Odd> {
        match self.other {
            Some(Token::String(s)) if self.count == numbers && !self.more => Ok(s),
            _ => Err(Odd),
        }
    }

    pub(super) fn colour(&self, components: usize) -> Result<[f32; 3], Odd> {
        let part = |v: f64| v.clamp(0.0, 1.0) as f32;
        match components {
            1 => self.numbers::<1>().map(|[v]| [part(v); 3]),
            3 => self.numbers::<3>().map(|v| v.map(part)),
            _ => Err(Odd),
        }
    }
}

/// One operator (ISO 32000, annex A). Those that change nothing on the page are passed over.
pub(super) fn operator(
    d: &mut Drawing,
    word: &[u8],
    args: &Operands,
    task: &Task,
    missing: &mut Option<Vec<u8>>,
) -> Done {
    let drawing = d.path.last().is_some() || d.open.is_some();
    match word {
        b"m" => {
            let [x, y] = args.numbers()?;
            if let Some(Segment::Move(p)) = d.path.last_mut() {
                *p = (x, y);
            } else {
                d.path.push(Segment::Move((x, y)));
            }
        }
        b"l" if drawing => {
            let [x, y] = args.numbers()?;
            d.path.push(Segment::Line((x, y)));
        }
        b"c" if drawing => {
            let [a, b, c, e, x, y] = args.numbers()?;
            d.curve(Some((a, b)), (c, e), (x, y))?;
        }
        b"v" if drawing => {
            let [c, e, x, y] = args.numbers()?;
            d.curve(None, (c, e), (x, y))?;
        }
        b"y" if drawing => {
            let [a, b, x, y] = args.numbers()?;
            d.curve(Some((a, b)), (x, y), (x, y))?;
        }
        b"h" if drawing => {
            args.numbers::<0>()?;
            d.path.push(Segment::Close);
        }
        b"re" => {
            let [x, y, w, h] = args.numbers()?;
            if matches!(d.path.last(), Some(Segment::Move(_))) {
                d.path.pop();
            }
            let (x1, y1) = (x + w, y + h);
            d.path.extend([
                Segment::Move((x, y)),
                Segment::Line((x1, y)),
                Segment::Line((x1, y1)),
                Segment::Line((x, y1)),
                Segment::Close,
            ]);
        }
        b"S" => d.paint(None, true)?,
        b"s" => {
            d.path.push(Segment::Close);
            d.paint(None, true)?;
        }
        b"f" | b"F" => d.paint(Some(Rule::NonZero), false)?,
        b"f*" => d.paint(Some(Rule::EvenOdd), false)?,
        b"B" => d.paint(Some(Rule::NonZero), true)?,
        b"B*" => d.paint(Some(Rule::EvenOdd), true)?,
        b"b" | b"b*" => {
            d.path.push(Segment::Close);
            d.paint(
                Some(if word == b"b" {
                    Rule::NonZero
                } else {
                    Rule::EvenOdd
                }),
                true,
            )?;
        }
        b"n" => d.paint(None, false)?,
        b"W" | b"W*" => {
            args.numbers::<0>()?;
            if d.path.len() < 3 {
                return Err(Odd);
            }
            d.rule = Some(if word == b"W" {
                Rule::NonZero
            } else {
                Rule::EvenOdd
            });
        }
        _ if drawing => return Err(Odd),
        b"q" => {
            // A clip around everything that follows is for the host. If it were part of the chain, its `Q` would not end that.
            let around = d.bare && d.chain.is_some() && d.state.clips > 0;
            if around || d.stack.len() > 1000 {
                return Err(Odd);
            }
            d.stack.push((d.state.clone(), d.set));
        }
        b"Q" => {
            if d.text.is_some() {
                return Err(Odd);
            }
            d.restore()?;
        }
        b"cm" => {
            let [a, b, c, e, x, y] = args.numbers()?;
            d.need(bits::CTM);
            d.state.ctm = Matrix::new(a, b, c, e, x, y).then(&d.state.ctm);
            d.set |= bits::CTM;
            if !d.state.ctm.is_finite() || d.state.ctm.det() == 0.0 || d.text.is_some() {
                return Err(Odd);
            }
        }
        b"w" => {
            [d.state.stroke.width] = args.numbers()?;
            d.set |= bits::WIDTH;
        }
        b"J" => {
            d.state.stroke.cap = match args.numbers()? {
                [0.0] => Cap::Butt,
                [1.0] => Cap::Round,
                [2.0] => Cap::Square,
                _ => return Err(Odd),
            };
            d.set |= bits::CAP;
        }
        b"j" => {
            d.state.stroke.join = match args.numbers()? {
                [0.0] => Join::Miter,
                [1.0] => Join::Round,
                [2.0] => Join::Bevel,
                _ => return Err(Odd),
            };
            d.set |= bits::JOIN;
        }
        b"M" => {
            [d.state.stroke.miter] = args.numbers()?;
            d.set |= bits::MITER;
        }
        b"d" => {
            let (Some(Token::Array(array)), 1, false) = (args.other, args.count, args.more) else {
                return Err(Odd);
            };
            let mut lengths = Vec::new();
            let mut inside = Lexer {
                data: &array[1..array.len() - 1],
                at: 0,
            };
            loop {
                match inside.next()? {
                    Token::Number(v) => lengths.push(v),
                    Token::End => break,
                    _ => return Err(Odd),
                }
            }
            d.state.dash = if lengths.is_empty() {
                None
            } else {
                Some(Dash::new(&lengths, args.numbers[0]).ok_or(Odd)?)
            };
            d.set |= bits::DASH;
        }
        b"rg" => set_fill(d, 3, args.colour(3)?),
        b"g" => set_fill(d, 1, args.colour(1)?),
        b"RG" => set_line(d, 3, args.colour(3)?),
        b"G" => set_line(d, 1, args.colour(1)?),
        b"cs" => set_fill(d, components(args.name()?)?, [0.0; 3]),
        b"CS" => set_line(d, components(args.name()?)?, [0.0; 3]),
        b"sc" | b"scn" => {
            d.need(bits::FILL_SPACE);
            set_fill(d, d.state.fill_space, args.colour(d.state.fill_space)?);
        }
        b"SC" | b"SCN" => {
            d.need(bits::LINE_SPACE);
            set_line(d, d.state.line_space, args.colour(d.state.line_space)?);
        }
        b"BT" => {
            args.numbers::<0>()?;
            if d.text.is_some() {
                return Err(Odd);
            }
            d.text = Some((Matrix::IDENTITY, Matrix::IDENTITY));
        }
        b"ET" => {
            args.numbers::<0>()?;
            d.text.take().ok_or(Odd)?;
        }
        b"Tf" => {
            let (Some(Token::Name(name)), 1, false) = (args.other, args.count, args.more) else {
                return Err(Odd);
            };
            let font = task.names.iter().position(|n| n == name);
            if font.is_none() {
                *missing = Some(name.to_vec());
                return Err(Odd);
            }
            d.state.text.font = font;
            d.state.text.size = args.numbers[0];
            d.set |= bits::FONT;
        }
        b"Tc" => {
            [d.state.text.spacing] = args.numbers()?;
            d.set |= bits::SPACING;
        }
        b"Tw" => {
            [d.state.text.word] = args.numbers()?;
            d.set |= bits::WORD;
        }
        b"Tz" => {
            let [percent] = args.numbers()?;
            d.state.text.scale = percent / 100.0;
            d.set |= bits::SCALE;
        }
        b"TL" => {
            [d.state.text.leading] = args.numbers()?;
            d.set |= bits::LEADING;
        }
        b"Ts" => {
            [d.state.text.rise] = args.numbers()?;
            d.set |= bits::RISE;
        }
        b"Td" => {
            let [x, y] = args.numbers()?;
            d.next_line(x, y)?;
        }
        b"TD" => {
            let [x, y] = args.numbers()?;
            d.state.text.leading = -y;
            d.set |= bits::LEADING;
            d.next_line(x, y)?;
        }
        b"Tm" => {
            let [a, b, c, e, x, y] = args.numbers()?;
            let m = Matrix::new(a, b, c, e, x, y);
            *d.text.as_mut().ok_or(Odd)? = (m, m);
        }
        b"T*" => {
            args.numbers::<0>()?;
            d.need(bits::LEADING);
            d.next_line(0.0, -d.state.text.leading)?;
        }
        b"Tj" => d.show(args.string(0)?)?,
        b"'" => {
            d.need(bits::LEADING);
            d.next_line(0.0, -d.state.text.leading)?;
            d.show(args.string(0)?)?;
        }
        b"TJ" => {
            let (Some(Token::Array(array)), 0, false) = (args.other, args.count, args.more) else {
                return Err(Odd);
            };
            let mut inside = Lexer {
                data: &array[1..array.len() - 1],
                at: 0,
            };
            loop {
                match inside.next()? {
                    Token::String(s) => d.letters(s)?,
                    Token::Number(v) => {
                        d.need(bits::FONT | bits::SCALE);
                        let (size, scale) = (d.state.text.size, d.state.text.scale);
                        let (tm, _) = d.text.as_mut().ok_or(Odd)?;
                        *tm = Matrix::translate(-v / 1000.0 * size * scale, 0.0).then(tm);
                    }
                    Token::End => break,
                    _ => return Err(Odd),
                }
            }
            d.shapes.end_path();
        }
        b"BMC" | b"MP" if args.name()? != b"OC" => {}
        b"BDC" | b"DP" if !args.optional => match args.other {
            Some(Token::Dictionary(_)) => {}
            _ => return Err(Odd),
        },
        b"EMC" | b"ri" => {}
        _ => return Err(Odd),
    }
    Ok(())
}

fn components(name: &[u8]) -> Result<usize, Odd> {
    match name {
        b"DeviceGray" => Ok(1),
        b"DeviceRGB" => Ok(3),
        _ => Err(Odd),
    }
}

fn set_fill(d: &mut Drawing, space: usize, colour: [f32; 3]) {
    (d.state.fill, d.state.fill_space) = (Some(colour), space);
    d.set |= bits::FILL | bits::FILL_SPACE;
}

fn set_line(d: &mut Drawing, space: usize, colour: [f32; 3]) {
    (d.state.line, d.state.line_space) = (Some(colour), space);
    d.set |= bits::LINE | bits::LINE_SPACE;
}
