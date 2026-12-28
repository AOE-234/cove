//! Pieces of a stream decoded side by side, in rounds. While one round is used, the next is decoded.
//!
//! A block with its own codes starts where its type says so, it is not the final one, and neither number of codes
//! is one of the two that are too large: about one bit in nine. The lengths of its first code must then make a
//! complete one: about one in two hundred of those.
//!
//! A long block may have run past all of the next piece. What starts where the stream really is can be used;
//! before it there may be a block of another kind, and if nothing fits, the piece is decoded again. Pieces are
//! decoded in steps, to notice when the markers have gone. One that expands beyond `MAX_PIECE` is left to the
//! caller, and a round ends early at `ROUND` bytes.

use super::*;

const SHARES: [u16; 1 << 12] = {
    let mut all = [0; 1 << 12];
    let mut i = 0;
    while i < all.len() {
        let mut k = 0;
        while k < 12 {
            let len = i >> k & 7;
            if len > 0 {
                all[i] += 128 >> len;
            }
            k += 3;
        }
        i += 1;
    }
    all
};

fn find_block(data: &[u8], from: usize, to: usize) -> Option<usize> {
    const MANY: usize = 40;
    let window = |bit: usize| {
        let at = bit / 8;
        let next = match data.get(at..at + 8) {
            Some(next) => next.try_into().unwrap(),
            None => std::array::from_fn(|i| data.get(at + i).copied().unwrap_or(0)),
        };
        u64::from_le_bytes(next) >> (bit % 8)
    };
    let mut bit = from;
    while bit < to {
        let w = window(bit);
        let literals = w >> 4 & w >> 5 & w >> 6 & w >> 7;
        let distances = w >> 9 & w >> 10 & w >> 11 & w >> 12;
        let mut fits = !w & !(w >> 1) & w >> 2 & !literals & !distances & ((1 << MANY) - 1);
        while fits != 0 {
            let i = fits.trailing_zeros() as usize;
            fits &= fits - 1;
            if bit + i >= to {
                return None;
            }
            let codes = (w >> (i + 13) & 15) + 4;
            let own = window(bit + i + 17) & ((1 << (3 * codes)) - 1);
            let share: u16 = (0..5)
                .map(|k| SHARES[(own >> (12 * k)) as usize & 0xfff])
                .sum();
            if share != 128 {
                continue;
            }
            let mut b = Bits::new(data, bit + i);
            b.refill();
            b.skip(3);
            if lengths(&mut b).is_some() {
                return Some(bit + i);
            }
        }
        bit += MANY;
    }
    None
}

/// One decoded piece of the stream.
///
/// - `start`: Its first and last bit.
/// - `marked`: The beginning, with markers; bytes from where the last 32 KiB held none.
/// - `lead`: What `plain` was decoded behind, at its front.
pub(super) struct Piece {
    pub(super) start: usize,
    pub(super) stop: usize,
    pub(super) ended: bool,
    pub(super) marked: Output<u16>,
    pub(super) plain: Output<u8>,
    lead: usize,
}

/// Longest output of one piece. A stream that expands beyond all expectation is left to the caller.
pub(super) const MAX_PIECE: usize = 128 << 20;

/// Bytes decoded at once.
pub(super) const STEP: usize = 1 << 18;

const ROUND: usize = 1 << 30;

type Spare = Mutex<Vec<(Output<u16>, Output<u8>)>>;

const SPARED: usize = 1 << 23;

