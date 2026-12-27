//! Deflate (RFC 1951) in a zlib wrapper, decoded by many threads.
//!
//! A deflate stream has no index, but its blocks can be recognised: the header of a block with its own codes has to
//! describe complete prefix codes, which random bits practically never do. So each thread takes a piece of the
//! stream, finds the first block in it and decodes from there. It does not know the 32 KiB before its start, so it
//! writes markers for the bytes copied from there, and they are filled in once the piece before is done. If a
//! piece did not start where the one before ended, the guess was wrong and the piece is decoded again from the
//! right bit: the result never depends on luck.

use crate::par;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};

/// Why a stream could not be used. The caller falls back to its own decoder, which may still salvage part of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Broken;

const WINDOW: usize = 1 << 15;
/// Symbols from here up stand for byte `symbol - MARKER` of the window before the piece.
const MARKER: u16 = 1 << 15;

const LENGTH: [(u16, u8); 29] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2),
    (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
];
const DISTANCE: [(u16, u8); 30] = [
    (1, 0), (2, 0), (3, 0), (4, 0), (5, 1), (7, 1), (9, 2), (13, 2), (17, 3), (25, 3), (33, 4), (49, 4), (65, 5), (97, 5), (129, 6),
    (193, 6), (257, 7), (385, 7), (513, 8), (769, 8), (1025, 9), (1537, 9), (2049, 10), (3073, 10), (4097, 11), (6145, 11), (8193, 12),
    (12289, 12), (16385, 13), (24577, 13),
];

/// Little-endian bit reader with at least 56 bits after a refill (zeros past the end).
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], bit: usize) -> Self {
        let mut b = Self { data, at: bit / 8, hold: 0, count: 0 };
        b.refill();
        b.skip((bit % 8) as u32);
        b
    }

    #[inline(always)]
    fn refill(&mut self) {
        if let Some(next) = self.data.get(self.at..self.at + 8) {
            let mut raw = [0; 8];
            raw.copy_from_slice(next);
            self.hold |= u64::from_le_bytes(raw) << self.count;
            self.at += (63 - self.count as usize) >> 3;
            self.count |= 56;
        } else {
            while self.count <= 56 {
                self.hold |= u64::from(self.data.get(self.at).copied().unwrap_or(0)) << self.count;
                self.at += 1;
                self.count += 8;
            }
        }
    }

    #[inline(always)]
    fn skip(&mut self, n: u32) {
        self.hold >>= n;
        self.count -= n;
    }

    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        let v = (self.hold & ((1 << n) - 1)) as u32;
        self.skip(n);
        v
    }

    /// The next bit's position in the stream.
    fn position(&self) -> usize {
        self.at * 8 - self.count as usize
    }

    fn past_end(&self) -> bool {
        self.position() > self.data.len() * 8
    }
}

/// Bits looked up at once; longer codes continue in a second table.
const LITERAL_BITS: u32 = 11;
const DISTANCE_BITS: u32 = 9;

// Table entries: code length in bits 0-7, and
//   literal: LITERAL | byte << 16, or both of two whose codes are short: LITERAL | TWO | first << 16 | second << 24
//   length or distance: extra bits in 8-12, base in 16-31
//   second table: MORE | its index bits in 8-12 | its start in 16-31
const LITERAL: u32 = 1 << 15;
const TWO: u32 = 1 << 8;
const MORE: u32 = 1 << 14;
const END: u32 = 1 << 13;
const BAD: u32 = 0;

struct Tables {
    literal: Vec<u32>,
    distance: Vec<u32>,
    /// The code lengths behind the tables, to keep them when the next block repeats them.
    made_of: Option<([u8; 320], usize, usize)>,
}

impl Tables {
    fn new() -> Self {
        Self { literal: Vec::new(), distance: Vec::new(), made_of: None }
    }
}

/// Whether `lengths` describe a complete prefix code; a lone code of one bit also passes when `lone` allows it.
fn complete(lengths: &[u8], lone: bool) -> bool {
    let mut left = 1i32 << 15;
    let mut used = 0;
    for &l in lengths.iter().filter(|l| **l > 0) {
        left -= 1 << (15 - l);
        used += 1;
    }
    left == 0 || lone && used <= 1 && left > 0
}

