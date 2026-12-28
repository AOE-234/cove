//! A plain encoder for tests and measurements: zlib streams with every kind of block, and PNG and TIFF filters.
//!
//! A code needs two symbols to be complete. Runs of zeros are written as symbol 18, repeats as 16, and everything
//! else plainly.

use super::Predictor;
use crate::test_rng::Rng;

struct Bits {
    out: Vec<u8>,
    hold: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, n: u32) {
        self.hold |= u64::from(value) << self.count;
        self.count += n;
        while self.count >= 8 {
            self.out.push(self.hold as u8);
            self.hold >>= 8;
            self.count -= 8;
        }
    }

    fn code(&mut self, (code, len): (u32, u32)) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }

    fn align(&mut self) {
        self.put(0, (8 - self.count % 8) % 8);
    }
}

fn huffman(counts: &[u32], most: u8) -> Vec<u8> {
    let mut counts = counts.to_vec();
    loop {
        let mut nodes: Vec<(u32, Vec<usize>)> = counts
            .iter()
            .enumerate()
            .filter(|c| *c.1 > 0)
            .map(|(i, c)| (*c, vec![i]))
            .collect();
        let mut lengths = vec![0u8; counts.len()];
        if let [(_, only)] = &nodes[..] {
            lengths[only[0]] = 1;
        }
        while nodes.len() > 1 {
            nodes.sort_by_key(|n| std::cmp::Reverse(n.0));
            let (Some(a), Some(b)) = (nodes.pop(), nodes.pop()) else {
                break;
            };
            let all = [a.1, b.1].concat();
            all.iter().for_each(|i| lengths[*i] += 1);
            nodes.push((a.0 + b.0, all));
        }
        if lengths.iter().all(|l| *l <= most) {
            return lengths;
        }
        counts
            .iter_mut()
            .filter(|c| **c > 0)
            .for_each(|c| *c = *c / 4 + 1);
    }
}

fn codes(lengths: &[u8]) -> Vec<(u32, u32)> {
    let mut out = vec![(0, 0); lengths.len()];
    let mut code = 0;
    for len in 1..=15 {
        for (i, _) in lengths.iter().enumerate().filter(|l| *l.1 == len) {
            out[i] = (code, u32::from(len));
            code += 1;
        }
        code <<= 1;
    }
    out
}

fn split(value: usize, distance: bool) -> (usize, u32, u32) {
    if !distance && value == 258 {
        return (28, 0, 0);
    }
    let (v, group) = if distance {
        (value - 1, 2)
    } else {
        (value - 3, 4)
    };
    if v < 2 * group {
        return (v, 0, 0);
    }
    let extra = (v / group).ilog2();
    let symbol = group * extra as usize + (v >> extra);
    (symbol, (v & ((1 << extra) - 1)) as u32, extra)
}

enum Token {
    Byte(u8),
    Copy(usize, usize),
}