fn decode_piece(
    data: &[u8],
    start: usize,
    limit: usize,
    spent: &AtomicUsize,
    most: usize,
    spare: &Spare,
) -> Result<Piece, Broken> {
    let mut d = Decoder::new(data, start);
    let (old_marked, old_plain) = spare.lock().ok().and_then(|mut s| s.pop()).unzip();
    let markers = (0..WINDOW).map(|i| MARKER + i as u16);
    let mut marked = Output::again(old_marked, markers, (limit - start) / 8 * 5 + STEP);
    let mut stop = Stop::Full;
    while stop == Stop::Full && marked.len < MAX_PIECE {
        if spent.fetch_add(4 * WINDOW, Ordering::Relaxed) > most {
            return Err(Broken);
        }
        let room = marked.len + 2 * WINDOW;
        stop = d.run(&mut marked, limit, room)?;
        if marked.window().iter().all(|v| *v < MARKER) {
            break;
        }
    }
    let mut plain = old_plain.unwrap_or_else(Output::new);
    plain.len = 0;
    let mut lead = 0;
    if stop == Stop::Full {
        lead = marked.len - WINDOW;
        plain = Output::again(
            Some(plain),
            marked.all()[WINDOW..].iter().map(|v| *v as u8),
            (limit - start) / 8 * 5 / 4 + STEP,
        );
        while stop == Stop::Full {
            if plain.len > MAX_PIECE
                || marked.len >= MAX_PIECE
                || spent.fetch_add(STEP, Ordering::Relaxed) > most
            {
                return Err(Broken);
            }
            let room = plain.len + STEP;
            stop = d.run(&mut plain, 0, room)?;
            let at = d.bits.position();
            if stop == Stop::Limit && at < limit {
                let (how, next) = native::blocks(data, at, limit, &mut plain, spent, most)?;
                return Ok(Piece {
                    start,
                    stop: next,
                    ended: how == Stop::End,
                    marked,
                    plain,
                    lead,
                });
            }
        }
    }
    Ok(Piece {
        start,
        stop: d.bits.position(),
        ended: stop == Stop::End,
        marked,
        plain,
        lead,
    })
}

impl Piece {
    /// Bytes this piece decodes to.
    pub(super) fn len(&self) -> usize {
        self.marked.len - WINDOW + self.plain.len - self.lead
    }

    fn window_after(&self, before: &[u8]) -> Vec<u8> {
        if self.plain.len - self.lead >= WINDOW {
            return self.plain.window().to_vec();
        }
        let mut w: Vec<u8> = before.to_vec();
        let resolve = |v: &u16| {
            if *v < MARKER {
                *v as u8
            } else {
                before[(*v - MARKER) as usize]
            }
        };
        let own = &self.marked.all()[WINDOW..];
        w.extend(own[own.len().saturating_sub(WINDOW)..].iter().map(resolve));
        w.extend(&self.plain.all()[self.lead..]);
        w.split_off(w.len() - WINDOW)
    }

    fn resolve(&self, before: &[u8], out: &mut [u8]) {
        let own = &self.marked.all()[WINDOW..];
        let (first, rest) = out.split_at_mut(own.len());
        self.head(before, first);
        rest.copy_from_slice(&self.plain.all()[self.lead..]);
    }

    pub(super) fn head(&self, before: &[u8], first: &mut [u8]) {
        let own = &self.marked.all()[WINDOW..];
        let mut meaning = [0; 1 << 16];
        for (i, v) in meaning.iter_mut().take(256).enumerate() {
            *v = i as u8;
        }
        meaning[usize::from(MARKER)..].copy_from_slice(before);
        for (to, v) in first.iter_mut().zip(own) {
            *to = meaning[usize::from(*v)];
        }
    }
}

/// The bytes of all pieces one after the other. `out` is as long as they are.
pub(super) fn gather(pieces: &Round, mut out: &mut [u8]) {
    let mut slots = Vec::with_capacity(pieces.len());
    for (piece, before) in pieces {
        let (slot, after) = out.split_at_mut(piece.len());
        out = after;
        slots.push((piece, before, slot));
    }
    par::chunks_mut(
        &mut slots,
        1,
        || (),
        |(), _, slot| {
            let (piece, before, slot) = &mut slot[0];
            piece.resolve(before, slot);
        },
    );
}

type Round = Vec<(Piece, Vec<u8>)>;

/// `count` is the number of pieces of a round, and `most` that of all bytes. While `round` is busy with one, the next
/// is decoded.
pub(super) fn rounds(
    data: &[u8],
    piece: usize,
    count: usize,
    most: usize,
    mut round: impl FnMut(Round) -> Result<bool, Broken>,
) -> Result<(), Broken> {
    let mut stream = Stream::new(data, piece, count, most)?;
    let mut pieces = stream.round()?;
    while !stream.ended {
        let (more, next) = std::thread::scope(|scope| {
            let next = scope.spawn(|| stream.round());
            (round(pieces), next.join())
        });
        if !more? {
            return Ok(());
        }
        pieces = next.map_err(|_| Broken)??;
    }
    round(pieces).map(|_| ())
}