fn table(lengths: &[u8], bits: u32, entry: impl Fn(usize) -> u32, out: &mut Vec<u32>) {
    let mut next = [0u32; 17];
    let mut count = [0u32; 16];
    lengths.iter().for_each(|l| count[*l as usize] += 1);
    count[0] = 0;
    for l in 1..16 {
        next[l + 1] = (next[l] + count[l]) << 1;
    }
    out.clear();
    out.resize(1 << bits, BAD);
    let longest = lengths.iter().copied().max().map_or(0, u32::from);
    let sub = longest.saturating_sub(bits);
    for (symbol, &len) in lengths.iter().enumerate().filter(|(_, l)| **l > 0) {
        let len = u32::from(len);
        let code = next[len as usize];
        next[len as usize] += 1;
        let code = code.reverse_bits() >> (32 - len);
        let e = entry(symbol) | len;
        if len <= bits {
            for i in (code as usize..1 << bits).step_by(1 << len) {
                out[i] = e;
            }
        } else {
            let first = code as usize & ((1 << bits) - 1);
            if out[first] == BAD {
                out[first] = MORE | sub << 8 | (out.len() as u32) << 16 | bits;
                out.resize(out.len() + (1 << sub), BAD);
            }
            let start = (out[first] >> 16) as usize;
            for i in ((code >> bits) as usize..1 << sub).step_by(1 << (len - bits)) {
                out[start + i] = e;
            }
        }
    }
}

/// Puts two literals into one entry where their codes fit together.
fn pair(table: &mut [u32]) {
    let single = |e: u32| (e & (LITERAL | TWO) == LITERAL).then_some(e & 255);
    // From the top, so that what follows a code, further down, is still as it was.
    for i in (0..1 << LITERAL_BITS).rev() {
        let e = table[i];
        let Some(len) = single(e) else { continue };
        let next = table[i >> len];
        // The bits that stand for the second code must all be there.
        if let Some(more) = single(next).filter(|more| len + more <= LITERAL_BITS) {
            table[i] = LITERAL | TWO | (len + more) | (e & 0xff_0000) | (next & 0xff_0000) << 8;
        }
    }
}

fn literal_entry(symbol: usize) -> u32 {
    match symbol {
        0..=255 => LITERAL | (symbol as u32) << 16,
        256 => END,
        _ => LENGTH.get(symbol - 257).map_or(BAD, |&(base, extra)| u32::from(base) << 16 | u32::from(extra) << 8),
    }
}

fn distance_entry(symbol: usize) -> u32 {
    DISTANCE.get(symbol).map_or(BAD, |&(base, extra)| u32::from(base) << 16 | u32::from(extra) << 8)
}

/// Reads the code lengths of a dynamic block, just after its type.
fn lengths(b: &mut Bits) -> Option<([u8; 320], usize, usize)> {
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let (literals, distances, codes) = (b.take(5) as usize + 257, b.take(5) as usize + 1, b.take(4) as usize + 4);
    if literals > 286 || distances > 30 {
        return None;
    }
    let mut first = [0u8; 19];
    for &i in &ORDER[..codes] {
        if b.count < 3 {
            b.refill();
        }
        first[i] = b.take(3) as u8;
    }
    if !complete(&first, false) {
        return None;
    }
    // Codes of at most seven bits: one small table on the stack, as this runs for every guessed start.
    let mut quick = [0u8; 128];
    let mut code = 0u32;
    for len in 1..=7u8 {
        for (symbol, _) in first.iter().enumerate().filter(|(_, l)| **l == len) {
            let r = code.reverse_bits() >> (32 - u32::from(len));
            for i in (r as usize..128).step_by(1 << len) {
                quick[i] = (symbol as u8) << 3 | len;
            }
            code += 1;
        }
        code <<= 1;
    }
    let mut all = [0u8; 320];
    let mut n = 0;
    while n < literals + distances {
        if b.count < 14 {
            b.refill();
        }
        let e = quick[(b.hold & 127) as usize];
        b.skip(u32::from(e & 7));
        let (value, times) = match e >> 3 {
            v @ 0..=15 => {
                all[n] = v;
                n += 1;
                continue;
            }
            16 => (*all[..n].last()?, 3 + b.take(2) as usize),
            17 => (0, 3 + b.take(3) as usize),
            _ => (0, 11 + b.take(7) as usize),
        };
        if n + times > literals + distances {
            return None;
        }
        all[n..n + times].fill(value);
        n += times;
    }
    let usable = all[256] > 0 && complete(&all[..literals], false) && complete(&all[literals..n], true);
    (usable && !b.past_end()).then_some((all, literals, distances))
}

