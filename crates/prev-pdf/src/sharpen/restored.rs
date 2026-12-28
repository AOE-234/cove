//! Restore pictures as the reader sees them. A scanner often cuts one page
//! into strips: those are joined first, so no seam can appear between them.
//! The screen and a saved copy receive the very same packed samples.
use super::detail::{self, Samples};
use super::{Choice, ImageId, Mode, Settings, cache, mismatch};
use crate::engine::Result;
use mupdf::Image;
use mupdf::pdf::ImageUse;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub(super) struct Part<'a> {
    pub id: ImageId,
    pub image: &'a Image,
    pub stencil: bool,
    pub settings: Settings,
}

/// A restored picture, compressed once.
pub(super) struct Packed {
    w: usize,
    h: usize,
    /// 3 for color, 1 for gray, 0 for a stencil.
    n: usize,
    bytes: Vec<u8>,
    mask: Option<Box<Packed>>,
}

impl Packed {
    /// Memory while it is on the screen.
    pub fn len(&self) -> usize {
        self.bytes.len() + self.mask.as_ref().map_or(0, |m| m.len())
    }

    fn image(&self) -> Result<Image> {
        let (w, h) = (self.w as u32, self.h as u32);
        if self.n == 0 {
            return Ok(Image::stencil(w, h, &self.bytes)?);
        }
        let mask = self.mask.as_ref().map(|m| m.image()).transpose()?;
        Ok(Image::packed(
            w,
            h,
            self.n as u8,
            &self.bytes,
            mask.as_ref(),
        )?)
    }

    fn new(samples: &Samples, mask: Option<Self>) -> Result<Self> {
        let gray = samples.n == 3
            && (samples.bytes.as_chunks::<3>().0.iter()).all(|p| p[0] == p[1] && p[1] == p[2]);
        let narrow: Vec<u8>;
        let (n, bytes) = if gray {
            narrow = samples.bytes.iter().step_by(3).copied().collect();
            (1, &narrow)
        } else {
            (samples.n, &samples.bytes)
        };
        Ok(Self {
            w: samples.w,
            h: samples.h,
            n,
            bytes: Image::deflate(&filtered(bytes, samples.w * n, n))?,
            mask: mask.map(Box::new),
        })
    }

    /// A stencil has no shades. At this finer size one bit draws it well.
    fn stencil(samples: &Samples) -> Self {
        let bytes = (samples.bytes.chunks_exact(samples.w))
            .flat_map(|row| row.chunks(8))
            .map(|bits| {
                (bits.iter().enumerate()).fold(0xff, |byte, (i, &v)| {
                    byte & !(u8::from(v >= 128) << (7 - i))
                })
            })
            .collect();
        Self {
            w: samples.w,
            h: samples.h,
            n: 0,
            bytes,
            mask: None,
        }
    }
}

/// Each row as the difference from the row above it, or from the pixel
/// before, whichever is smaller: PNG's own way to make pictures compress.
fn filtered(bytes: &[u8], width: usize, n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / width);
    let mut above = vec![0; width];
    let size = |row: &[u8]| {
        row.iter()
            .map(|&v| u32::from((v as i8).unsigned_abs()))
            .sum::<u32>()
    };
    let (mut left, mut up) = (vec![0; width], vec![0; width]);
    for row in bytes.chunks_exact(width) {
        for (i, &v) in row.iter().enumerate() {
            left[i] = v.wrapping_sub(if i < n { 0 } else { row[i - n] });
            up[i] = v.wrapping_sub(above[i]);
        }
        let (kind, best) = if size(&up) <= size(&left) {
            (2, &up)
        } else {
            (1, &left)
        };
        out.push(kind);
        out.extend_from_slice(best);
        above.copy_from_slice(row);
    }
    out
}

/// The same resource, or another copy of the same samples.
pub(super) fn same_picture(a: &Image, b: &Image) -> bool {
    a.same_resource(b)
        || (a.width(), a.height()) == (b.width(), b.height())
            && matches!((a.to_pixmap(), b.to_pixmap()), (Ok(a), Ok(b)) if a.samples() == b.samples())
}