/// - `at`: The next bit, the bytes before it, and how many there were so far.
pub(super) struct Stream<'a> {
    pub(super) data: &'a [u8],
    pub(super) piece: usize,
    pub(super) count: usize,
    pub(super) most: usize,
    pub(super) at: usize,
    pub(super) window: Vec<u8>,
    pub(super) before: usize,
    pub(super) ended: bool,
    spare: Spare,
}

impl<'a> Stream<'a> {
    pub(super) fn reuse(&self, pieces: Round) {
        let Ok(mut spare) = self.spare.lock() else {
            return;
        };
        let memory = pieces.into_iter().map(|(p, _)| (p.marked, p.plain));
        spare.extend(
            memory.filter(|(marked, plain)| marked.room.len().max(plain.room.len()) <= SPARED),
        );
    }

    pub(super) fn new(
        data: &'a [u8],
        piece: usize,
        count: usize,
        most: usize,
    ) -> Result<Self, Broken> {
        let at = header(data).ok_or(Broken)? * 8;
        Ok(Self {
            data,
            piece,
            count,
            most,
            at,
            window: vec![0u8; WINDOW],
            before: 0,
            ended: false,
            spare: Spare::default(),
        })
    }

    pub(super) fn round(&mut self) -> Result<Round, Broken> {
        let Self {
            data, piece, most, ..
        } = *self;
        let first = self.before;
        let base = self.at / 8;
        let count = data
            .len()
            .saturating_sub(base)
            .div_ceil(piece)
            .clamp(1, self.count);
        let limit = |i: usize| (base + (i + 1) * piece).min(data.len()) * 8;
        let spent = AtomicUsize::new(0);
        let at = self.at;
        let guesses = par::map(count, |i| {
            let start = if i == 0 {
                Some(at)
            } else {
                find_block(data, (base + i * piece) * 8, limit(i))
            };
            start.and_then(|start| {
                decode_piece(
                    data,
                    start,
                    limit(i).max(start + 1),
                    &spent,
                    most.min(ROUND),
                    &self.spare,
                )
                .ok()
            })
        });
        let mut pieces = Vec::new();
        for (i, guess) in guesses.into_iter().enumerate() {
            if self.ended || i > 0 && self.at >= limit(i) {
                continue;
            }
            if guess.is_none() && self.before - first > ROUND / 2 {
                break;
            }
            let mut found = Vec::new();
            let mut guess = guess.filter(|p| p.start >= self.at);
            if let Some(p) = guess.take_if(|p| p.start > self.at) {
                let gap = decode_piece(
                    data,
                    self.at,
                    p.start,
                    &AtomicUsize::new(0),
                    usize::MAX,
                    &self.spare,
                )?;
                if !gap.ended && gap.stop == p.start {
                    guess = Some(p);
                }
                (self.at, self.ended) = (gap.stop, gap.ended);
                found.push(gap);
            }
            if let Some(p) = guess {
                found.push(p);
            } else if !self.ended && self.at < limit(i) || found.is_empty() {
                found.push(decode_piece(
                    data,
                    self.at,
                    limit(i).max(self.at + 1),
                    &AtomicUsize::new(0),
                    usize::MAX,
                    &self.spare,
                )?);
            }
            for piece in found {
                let known = WINDOW.saturating_sub(self.before);
                if known > 0
                    && piece.marked.all()[WINDOW..].iter().any(|v| {
                        (*v).checked_sub(MARKER)
                            .is_some_and(|k| usize::from(k) < known)
                    })
                {
                    return Err(Broken);
                }
                (self.at, self.ended) = (piece.stop, piece.ended);
                self.before = self.before.saturating_add(piece.len());
                if self.before > most {
                    return Err(Broken);
                }
                let next = piece.window_after(&self.window);
                pieces.push((piece, std::mem::replace(&mut self.window, next)));
            }
        }
        Ok(pieces)
    }
}