/// Room for symbols: bytes, or 16-bit symbols while markers are possible.
trait Symbol: Copy + Default {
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
struct Output<S> {
    room: Vec<S>,
    len: usize,
}

impl<S: Symbol> Output<S> {
    fn new() -> Self {
        Self { room: Vec::new(), len: 0 }
    }

    /// In the memory of an older one, with room for `len` more symbols that costs nothing if it is never used.
    fn again(old: Option<Self>, before: impl ExactSizeIterator<Item = S>, len: usize) -> Self {
        let mut out = old.unwrap_or_else(Self::new);
        out.len = before.len();
        // Rounded, so that it does for the next one too.
        out.room.reserve((out.len + len).next_multiple_of(1 << 20).saturating_sub(out.room.len()));
        out.up_to(out.len)[..before.len()].iter_mut().zip(before).for_each(|(to, v)| *to = v);
        out
    }

    fn all(&self) -> &[S] {
        &self.room[..self.len]
    }

    /// Makes room for symbols up to number `end`, and for the slack.
    fn up_to(&mut self, end: usize) -> &mut [S] {
        if self.room.len() < end + SLACK {
            self.room.resize(end + SLACK, S::default());
        }
        &mut self.room
    }

    /// The last 32 KiB.
    fn window(&self) -> &[S] {
        &self.room[self.len - WINDOW..self.len]
    }

    fn into_vec(mut self) -> Vec<S> {
        self.room.truncate(self.len);
        self.room
    }
}

/// How decoding stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stop {
    /// After the final block.
    End,
    /// At a block boundary at or past the limit.
    Limit,
    /// The output is full; decoding goes on inside this block.
    Full,
}

/// Decodes blocks. `out` starts with a window of what came before; symbols are appended to it.
struct Decoder<'a> {
    bits: Bits<'a>,
    tables: Tables,
    /// In the middle of a block with codes, and whether it is the last one.
    inside: bool,
    last: bool,
}

/// Longest copy, plus what the fast loop may write past it.
const SLACK: usize = 258 + 32;

impl<'a> Decoder<'a> {
    fn new(data: &'a [u8], bit: usize) -> Self {
        Self { bits: Bits::new(data, bit), tables: Tables::new(), inside: false, last: false }
    }

