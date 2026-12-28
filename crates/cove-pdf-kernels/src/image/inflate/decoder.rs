//! Decodes blocks into bytes, or into 16-bit symbols while markers are possible.
//!
//! One refill of the bit reader is enough for five entries of the first table. Copies are made in steps of 16, up
//! to 15 symbols past their end, and `SLACK` leaves room for that. Zeros past the end of the stream decode as
//! something, so only what the stream really holds counts.

use super::*;

/// Room for symbols: bytes, or 16-bit symbols while markers are possible.
pub(super) trait Symbol: Copy + Default {
    fn byte(b: u8) -> Self;
}

impl Symbol for u8 {
    #[inline(always)]
    fn byte(b: u8) -> Self {
        b
    }
}

impl Symbol for u16 {
    #[inline(always)]
    fn byte(b: u8) -> Self {
        u16::from(b)
    }
}

/// Symbols decoded so far, and room behind them that is made only once.
pub(super) struct Output<S> {
    pub(super) room: Vec<S>,
    pub(super) len: usize,
}

impl<S: Symbol> Output<S> {
    pub(super) fn new() -> Self {
        Self {
            room: Vec::new(),
            len: 0,
        }
    }

    /// In the memory of an older one, with room for `len` more symbols that costs nothing if it is never used.
    pub(super) fn again(
        old: Option<Self>,
        before: impl ExactSizeIterator<Item = S>,
        len: usize,
    ) -> Self {
        let mut out = old.unwrap_or_else(Self::new);
        out.len = before.len();
        out.room.reserve(
            (out.len + len)
                .next_multiple_of(1 << 20)
                .saturating_sub(out.room.len()),
        );
        out.up_to(out.len)[..before.len()]
            .iter_mut()
            .zip(before)
            .for_each(|(to, v)| *to = v);
        out
    }

    pub(super) fn all(&self) -> &[S] {
        &self.room[..self.len]
    }

    /// Makes room for symbols up to number `end`, and for the slack.
    pub(super) fn up_to(&mut self, end: usize) -> &mut [S] {
        if self.room.len() < end + SLACK {
            self.room.resize(end + SLACK, S::default());
        }
        &mut self.room
    }

    /// The last 32 KiB.
    pub(super) fn window(&self) -> &[S] {
        &self.room[self.len - WINDOW..self.len]
    }

    pub(super) fn into_vec(mut self) -> Vec<S> {
        self.room.truncate(self.len);
        self.room
    }
}

/// How decoding stopped.
///
/// - `End`: After the final block.
/// - `Limit`: At a block boundary at or past the limit.
/// - `Full`: The output is full; decoding goes on inside this block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Stop {
    End,
    Limit,
    Full,
}

/// Decodes blocks. `out` starts with a window of what came before; symbols are appended to it.
///
/// - `inside`: In the middle of a block with codes, and whether it is the last one.
pub(super) struct Decoder<'a> {
    pub(super) bits: Bits<'a>,
    tables: Tables,
    inside: bool,
    pub(super) last: bool,
}

const SLACK: usize = 258 + 32;

impl<'a> Decoder<'a> {
    pub(super) fn new(data: &'a [u8], bit: usize) -> Self {
        Self {
            bits: Bits::new(data, bit),
            tables: Tables::new(),
            inside: false,
            last: false,
        }
    }

    /// Decodes until the stream ends, a block starts at or after bit `limit`, or `out` holds `room` symbols.
    pub(super) fn run<S: Symbol>(
        &mut self,
        out: &mut Output<S>,
        limit: usize,
        room: usize,
    ) -> Result<Stop, Broken> {
        loop {
            if !self.inside {
                if self.last {
                    return Ok(Stop::End);
                }
                let b = &mut self.bits;
                if b.position() >= limit {
                    return Ok(Stop::Limit);
                }
                b.refill();
                if b.past_end() {
                    return Err(Broken);
                }
                self.last = b.take(1) == 1;
                match b.take(2) {
                    0 => {
                        let position = b.position().div_ceil(8);
                        let head = b.data.get(position..position + 4).ok_or(Broken)?;
                        let (len, check) = (
                            u16::from_le_bytes([head[0], head[1]]),
                            u16::from_le_bytes([head[2], head[3]]),
                        );
                        let body = b
                            .data
                            .get(position + 4..position + 4 + len as usize)
                            .filter(|_| len == !check)
                            .ok_or(Broken)?;
                        let from = out.len;
                        out.len += body.len();
                        out.up_to(from + body.len())[from..]
                            .iter_mut()
                            .zip(body)
                            .for_each(|(to, &v)| *to = S::byte(v));
                        *b = Bits::new(b.data, (position + 4 + len as usize) * 8);
                        continue;
                    }
                    1 => {
                        let mut all = [0u8; 320];
                        all[..144].fill(8);
                        all[144..256].fill(9);
                        all[256..280].fill(7);
                        all[280..288].fill(8);
                        all[288..].fill(5);
                        self.prepare((all, 288, 32));
                    }
                    2 => {
                        let made_of = lengths(b).ok_or(Broken)?;
                        self.prepare(made_of);
                    }
                    _ => return Err(Broken),
                }
                self.inside = true;
            }
            if !self.symbols(out, room)? {
                return Ok(Stop::Full);
            }
            self.inside = false;
        }
    }

