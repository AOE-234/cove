//! From decoded bytes to sums: rows are cut out of the parts, unfiltered and added up, all parts at once.
//!
//! A PNG-filtered row needs the one above it, unless its filter is None or Sub. So each part starts at its first
//! such row, and the rows before it wait until the part above is done. When only Up filters wait, the last row
//! is still known in advance, up to the row above the part, and nobody waits for long.
//!
//! Damage shows as a part that waits, and is reported when that part is done again in order. 65,536 samples of 16
//! bits add up within 32 bits. With the Paeth filter the corner wins only in the middle third of the interval,
//! and ties go to a neighbour, as PNG says. Colours of 12 bits may leave half a pixel at the end of a row.

use super::inflate::Broken;
use super::{Image, Span};
use crate::par;
use std::collections::BTreeMap;

/// - `Tiff`: `/Predictor 2`, for 8 and 16 bits.
/// - `Png`: `/Predictor 10` to `15`: every row names its own filter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Predictor {
    None,
    Tiff,
    Png,
}

/// How rows lie in the stream.
///
/// - `samples`: Samples per row, bytes per row with its filter's tag, and bytes from one pixel to the next for the filters.
/// - `rows`: Rows needed.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    predictor: Predictor,
    components: usize,
    bits: usize,
    samples: usize,
    pub(super) stride: usize,
    step: usize,
    rows: usize,
}

impl Layout {
    pub(super) fn new(image: &Image, rows: usize) -> Option<Self> {
        let samples = image.width.checked_mul(image.components)?;
        let stride = samples.checked_mul(image.bits)?.div_ceil(8)
            + usize::from(image.predictor == Predictor::Png);
        let step = (image.components * image.bits).div_ceil(8);
        Some(Self {
            predictor: image.predictor,
            components: image.components,
            bits: image.bits,
            samples,
            stride,
            step,
            rows,
        })
    }

    fn stands_alone(&self, row: &[u8]) -> bool {
        self.predictor != Predictor::Png || row[0] < 2
    }
}

/// The sums of one output row. Rows wholly inside it are added up as integers and rows partly inside are at most
/// two, so the result does not depend on how the work was divided.
///
/// - `whole`: By column and component: whole pixels, the head's and the tail's.
#[derive(Clone)]
pub(super) struct Sums {
    whole: Vec<[u64; 3]>,
    part: Vec<f64>,
}

impl Sums {
    fn new(n: usize) -> Self {
        Self {
            whole: vec![[0; 3]; n],
            part: vec![0.0; n],
        }
    }

    pub(super) fn total(&self, i: usize, column: &Span) -> f64 {
        weigh(&self.whole[i], column) + self.part[i]
    }
}

fn weigh(s: &[u64; 3], column: &Span) -> f64 {
    s[0] as f64 + s[1] as f64 * column.head + s[2] as f64 * column.tail
}

type Lines = BTreeMap<usize, Sums>;

struct Job {
    first: usize,
    joined: Vec<u8>,
    bytes: Vec<u8>,
    start: usize,
    count: usize,
    waiting: usize,
    last: Last,
    lines: Lines,
}

enum Last {
    Known(Vec<u8>),
    Above(Vec<u8>),
    Waits,
}

impl Job {
    fn row(&mut self, i: usize, stride: usize) -> &mut [u8] {
        let joined = usize::from(!self.joined.is_empty());
        if i < joined {
            return &mut self.joined;
        }
        let at = self.start + (i - joined) * stride;
        &mut self.bytes[at..at + stride]
    }
}

/// - `next`: The next row, the beginning of it that came already, and the last one before it.
pub(super) struct Reader<'a> {
    layout: Layout,
    columns: &'a [Span],
    lines: &'a [Span],
    next: usize,
    carry: Vec<u8>,
    above: Vec<u8>,
    open: Lines,
}

struct Desk {
    above: Vec<u8>,
    samples: Vec<u16>,
    sums: Vec<[u64; 3]>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(layout: Layout, columns: &'a [Span], lines: &'a [Span]) -> Self {
        Self {
            layout,
            columns,
            lines,
            next: 0,
            carry: Vec::new(),
            above: vec![0; layout.stride],
            open: Lines::new(),
        }
    }

    pub(super) fn is_done(&self) -> bool {
        self.next >= self.layout.rows
    }