    /// Decodes until the stream ends, a block starts at or after bit `limit`, or `out` holds `room` symbols.
    fn run<S: Symbol>(&mut self, out: &mut Output<S>, limit: usize, room: usize) -> Result<Stop, Broken> {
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
                        let (len, check) = (u16::from_le_bytes([head[0], head[1]]), u16::from_le_bytes([head[2], head[3]]));
                        let body = b.data.get(position + 4..position + 4 + len as usize).filter(|_| len == !check).ok_or(Broken)?;
                        let from = out.len;
                        out.len += body.len();
                        out.up_to(from + body.len())[from..].iter_mut().zip(body).for_each(|(to, &v)| *to = S::byte(v));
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
            table(&all[..*literals], LITERAL_BITS, literal_entry, &mut self.tables.literal);
            let shortest = all[..256].iter().filter(|l| **l > 0).min();
            if shortest.is_some_and(|l| 2 * u32::from(*l) <= LITERAL_BITS) {
                pair(&mut self.tables.literal);
            }
            table(&all[*literals..literals + distances], DISTANCE_BITS, distance_entry, &mut self.tables.distance);
            self.tables.made_of = Some(made_of);
        }
    }

    /// Decodes symbols up to the end of the block (`true`) or a full output (`false`).
    fn symbols<S: Symbol>(&mut self, out: &mut Output<S>, room: usize) -> Result<bool, Broken> {
        // Of its own, so that it stays in registers.
        let mut b = Bits { ..self.bits };
        let (literal, distance) = (&self.tables.literal[..], &self.tables.distance[..]);
        let Some(first) = literal.first_chunk::<{ 1 << LITERAL_BITS }>() else { return Err(Broken) };
        let next = |b: &Bits| first[(b.hold & ((1 << LITERAL_BITS) - 1)) as usize];
        let mut n = out.len;
        // Initialised room of known size, so that the loop only checks once a symbol.
        let buffer = out.up_to(room.max(n));
        let done = loop {
            if n >= room {
                break false;
            }
            b.refill();
            let mut e = next(&b);
            if e & LITERAL != 0 {
                // One refill is enough for five entries of the first table.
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
                // After five there may be too few bits for the next.
                if entries == 5 {
                    continue;
                }
                b.refill();
            }
            if e & MORE != 0 {
                e = literal[(e >> 16) as usize + (b.hold >> LITERAL_BITS) as usize % (1 << (e >> 8 & 31))];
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
            // Every length and distance is at least one; unused and forbidden codes have none.
            if e >> 16 == 0 {
                return Err(Broken);
            }
            b.skip(e & 255);
            let len = (e >> 16) as usize + b.take(e >> 8 & 31) as usize;
            let mut d = distance[(b.hold & ((1 << DISTANCE_BITS) - 1)) as usize];
            if d & MORE != 0 {
                d = distance[(d >> 16) as usize + (b.hold >> DISTANCE_BITS) as usize % (1 << (d >> 8 & 31))];
            }
            if d >> 16 == 0 {
                return Err(Broken);
            }
            b.skip(d & 255);
            let back = (d >> 16) as usize + b.take(d >> 8 & 31) as usize;
            let from = n.checked_sub(back).ok_or(Broken)?;
            if back >= 16 {
                // In steps of 16, up to 15 past the end; the slack is there for it.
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
        // Zeros past the end decode as something: only what the stream really holds counts.
        if b.past_end() {
            return Err(Broken);
        }
        self.bits = b;
        out.len = n;
        Ok(done)
    }
}

/// For four code lengths of three bits, the part of all codes that they take, in 128ths.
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

/// The first bit from `from` up to `to` where a block with its own codes could start (not the final one, which
/// would only cost a guess).
fn find_block(data: &[u8], from: usize, to: usize) -> Option<usize> {
    /// Starts looked at together.
    const MANY: usize = 40;
    // At least 57 bits.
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
        // Not final, type 2, and neither number of codes one of the two that are too large: about one in nine.
        let literals = w >> 4 & w >> 5 & w >> 6 & w >> 7;
        let distances = w >> 9 & w >> 10 & w >> 11 & w >> 12;
        let mut fits = !w & !(w >> 1) & w >> 2 & !literals & !distances & ((1 << MANY) - 1);
        while fits != 0 {
            let i = fits.trailing_zeros() as usize;
            fits &= fits - 1;
            if bit + i >= to {
                return None;
            }
            // The lengths of the codes for lengths must make a complete code: about one in two hundred.
            let codes = (w >> (i + 13) & 15) + 4;
            let own = window(bit + i + 17) & ((1 << (3 * codes)) - 1);
            let share: u16 = (0..5).map(|k| SHARES[(own >> (12 * k)) as usize & 0xfff]).sum();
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
struct Piece {
    /// Its first and last bit.
    start: usize,
    stop: usize,
    ended: bool,
    /// The beginning, with markers; bytes from where the last 32 KiB held none.
    marked: Output<u16>,
    plain: Output<u8>,
    /// What `plain` was decoded behind, at its front.
    lead: usize,
}

/// Longest output of one piece. A stream that expands beyond all expectation is left to the caller.
const MAX_PIECE: usize = 128 << 20;
/// Bytes decoded at once.
const STEP: usize = 1 << 18;
/// A round ends early when it has filled this much memory.
const ROUND: usize = 1 << 30;

/// Memory of pieces that are no longer needed: to get it from the system costs as much as to fill it.
type Spare = Mutex<Vec<(Output<u16>, Output<u8>)>>;

/// Pieces that hold more symbols give their memory back.
const SPARED: usize = 1 << 23;

#[path = "native.rs"]
mod native;

/// `spent` counts the output of all pieces of a round, which stop at `most`.
fn decode_piece(data: &[u8], start: usize, limit: usize, spent: &AtomicUsize, most: usize, spare: &Spare) -> Result<Piece, Broken> {
    let mut d = Decoder::new(data, start);
    let (old_marked, old_plain) = spare.lock().ok().and_then(|mut s| s.pop()).unzip();
    let markers = (0..WINDOW).map(|i| MARKER + i as u16);
    let mut marked = Output::again(old_marked, markers, (limit - start) / 8 * 5 + STEP);
    // In steps, to notice when the markers have gone.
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
        // Image rows can consume the output directly if it includes space for
        // the head. Only the last window is read by the decoder.
        lead = marked.len - WINDOW;
        // Most streams that hold much are hardly compressed.
        plain = Output::again(Some(plain), marked.all()[WINDOW..].iter().map(|v| *v as u8), (limit - start) / 8 * 5 / 4 + STEP);
        while stop == Stop::Full {
            if plain.len > MAX_PIECE || marked.len >= MAX_PIECE || spent.fetch_add(STEP, Ordering::Relaxed) > most {
                return Err(Broken);
            }
            let room = plain.len + STEP;
            stop = d.run(&mut plain, 0, room)?;
            let at = d.bits.position();
            if stop == Stop::Limit && at < limit {
                let (how, next) = native::blocks(data, at, limit, &mut plain, spent, most)?;
                return Ok(Piece { start, stop: next, ended: how == Stop::End, marked, plain, lead });
            }
        }
    }
    Ok(Piece { start, stop: d.bits.position(), ended: stop == Stop::End, marked, plain, lead })
}

impl Piece {
    /// Bytes this piece decodes to.
    fn len(&self) -> usize {
        self.marked.len - WINDOW + self.plain.len - self.lead
    }

    /// The last 32 KiB of output after this piece, given those before it.
    fn window_after(&self, before: &[u8]) -> Vec<u8> {
        if self.plain.len - self.lead >= WINDOW {
            return self.plain.window().to_vec();
        }
        let mut w: Vec<u8> = before.to_vec();
        let resolve = |v: &u16| if *v < MARKER { *v as u8 } else { before[(*v - MARKER) as usize] };
        let own = &self.marked.all()[WINDOW..];
        w.extend(own[own.len().saturating_sub(WINDOW)..].iter().map(resolve));
        w.extend(&self.plain.all()[self.lead..]);
        w.split_off(w.len() - WINDOW)
    }

    /// The bytes, given the 32 KiB before. `out` is as long as they are.
    fn resolve(&self, before: &[u8], out: &mut [u8]) {
        let own = &self.marked.all()[WINDOW..];
        let (first, rest) = out.split_at_mut(own.len());
        self.head(before, first);
        rest.copy_from_slice(&self.plain.all()[self.lead..]);
    }

    fn head(&self, before: &[u8], first: &mut [u8]) {
        let own = &self.marked.all()[WINDOW..];
        // What each symbol stands for: bytes for themselves, and markers for one of those before.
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

/// Where the deflate data of a zlib stream begins. `None` for another method or a preset dictionary.
fn header(data: &[u8]) -> Option<usize> {
    let &[method, flags, ..] = data else { return None };
    let ok = method & 15 == 8 && method >> 4 <= 7 && flags & 32 == 0 && (u16::from(method) << 8 | u16::from(flags)) % 31 == 0;
    ok.then_some(2)
}

/// Decodes a zlib stream in pieces of `piece` compressed bytes, a few per thread at a time. `round` gets the bytes in
/// order, in parts of any length, and says whether it wants more; the rest of the stream is then not looked at.
/// Memory stays at one round, whatever the size of the stream. The checksum at the end is not compared.
pub fn stream(data: &[u8], piece: usize, mut round: impl FnMut(Vec<Vec<u8>>) -> Result<bool, Broken>) -> Result<(), Broken> {
    rounds(data, piece, 2 * par::threads(), usize::MAX, |pieces| {
        let mut jobs = pieces;
        par::chunks_mut(&mut jobs, 1, || (), |(), _, job| {
            let (piece, before) = &mut job[0];
            let head = piece.marked.len - WINDOW;
            let mut bytes = std::mem::take(&mut piece.plain.room);
            bytes.resize(piece.plain.len.max(head), 0);
            piece.head(before, &mut bytes[..head]);
            piece.plain.room = bytes;
        });
        round(jobs.into_iter().map(|(piece, _)| piece.plain.room).collect())
    })
}

/// What [`ahead`] finds in a stream, in order.
pub enum Found {
    /// The next bytes, behind some room.
    Bytes(Vec<u8>),
    Damage,
    End,
}

/// Memory that is used again is not larger than this.
const REUSED: usize = 1 << 27;

/// Decodes one stream after the other. `each` is told the number of the stream and what was found in it, and gives back
/// memory that it no longer needs, or `None` to end; while it is busy, the next bytes are decoded. There are `room`
/// zeros or old bytes before those of each part.
pub fn ahead(streams: &[&[u8]], piece: usize, room: usize, mut each: impl FnMut(usize, Found) -> Option<Vec<u8>>) {
    let (give, take) = mpsc::sync_channel(1);
    let (back, old) = mpsc::channel::<Vec<u8>>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut kept = Vec::new();
            for (i, data) in streams.iter().enumerate() {
                let mut stream = Stream::new(data, piece, par::threads(), usize::MAX);
                loop {
                    let found = match &mut stream {
                        Ok(stream) if stream.ended => Found::End,
                        Ok(stream) => stream.round().map_or(Found::Damage, |pieces| {
                            let len = room + pieces.iter().map(|p| p.0.len()).sum::<usize>();
                            kept.extend(old.try_iter());
                            let mut bytes = match kept.iter().position(|v: &Vec<u8>| v.capacity() >= len) {
                                Some(i) => kept.swap_remove(i),
                                // Fresh memory is empty already, and those who fill it get it from the system on their
                                // threads. A little more of it does for the next bytes too.
                                None => vec![0; len + len / 8],
                            };
                            kept.truncate(2);
                            bytes.resize(len, 0);
                            gather(&pieces, &mut bytes[room..]);
                            stream.reuse(pieces);
                            Found::Bytes(bytes)
                        }),
                        Err(Broken) => Found::Damage,
                    };
                    let more = matches!(found, Found::Bytes(_));
                    if give.send((i, found)).is_err() {
                        return;
                    }
                    if !more {
                        break;
                    }
                }
            }
        });
        for (i, found) in take {
            let Some(memory) = each(i, found) else { break };
            if memory.capacity() <= REUSED {
                // If the other thread is done, nobody needs it.
                let _ = back.send(memory);
            }
        }
    });
}

/// Takes the bytes of a stream in large parts: `room` makes room for some, and `full` is told that it has been filled.
pub trait Sink {
    fn room(&mut self, len: usize) -> &mut [u8];
    fn full(&mut self) -> bool;
}

/// The bytes of all pieces one after the other. `out` is as long as they are.
fn gather(pieces: &Round, mut out: &mut [u8]) {
    let mut slots = Vec::with_capacity(pieces.len());
    for (piece, before) in pieces {
        let (slot, after) = out.split_at_mut(piece.len());
        out = after;
        slots.push((piece, before, slot));
    }
    par::chunks_mut(&mut slots, 1, || (), |(), _, slot| {
        let (piece, before, slot) = &mut slot[0];
        piece.resolve(before, slot);
    });
}

/// Pieces that follow each other, each with the 32 KiB before it.
type Round = Vec<(Piece, Vec<u8>)>;

/// `count` is the number of pieces of a round, and `most` that of all bytes. While `round` is busy with one, the next
/// is decoded.
fn rounds(data: &[u8], piece: usize, count: usize, most: usize, mut round: impl FnMut(Round) -> Result<bool, Broken>) -> Result<(), Broken> {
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

struct Stream<'a> {
    data: &'a [u8],
    piece: usize,
    count: usize,
    most: usize,
    /// The next bit, the bytes before it, and how many there were so far.
    at: usize,
    window: Vec<u8>,
    before: usize,
    ended: bool,
    spare: Spare,
}

impl<'a> Stream<'a> {
    fn reuse(&self, pieces: Round) {
        let Ok(mut spare) = self.spare.lock() else { return };
        let memory = pieces.into_iter().map(|(p, _)| (p.marked, p.plain));
        spare.extend(memory.filter(|(marked, plain)| marked.room.len().max(plain.room.len()) <= SPARED));
    }

    fn new(data: &'a [u8], piece: usize, count: usize, most: usize) -> Result<Self, Broken> {
        let at = header(data).ok_or(Broken)? * 8;
        Ok(Self { data, piece, count, most, at, window: vec![0u8; WINDOW], before: 0, ended: false, spare: Spare::default() })
    }

    fn round(&mut self) -> Result<Round, Broken> {
        let Self { data, piece, most, .. } = *self;
        let first = self.before;
        let base = self.at / 8;
        let count = data.len().saturating_sub(base).div_ceil(piece).clamp(1, self.count);
        let limit = |i: usize| (base + (i + 1) * piece).min(data.len()) * 8;
        let spent = AtomicUsize::new(0);
        let at = self.at;
        let guesses = par::map(count, |i| {
            let start = if i == 0 { Some(at) } else { find_block(data, (base + i * piece) * 8, limit(i)) };
            start.and_then(|start| decode_piece(data, start, limit(i).max(start + 1), &spent, most.min(ROUND), &self.spare).ok())
        });
        let mut pieces = Vec::new();
        for (i, guess) in guesses.into_iter().enumerate() {
            // A long block may have run past all of the next piece.
            if self.ended || i > 0 && self.at >= limit(i) {
                continue;
            }
            if guess.is_none() && self.before - first > ROUND / 2 {
                break;
            }
            // What starts where the stream really is can be used. Before it there may be a block of another kind, and
            // if nothing fits, the piece is decoded again.
            let mut found = Vec::new();
            let mut guess = guess.filter(|p| p.start >= self.at);
            if let Some(p) = guess.take_if(|p| p.start > self.at) {
                let gap = decode_piece(data, self.at, p.start, &AtomicUsize::new(0), usize::MAX, &self.spare)?;
                if !gap.ended && gap.stop == p.start {
                    guess = Some(p);
                }
                (self.at, self.ended) = (gap.stop, gap.ended);
                found.push(gap);
            }
            if let Some(p) = guess {
                found.push(p);
            } else if !self.ended && self.at < limit(i) || found.is_empty() {
                found.push(decode_piece(data, self.at, limit(i).max(self.at + 1), &AtomicUsize::new(0), usize::MAX, &self.spare)?);
            }
            for piece in found {
                // Only what was decoded so far can be copied from.
                let known = WINDOW.saturating_sub(self.before);
                if known > 0 && piece.marked.all()[WINDOW..].iter().any(|v| (*v).checked_sub(MARKER).is_some_and(|k| usize::from(k) < known)) {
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

/// Decodes a whole stream on all threads. `None` if it is damaged or longer than `limit`.
pub fn whole(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let piece = data.len().div_ceil(6 * par::threads()).clamp(1 << 16, 1 << 20);
    let mut out = Vec::new();
    rounds(data, piece, usize::MAX, limit, |pieces| {
        let (from, len) = (out.len(), pieces.iter().map(|p| p.0.len()).sum());
        if from == 0 {
            // Mostly all at once, so that nothing is cleared or moved.
            out = vec![0; len];
        } else {
            out.resize(from + len, 0);
        }
        gather(&pieces, &mut out[from..]);
        Ok(true)
    })
    .ok()?;
    Some(out)
}

/// What can be read of a damaged stream behind the first `skip` bytes, but for the last kilobyte before the damage. In
/// large parts for `sink`, on this thread.
pub fn salvage(data: &[u8], mut skip: usize, sink: &mut impl Sink) {
    const PART: usize = 1 << 26;
    let mut out = Output::new();
    let Some(start) = header(data) else { return };
    let mut d = Decoder::new(data, start * 8);
    let mut given = 0;
    loop {
        let before = out.len;
        let stop = d.run(&mut out, usize::MAX, before + (1 << 10));
        if stop.is_err() {
            out.len = before;
        }
        let ended = stop != Ok(Stop::Full);
        if ended || out.len >= PART {
            let new = &out.room[given..out.len];
            let new = &new[skip.min(new.len())..];
            skip -= out.len - given - new.len();
            if !new.is_empty() {
                sink.room(new.len()).copy_from_slice(new);
                if !sink.full() {
                    return;
                }
            }
            if ended {
                return;
            }
            out.room.copy_within(out.len - WINDOW..out.len, 0);
            (out.len, given) = (WINDOW, WINDOW);
        }
    }
}

/// Decodes a whole stream in order on this thread: what the parallel decoder must equal.
pub fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>, Broken> {
    let mut d = Decoder::new(data, header(data).ok_or(Broken)? * 8);
    let mut out = Output::new();
    while out.len <= limit {
        let room = out.len + (1 << 20);
        if d.run(&mut out, usize::MAX, room)? == Stop::End {
            return Ok(out.into_vec());
        }
    }
    Err(Broken)
}