/// Where `other` lies in the pixels of `first`, if both continue one grid.
fn offset(first: ImageId, other: ImageId) -> Option<(isize, isize)> {
    let step = |id: ImageId| {
        let [a, b, c, d, ..] = id.transform;
        let (w, h) = (id.size.0 as f32, id.size.1 as f32);
        [a / w, b / w, c / h, d / h]
    };
    let [a, b, c, d] = step(first);
    // Compare the far corners: a slightly different pitch adds up.
    let far = |id: ImageId| id.size.0.max(id.size.1) as f32;
    let reach = far(first).max(far(other));
    let pixel = a.hypot(b).min(c.hypot(d));
    if step(other)
        .iter()
        .zip([a, b, c, d])
        .any(|(p, q)| (p - q).abs() * reach > 0.75 * pixel)
    {
        return None;
    }
    let area = a * d - b * c;
    let [.., e, f] = first.transform;
    let [.., x, y] = other.transform;
    let (x, y) = (x - e, y - f);
    let (across, down) = ((x * d - y * c) / area, (y * a - x * b) / area);
    let near = |v: f32| ((v - v.round()).abs() < 0.4).then_some(v.round() as isize);
    near(across).zip(near(down))
}

/// Do two rectangles in the same pixels share an edge?
fn touch(a: ((isize, isize), (u32, u32)), b: ((isize, isize), (u32, u32))) -> bool {
    let end = |((x, y), (w, h)): ((isize, isize), (u32, u32))| (x + w as isize, y + h as isize);
    let ((ax, ay), (bx, by)) = (a.0, b.0);
    let ((ar, ab), (br, bb)) = (end(a), end(b));
    let overlap = |a: isize, b: isize, c: isize, d: isize| b.min(d) - a.max(c);
    let (x, y) = (overlap(ax, ar, bx, br), overlap(ay, ab, by, bb));
    // Whole edges only: two photos that meet at a corner are two photos.
    let whole = |shared: isize, a: isize, b: isize| shared == a.min(b);
    x == 0 && whole(y, ab - ay, bb - by) || y == 0 && whole(x, ar - ax, br - bx)
}

/// `first` with every picture in `all` that continues it without a gap and
/// together with it fills a rectangle. Just `first` if there are none.
pub(super) fn joined(all: &[ImageId], first: ImageId) -> Vec<ImageId> {
    let mut found = vec![((0, 0), first)];
    let mut i = 0;
    while i < found.len() {
        let (at, id) = found[i];
        for &other in all {
            if found.iter().any(|(_, f)| f.matches(other)) || first.kind != ImageUse::Picture {
                continue;
            }
            if let Some(place) = offset(first, other)
                && touch((at, id.size), (place, other.size))
            {
                found.push((place, other));
            }
        }
        i += 1;
    }
    if canvas(&found).is_none() {
        found.truncate(1);
    }
    let mut ids: Vec<ImageId> = found.into_iter().map(|(_, id)| id).collect();
    ids.sort_by_key(|id| id.ordinal);
    ids
}

/// The rectangle these parts fill exactly.
fn canvas(parts: &[((isize, isize), ImageId)]) -> Option<[isize; 4]> {
    // Equal area alone can hide a missing tile under a duplicated one.
    for (i, &((x, y), a)) in parts.iter().enumerate() {
        if parts[..i].iter().any(|&((u, v), b)| {
            x < u + b.size.0 as isize
                && u < x + a.size.0 as isize
                && y < v + b.size.1 as isize
                && v < y + a.size.1 as isize
        }) {
            return None;
        }
    }
    let left = parts.iter().map(|p| p.0.0).min()?;
    let top = parts.iter().map(|p| p.0.1).min()?;
    let right = (parts.iter()).map(|p| p.0.0 + p.1.size.0 as isize).max()?;
    let bottom = (parts.iter()).map(|p| p.0.1 + p.1.size.1 as isize).max()?;
    let area: isize = (parts.iter())
        .map(|p| p.1.size.0 as isize * p.1.size.1 as isize)
        .sum();
    let size = (right - left) * (bottom - top);
    (size == area && size <= 48_000_000).then_some([left, top, right - left, bottom - top])
}