/// A zlib stream of `data` in blocks of random kinds and sizes around `block` tokens.
#[must_use]
pub fn zlib(data: &[u8], block: usize, rng: &mut Rng) -> Vec<u8> {
    let mut b = Bits {
        out: vec![0x78, 0x9c],
        hold: 0,
        count: 0,
    };
    let mut seen = vec![usize::MAX; 1 << 15];
    let mut at = 0;
    loop {
        let begin = at;
        let mut tokens = Vec::new();
        let size = block / 2 + rng.below(block);
        while tokens.len() < size && at < data.len() {
            let mut best = (0, 0);
            if let Some(&[p, q, r, s]) = data.get(at..at + 4) {
                let hash =
                    (u32::from_le_bytes([p, q, r, s]).wrapping_mul(0x9e37_79b1) >> 17) as usize;
                let old = std::mem::replace(&mut seen[hash], at);
                if old < at && at - old <= 1 << 15 {
                    let len = data[old..]
                        .iter()
                        .zip(&data[at..])
                        .take(258)
                        .take_while(|(a, b)| a == b)
                        .count();
                    if len >= 3 {
                        best = (len, at - old);
                    }
                }
            }
            tokens.push(if best.0 > 0 {
                Token::Copy(best.0, best.1)
            } else {
                Token::Byte(data[at])
            });
            at += best.0.max(1);
        }
        let last = at == data.len();
        b.put(u32::from(last), 1);
        let kind = rng.below(8);
        if kind == 0 && at - begin < 1 << 16 {
            b.put(0, 2);
            b.align();
            let len = (at - begin) as u16;
            b.out
                .extend([len.to_le_bytes(), (!len).to_le_bytes()].concat());
            b.out.extend(&data[begin..at]);
        } else {
            write(&mut b, &tokens, kind == 1);
        }
        if last {
            break;
        }
    }
    b.align();
    let (mut s1, mut s2) = (1u32, 0u32);
    for v in data {
        s1 = (s1 + u32::from(*v)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    b.out.extend((s2 << 16 | s1).to_be_bytes());
    b.out
}

fn write(b: &mut Bits, tokens: &[Token], fixed: bool) {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let (mut literals, mut distances): (Vec<u8>, Vec<u8>) = (
        (0..288)
            .map(|i| {
                [8, 9, 7, 8][usize::from(i > 143) + usize::from(i > 255) + usize::from(i > 279)]
            })
            .collect(),
        vec![5; 30],
    );
    if fixed {
        b.put(1, 2);
    } else {
        let (mut counts, mut far) = (vec![0u32; 286], vec![0u32; 30]);
        counts[256] = 1;
        for t in tokens {
            match t {
                Token::Byte(v) => counts[*v as usize] += 1,
                Token::Copy(len, back) => {
                    counts[257 + split(*len, false).0] += 1;
                    far[split(*back, true).0] += 1;
                }
            }
        }
        let other = usize::from(counts[0] > 0);
        counts[other] += 1;
        (literals, distances) = (huffman(&counts, 15), huffman(&far, 15));
        let all = [&literals[..], &distances[..]].concat();
        let mut runs: Vec<(usize, u32, u32)> = Vec::new();
        let mut i = 0;
        while i < all.len() {
            let same = all[i..].iter().take_while(|l| **l == all[i]).count();
            let (run, used) = match same {
                11.. if all[i] == 0 => ((18, same.min(138) as u32 - 11, 7), same.min(138)),
                3.. if all[i] == 0 => ((17, same as u32 - 3, 3), same),
                4.. => {
                    runs.push((all[i] as usize, 0, 0));
                    let n = (same - 1).min(6);
                    ((16, n as u32 - 3, 2), n + 1)
                }
                _ => ((all[i] as usize, 0, 0), 1),
            };
            runs.push(run);
            i += used;
        }
        let mut counts = [0u32; 19];
        runs.iter().for_each(|r| counts[r.0] += 1);
        let other = usize::from(counts[0] > 0);
        counts[other] += 1;
        let lengths = huffman(&counts, 7);
        b.put(2, 2);
        b.put(286 - 257, 5);
        b.put(30 - 1, 5);
        b.put(19 - 4, 4);
        ORDER.iter().for_each(|i| b.put(u32::from(lengths[*i]), 3));
        let codes = codes(&lengths);
        for (symbol, extra, n) in runs {
            b.code(codes[symbol]);
            b.put(extra, n);
        }
    }
    let (literals, distances) = (codes(&literals), codes(&distances));
    for t in tokens {
        match t {
            Token::Byte(v) => b.code(literals[*v as usize]),
            Token::Copy(len, back) => {
                let (symbol, extra, n) = split(*len, false);
                b.code(literals[257 + symbol]);
                b.put(extra, n);
                let (symbol, extra, n) = split(*back, true);
                b.code(distances[symbol]);
                b.put(extra, n);
            }
        }
    }
    b.code(literals[256]);
}

/// Filters rows of `stride` bytes; `tag(row)` chooses the PNG filter.
#[must_use]
pub fn filter(
    data: &[u8],
    stride: usize,
    components: usize,
    bits: usize,
    predictor: Predictor,
    mut tag: impl FnMut(usize) -> u8,
) -> Vec<u8> {
    let step = (components * bits).div_ceil(8);
    let mut out = Vec::new();
    let none = vec![0; stride];
    for (y, row) in data.chunks(stride).enumerate() {
        let above = if y == 0 {
            &none
        } else {
            &data[(y - 1) * stride..y * stride]
        };
        let left = |i: usize, row: &[u8]| if i < step { 0 } else { row[i - step] };
        match predictor {
            Predictor::None => out.extend(row),
            Predictor::Tiff if bits == 8 => {
                out.extend((0..stride).map(|i| row[i].wrapping_sub(left(i, row))))
            }
            Predictor::Tiff => {
                let sample = |i: usize| u16::from_be_bytes([row[2 * i], row[2 * i + 1]]);
                out.extend((0..stride / 2).flat_map(|i| {
                    sample(i)
                        .wrapping_sub(if i < components {
                            0
                        } else {
                            sample(i - components)
                        })
                        .to_be_bytes()
                }));
            }
            Predictor::Png => {
                let tag = tag(y);
                out.push(tag);
                for i in 0..stride {
                    let (a, b, c) = (
                        i32::from(left(i, row)),
                        i32::from(above[i]),
                        i32::from(left(i, above)),
                    );
                    let guess = match tag {
                        0 => 0,
                        1 => a,
                        2 => b,
                        3 => (a + b) / 2,
                        _ => [a, b, c]
                            .into_iter()
                            .min_by_key(|v| (a + b - c - v).abs())
                            .unwrap_or(0),
                    };
                    out.push(row[i].wrapping_sub(guess as u8));
                }
            }
        }
    }
    out
}