    /// Takes the next parts of the stream and hands out every output row that is complete. `false` when no more is
    /// needed.
    pub(super) fn round(
        &mut self,
        parts: Vec<Vec<u8>>,
        finished: &mut impl FnMut(&Span, &Sums),
    ) -> Result<bool, Broken> {
        let stride = self.layout.stride;
        let mut jobs = Vec::new();
        for bytes in parts {
            let start = if self.carry.is_empty() {
                0
            } else {
                stride - self.carry.len()
            };
            if bytes.len() < start {
                self.carry.extend(bytes);
                continue;
            }
            let mut joined = std::mem::take(&mut self.carry);
            joined.extend(&bytes[..start]);
            let whole = (bytes.len() - start) / stride;
            self.carry.extend(&bytes[start + whole * stride..]);
            let count = (whole + usize::from(!joined.is_empty())).min(self.layout.rows - self.next);
            if count > 0 {
                jobs.push(Job {
                    first: self.next,
                    joined,
                    bytes,
                    start,
                    count,
                    waiting: 0,
                    last: Last::Waits,
                    lines: Lines::new(),
                });
                self.next += count;
            }
        }
        let desk = || Desk {
            above: vec![0; stride],
            samples: Vec::new(),
            sums: vec![[0; 3]; self.columns.len() * self.layout.components],
        };
        par::chunks_mut(&mut jobs, 1, desk, |desk, _, job| {
            self.start(desk, &mut job[0])
        });
        let mut above = vec![std::mem::take(&mut self.above)];
        for (i, job) in jobs.iter_mut().enumerate() {
            let next = match std::mem::replace(&mut job.last, Last::Waits) {
                Last::Known(row) => row,
                Last::Above(mut row) => {
                    row.iter_mut()
                        .zip(&above[i])
                        .for_each(|(v, a)| *v = v.wrapping_add(*a));
                    row
                }
                Last::Waits => {
                    let mut desk = desk();
                    desk.above.copy_from_slice(&above[i]);
                    self.work(&mut desk, job, 0, job.waiting)?;
                    job.waiting = 0;
                    desk.above
                }
            };
            above.push(next);
        }
        let mut results: Vec<Result<(), Broken>> = vec![Ok(()); jobs.len()];
        let mut both: Vec<_> = jobs.iter_mut().zip(&mut results).enumerate().collect();
        par::chunks_mut(&mut both, 1, desk, |desk, _, job| {
            let (i, (job, result)) = &mut job[0];
            if job.waiting > 0 {
                desk.above.copy_from_slice(&above[*i]);
                **result = self.work(desk, job, 0, job.waiting);
            }
        });
        results.into_iter().collect::<Result<(), Broken>>()?;
        self.above = above.pop().unwrap_or_default();
        for (line, sums) in jobs.into_iter().flat_map(|job| job.lines) {
            let Some(own) = self.open.get_mut(&line) else {
                self.open.insert(line, sums);
                continue;
            };
            own.whole
                .as_flattened_mut()
                .iter_mut()
                .zip(sums.whole.as_flattened())
                .for_each(|(a, b)| *a += b);
            own.part
                .iter_mut()
                .zip(sums.part)
                .for_each(|(a, b)| *a += b);
        }
        while let Some(line) = self
            .open
            .first_entry()
            .filter(|l| self.lines[*l.key()].end() <= self.next)
        {
            let (i, sums) = line.remove_entry();
            finished(&self.lines[i], &sums);
        }
        Ok(!self.is_done())
    }

    fn start(&self, desk: &mut Desk, job: &mut Job) {
        let stride = self.layout.stride;
        let first = (0..job.count).find(|i| self.layout.stands_alone(job.row(*i, stride)));
        job.waiting = first.unwrap_or(job.count);
        if job.waiting < job.count {
            if self.work(desk, job, job.waiting, job.count).is_ok() {
                job.last = Last::Known(desk.above.clone());
            } else {
                job.waiting = job.count;
            }
        } else if (0..job.count).all(|i| job.row(i, stride)[0] == 2) {
            let mut sum = vec![0u8; stride];
            for i in 0..job.count {
                sum.iter_mut()
                    .zip(job.row(i, stride))
                    .for_each(|(s, v)| *s = s.wrapping_add(*v));
            }
            job.last = Last::Above(sum);
        }
    }

    fn work(&self, desk: &mut Desk, job: &mut Job, from: usize, to: usize) -> Result<(), Broken> {
        let l = &self.layout;
        for i in from..to {
            let y = job.first + i;
            let row = job.row(i, l.stride);
            match l.predictor {
                Predictor::None => {}
                Predictor::Tiff if l.bits == 16 => add_left_16(row, l.components),
                Predictor::Tiff => filter(row, &desk.above, l.step, |left, _, _| left),
                Predictor::Png => {
                    let (tag, row) = row.split_first_mut().ok_or(Broken)?;
                    unfilter(*tag, row, &desk.above[1..], l.step)?;
                }
            }
            desk.above.copy_from_slice(row);
            let first = self.lines.partition_point(|line| line.end() <= y);
            let seen = self.lines[first..]
                .iter()
                .take_while(|line| line.begin() <= y)
                .count();
            if seen == 0 {
                continue;
            }
            self.sum(desk);
            for (line, span) in (first..).zip(&self.lines[first..first + seen]) {
                let sums = job
                    .lines
                    .entry(line)
                    .or_insert_with(|| Sums::new(desk.sums.len()));
                if (span.first..span.last).contains(&y) {
                    sums.whole
                        .as_flattened_mut()
                        .iter_mut()
                        .zip(desk.sums.as_flattened())
                        .for_each(|(a, b)| *a += b);
                } else {
                    let share = if y < span.first { span.head } else { span.tail };
                    let columns = self
                        .columns
                        .iter()
                        .flat_map(|c| std::iter::repeat_n(c, l.components));
                    for ((part, s), column) in sums.part.iter_mut().zip(&desk.sums).zip(columns) {
                        *part += weigh(s, column) * share;
                    }
                }
            }
        }
        Ok(())
    }