/// The restored images, in the order asked for, with their size in memory.
pub(super) fn restore(parts: &[Part], stop: &AtomicBool) -> Result<Vec<(Image, usize)>> {
    let mut done: Vec<Option<Arc<Packed>>> = parts.iter().map(|_| None).collect();
    let alone = |p: &Part| p.id.kind != ImageUse::Picture || p.image.mask().is_some();
    for (i, part) in parts.iter().enumerate() {
        if done[i].is_some() {
            continue;
        }
        if part.stencil {
            let samples = detail::stencil(part.image)?;
            let settings = Settings {
                mode: Mode::Document,
                ..part.settings
            };
            let auto = detail::scale_for(samples.w, samples.h, part.id);
            done[i] = Some(cache::packed((&samples, settings, auto, true), || {
                Ok(Packed::stencil(&finer::<1>(
                    &samples, settings, auto, stop,
                )?))
            })?);
            continue;
        }
        let plain: Vec<ImageId> = (parts.iter())
            .filter(|p| !alone(p) && p.settings == part.settings)
            .map(|p| p.id)
            .collect();
        let group = if alone(part) {
            vec![part.id]
        } else {
            joined(&plain, part.id)
        };
        if group.len() == 1 {
            let image = detail::picture(part.image)?;
            let auto = detail::scale_for(image.color.w, image.color.h, part.id);
            let key = (&image.color, &image.mask, part.settings, auto);
            done[i] = Some(cache::packed(key, || {
                let mask = (image.mask.as_ref())
                    .map(|mask| {
                        // A mask holds shapes, whatever the picture is of.
                        let settings = Settings {
                            rescue: Choice::Off,
                            ..part.settings
                        };
                        let auto = detail::scale_for(mask.w, mask.h, part.id);
                        Packed::new(&finer::<1>(mask, settings, auto, stop)?, None)
                    })
                    .transpose()?;
                Packed::new(&finer::<3>(&image.color, part.settings, auto, stop)?, mask)
            })?);
            continue;
        }
        let places: Vec<_> = (group.iter())
            .map(|&id| Some((offset(part.id, id)?, id)))
            .collect::<Option<_>>()
            .ok_or_else(mismatch)?;
        let [left, top, w, h] = canvas(&places).ok_or_else(mismatch)?;
        let mut whole = Samples {
            w: w as usize,
            h: h as usize,
            n: 3,
            bytes: vec![0; (w * h) as usize * 3],
        };
        let mut slots = Vec::new();
        for ((x, y), id) in places {
            let slot = (parts.iter())
                .position(|p| p.id.matches(id))
                .ok_or_else(mismatch)?;
            let (x, y) = ((x - left) as usize, (y - top) as usize);
            let strip = detail::picture(parts[slot].image)?.color;
            for (dy, row) in strip.bytes.chunks_exact(strip.w * 3).enumerate() {
                let start = ((y + dy) * whole.w + x) * 3;
                whole.bytes[start..start + row.len()].copy_from_slice(row);
            }
            slots.push((slot, x, y));
        }
        let auto = detail::scale_for(part.id.size.0 as usize, part.id.size.1 as usize, part.id);
        let mut fine: Option<Samples> = None;
        let page = key(&whole);
        for (slot, x, y) in slots {
            let key = (page, (x, y), parts[slot].id.size, part.settings, auto);
            done[slot] = Some(cache::packed(key, || {
                if fine.is_none() {
                    fine = Some(finer::<3>(&whole, part.settings, auto, stop)?);
                }
                let fine = fine.as_ref().expect("just restored");
                let scale = fine.w / whole.w;
                let (w, h) = parts[slot].id.size;
                let (w, h) = (w as usize * scale, h as usize * scale);
                let bytes = (y * scale..y * scale + h)
                    .flat_map(|row| &fine.bytes[(row * fine.w + x * scale) * 3..][..w * 3])
                    .copied()
                    .collect();
                Packed::new(&Samples { w, h, n: 3, bytes }, None)
            })?);
        }
    }
    done.into_iter()
        .map(|p| {
            let p = p.ok_or_else(mismatch)?;
            Ok((p.image()?, p.len()))
        })
        .collect()
}

fn finer<const N: usize>(
    samples: &Samples,
    settings: Settings,
    auto: usize,
    stop: &AtomicBool,
) -> Result<Samples> {
    let scale = settings.scale(samples.w, samples.h, auto);
    let bytes = prev_sharpen::restore::<N>(&samples.bytes, samples.w, scale, settings, stop)
        .ok_or(crate::engine::Error::Closed)?;
    Ok(Samples {
        w: samples.w * scale,
        h: samples.h * scale,
        n: N,
        bytes,
    })
}

/// Tells one request from every other. Two differently seeded sums make an
/// accidental match between two student papers out of the question.
pub(super) fn key(of: impl Hash) -> u128 {
    let sum = |seed: u8| {
        let mut hasher = DefaultHasher::new();
        seed.hash(&mut hasher);
        of.hash(&mut hasher);
        u128::from(hasher.finish())
    };
    sum(1) << 64 | sum(2)
}

#[test]
fn overlapping_strips_cannot_hide_a_hole_in_a_scan() {
    let strip = |ordinal, x, y| ImageId {
        kind: ImageUse::Picture,
        ordinal,
        size: (10, 10),
        transform: [10., 0., 0., 10., x, y],
    };
    let mut all = [
        strip(0, 0., 0.),
        strip(1, 10., 0.),
        strip(2, 0., 0.),
        strip(3, 0., 10.),
    ];
    assert_eq!(joined(&all, all[0]), [all[0]]);
    all[2] = strip(2, 10., 10.);
    assert_eq!(joined(&all, all[0]), all);
}
