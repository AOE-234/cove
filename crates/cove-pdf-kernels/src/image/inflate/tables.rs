//! The prefix codes of a block as tables. `LITERAL_BITS` or `DISTANCE_BITS` are looked up at once; longer codes
//! go on in a second table.
//!
//! An entry holds the length of its code in bits 0 to 7, and one of these:
//!
//! - a literal: `LITERAL`, and the byte from bit 16
//! - two literals whose codes are short: `LITERAL`, `TWO`, the first from bit 16 and the second from bit 24
//! - a length or a distance: its extra bits in 8 to 12, and its base from bit 16
//! - a second table: `MORE`, the bits of its index in 8 to 12, and its start from bit 16
//!
//! Every length and distance is at least one, so an entry without a base is an unused or forbidden code. Literals
//! are paired from the top, so that what follows a code, further down, is still as it was.

const LENGTH: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];

const DISTANCE: [(u16, u8); 30] = [
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
    (5, 1),
    (7, 1),
    (9, 2),
    (13, 2),
    (17, 3),
    (25, 3),
    (33, 4),
    (49, 4),
    (65, 5),
    (97, 5),
    (129, 6),
    (193, 6),
    (257, 7),
    (385, 7),
    (513, 8),
    (769, 8),
    (1025, 9),
    (1537, 9),
    (2049, 10),
    (3073, 10),
    (4097, 11),
    (6145, 11),
    (8193, 12),
    (12289, 12),
    (16385, 13),
    (24577, 13),
];

/// Little-endian bit reader with at least 56 bits after a refill (zeros past the end).
pub(super) struct Bits<'a> {
    pub(super) data: &'a [u8],
    pub(super) at: usize,
    pub(super) hold: u64,
    pub(super) count: u32,
}

impl<'a> Bits<'a> {
    pub(super) fn new(data: &'a [u8], bit: usize) -> Self {
        let mut b = Self {
            data,
            at: bit / 8,
            hold: 0,
            count: 0,
        };
        b.refill();
        b.skip((bit % 8) as u32);
        b
    }

    #[inline(always)]
    pub(super) fn refill(&mut self) {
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
    pub(super) fn skip(&mut self, n: u32) {
        self.hold >>= n;
        self.count -= n;
    }

    #[inline(always)]
    pub(super) fn take(&mut self, n: u32) -> u32 {
        let v = (self.hold & ((1 << n) - 1)) as u32;
        self.skip(n);
        v
    }

    /// The next bit's position in the stream.
    pub(super) fn position(&self) -> usize {
        self.at * 8 - self.count as usize
    }

    pub(super) fn past_end(&self) -> bool {
        self.position() > self.data.len() * 8
    }
}

/// Bits looked up at once; longer codes continue in a second table.
pub(super) const LITERAL_BITS: u32 = 11;

pub(super) const DISTANCE_BITS: u32 = 9;

pub(super) const LITERAL: u32 = 1 << 15;

const TWO: u32 = 1 << 8;

pub(super) const MORE: u32 = 1 << 14;

pub(super) const END: u32 = 1 << 13;

const BAD: u32 = 0;

/// - `made_of`: The code lengths behind the tables, to keep them when the next block repeats them.
pub(super) struct Tables {
    pub(super) literal: Vec<u32>,
    pub(super) distance: Vec<u32>,
    pub(super) made_of: Option<([u8; 320], usize, usize)>,
}

impl Tables {
    pub(super) fn new() -> Self {
        Self {
            literal: Vec::new(),
            distance: Vec::new(),
            made_of: None,
        }
    }
}

fn complete(lengths: &[u8], lone: bool) -> bool {
    let mut left = 1i32 << 15;
    let mut used = 0;
    for &l in lengths.iter().filter(|l| **l > 0) {
        left -= 1 << (15 - l);
        used += 1;
    }
    left == 0 || lone && used <= 1 && left > 0
}

pub(super) fn table(lengths: &[u8], bits: u32, entry: impl Fn(usize) -> u32, out: &mut Vec<u32>) {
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
pub(super) fn pair(table: &mut [u32]) {
    let single = |e: u32| (e & (LITERAL | TWO) == LITERAL).then_some(e & 255);
    for i in (0..1 << LITERAL_BITS).rev() {
        let e = table[i];
        let Some(len) = single(e) else { continue };
        let next = table[i >> len];
        if let Some(more) = single(next).filter(|more| len + more <= LITERAL_BITS) {
            table[i] = LITERAL | TWO | (len + more) | (e & 0xff_0000) | (next & 0xff_0000) << 8;
        }
    }
}

pub(super) fn literal_entry(symbol: usize) -> u32 {
    match symbol {
        0..=255 => LITERAL | (symbol as u32) << 16,
        256 => END,
        _ => LENGTH.get(symbol - 257).map_or(BAD, |&(base, extra)| {
            u32::from(base) << 16 | u32::from(extra) << 8
        }),
    }
}

pub(super) fn distance_entry(symbol: usize) -> u32 {
    DISTANCE.get(symbol).map_or(BAD, |&(base, extra)| {
        u32::from(base) << 16 | u32::from(extra) << 8
    })
}

/// Reads the code lengths of a dynamic block, just after its type.
pub(super) fn lengths(b: &mut Bits) -> Option<([u8; 320], usize, usize)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (literals, distances, codes) = (
        b.take(5) as usize + 257,
        b.take(5) as usize + 1,
        b.take(4) as usize + 4,
    );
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
    let usable =
        all[256] > 0 && complete(&all[..literals], false) && complete(&all[literals..n], true);
    (usable && !b.past_end()).then_some((all, literals, distances))
}