    fn prepare(&mut self, made_of: ([u8; 320], usize, usize)) {
        if self.tables.made_of.as_ref() != Some(&made_of) {
            let (all, literals, distances) = &made_of;
            table(
                &all[..*literals],
                LITERAL_BITS,
                literal_entry,
                &mut self.tables.literal,
            );
            let shortest = all[..256].iter().filter(|l| **l > 0).min();
            if shortest.is_some_and(|l| 2 * u32::from(*l) <= LITERAL_BITS) {
                pair(&mut self.tables.literal);
            }
            table(
                &all[*literals..literals + distances],
                DISTANCE_BITS,
                distance_entry,
                &mut self.tables.distance,
            );
            self.tables.made_of = Some(made_of);
        }
    }

    fn symbols<S: Symbol>(&mut self, out: &mut Output<S>, room: usize) -> Result<bool, Broken> {
        let mut b = Bits { ..self.bits };
        let (literal, distance) = (&self.tables.literal[..], &self.tables.distance[..]);
        let Some(first) = literal.first_chunk::<{ 1 << LITERAL_BITS }>() else {
            return Err(Broken);
        };
        let next = |b: &Bits| first[(b.hold & ((1 << LITERAL_BITS) - 1)) as usize];
        let mut n = out.len;
        let buffer = out.up_to(room.max(n));
        let done = loop {
            if n >= room {
                break false;
            }
            b.refill();
            let mut e = next(&b);
            if e & LITERAL != 0 {
                let to: &mut [S; 10] = buffer[n..].first_chunk_mut().ok_or(Broken)?;
                let (mut k, mut entries) = (0, 0);
                while e & LITERAL != 0 && entries < 5 {
                    b.skip(e & 63);
                    to[k] = S::byte((e >> 16) as u8);
                    to[k + 1] = S::byte((e >> 24) as u8);
                    k += 1 + (e >> 8 & 1) as usize;
                    entries += 1;
                    e = next(&b);
                }
                n += k;
                if entries == 5 {
                    continue;
                }
                b.refill();
            }
            if e & MORE != 0 {
                e = literal
                    [(e >> 16) as usize + (b.hold >> LITERAL_BITS) as usize % (1 << (e >> 8 & 31))];
                if e & LITERAL != 0 {
                    b.skip(e & 255);
                    buffer[n] = S::byte((e >> 16) as u8);
                    n += 1;
                    continue;
                }
            }
            if e & END != 0 {
                b.skip(e & 255);
                break true;
            }
            if e >> 16 == 0 {
                return Err(Broken);
            }
            b.skip(e & 255);
            let len = (e >> 16) as usize + b.take(e >> 8 & 31) as usize;
            let mut d = distance[(b.hold & ((1 << DISTANCE_BITS) - 1)) as usize];
            if d & MORE != 0 {
                d = distance[(d >> 16) as usize
                    + (b.hold >> DISTANCE_BITS) as usize % (1 << (d >> 8 & 31))];
            }
            if d >> 16 == 0 {
                return Err(Broken);
            }
            b.skip(d & 255);
            let back = (d >> 16) as usize + b.take(d >> 8 & 31) as usize;
            let from = n.checked_sub(back).ok_or(Broken)?;
            if back >= 16 {
                for k in (0..len).step_by(16) {
                    buffer.copy_within(from + k..from + k + 16, n + k);
                }
            } else {
                for k in 0..len {
                    buffer[n + k] = buffer[from + k];
                }
            }
            n += len;
        };
        if b.past_end() {
            return Err(Broken);
        }
        self.bits = b;
        out.len = n;
        Ok(done)
    }
}