    fn sum(&self, desk: &mut Desk) {
        let l = &self.layout;
        let row = &desk.above[usize::from(l.predictor == Predictor::Png)..];
        if l.bits == 8 {
            return by_components(row, l.components, self.columns, &mut desk.sums);
        }
        desk.samples.clear();
        if l.bits == 16 {
            desk.samples
                .extend(row.as_chunks().0.iter().map(|v| u16::from_be_bytes(*v)));
        } else {
            let mask = (1u16 << l.bits) - 1;
            desk.samples.extend(row.iter().flat_map(|v| {
                (1..=8 / l.bits).map(move |k| u16::from(*v) >> (8 - k * l.bits) & mask)
            }));
        }
        desk.samples.truncate(l.samples);
        by_components(&desk.samples, l.components, self.columns, &mut desk.sums);
    }
}

fn by_components<T: Copy + Into<u32>>(row: &[T], n: usize, columns: &[Span], out: &mut [[u64; 3]]) {
    match n {
        1 => add_up::<T, 1>(row, columns, out),
        3 => add_up::<T, 3>(row, columns, out),
        _ => add_up::<T, 4>(row, columns, out),
    }
}

fn add_up<T: Copy + Into<u32>, const N: usize>(row: &[T], columns: &[Span], out: &mut [[u64; 3]]) {
    let (row, _) = row.as_chunks::<N>();
    let (out, _) = out.as_chunks_mut::<N>();
    for (column, out) in columns.iter().zip(out) {
        let mut whole = [0u64; N];
        for run in row[column.first..column.last].chunks(1 << 16) {
            let mut sum = [0u32; N];
            for pixel in run {
                for k in 0..N {
                    sum[k] += pixel[k].into();
                }
            }
            for k in 0..N {
                whole[k] += u64::from(sum[k]);
            }
        }
        let edge = |there: bool, at: usize, k: usize| {
            if there {
                u64::from(row[at][k].into())
            } else {
                0
            }
        };
        for k in 0..N {
            out[k] = [
                whole[k],
                edge(column.head > 0.0, column.first.wrapping_sub(1), k),
                edge(column.tail > 0.0, column.last, k),
            ];
        }
    }
}

fn unfilter(tag: u8, row: &mut [u8], above: &[u8], step: usize) -> Result<(), Broken> {
    match tag {
        0 => {}
        1 => filter(row, above, step, |left, _, _| left),
        2 => row
            .iter_mut()
            .zip(above)
            .for_each(|(v, up)| *v = v.wrapping_add(*up)),
        3 => filter(row, above, step, |left, up, _| {
            ((u16::from(left) + u16::from(up)) / 2) as u8
        }),
        4 => filter(row, above, step, |left, up, corner| {
            let (lo, hi) = (left.min(up), left.max(up));
            let threshold = 3 * i16::from(corner) - i16::from(lo) - i16::from(hi);
            if threshold <= i16::from(lo) {
                hi
            } else if threshold >= i16::from(hi) {
                lo
            } else {
                corner
            }
        }),
        _ => return Err(Broken),
    }
    Ok(())
}

fn filter(row: &mut [u8], above: &[u8], step: usize, f: impl Fn(u8, u8, u8) -> u8) {
    match step {
        1 => filter_by::<1>(row, above, f),
        2 => filter_by::<2>(row, above, f),
        3 => filter_by::<3>(row, above, f),
        4 => filter_by::<4>(row, above, f),
        6 => filter_by::<6>(row, above, f),
        _ => filter_by::<8>(row, above, f),
    }
}

fn filter_by<const N: usize>(row: &mut [u8], above: &[u8], f: impl Fn(u8, u8, u8) -> u8) {
    let (mut left, mut corner) = ([0u8; N], [0u8; N]);
    let (pixels, rest) = row.as_chunks_mut::<N>();
    let (ups, rest_up) = above.as_chunks::<N>();
    for (pixel, up) in pixels.iter_mut().zip(ups) {
        for k in 0..N {
            left[k] = pixel[k].wrapping_add(f(left[k], up[k], corner[k]));
        }
        (*pixel, corner) = (left, *up);
    }
    for (k, (v, up)) in rest.iter_mut().zip(rest_up).enumerate() {
        *v = v.wrapping_add(f(left[k], *up, corner[k]));
    }
}

fn add_left_16(row: &mut [u8], components: usize) {
    let mut left = [0u16; 4];
    for pixel in row.chunks_exact_mut(2 * components) {
        for (v, left) in pixel.as_chunks_mut().0.iter_mut().zip(&mut left) {
            *left = left.wrapping_add(u16::from_be_bytes(*v));
            *v = left.to_be_bytes();
        }
    }
}
