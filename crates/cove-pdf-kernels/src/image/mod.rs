//! Large images drawn small (ISO 32000 §8.9, §7.4.4), without ever holding them whole.
//!
//! The compressed stream is decoded by all threads at once ([`inflate`]), a few megabytes at a time; each part's rows
//! are unfiltered and summed into the output pixels they fall in, and then forgotten. An output pixel is the
//! exact mean of the samples under it, each weighted by the area it shares with the pixel.
//!
//! A share of less than a billionth of a sample is only rounding. Parts have a few megabytes once decoded,
//! whatever the compression.

#[doc(hidden)]
pub mod encode;
pub mod inflate;
mod rows;
#[cfg(test)]
mod tests;

pub use rows::Predictor;

/// An image with `/FlateDecode` as its only filter.
///
/// - `components`: Components of a colour: 1, 3 or 4. Indexed colours cannot be averaged and do not belong here.
/// - `bits`: 1, 2, 4, 8 or 16.
/// - `predictor`: The filter's `/Colors`, `/BitsPerComponent` and `/Columns` have to be the image's own.
/// - `decode`: `/Decode`, one pair a component, within 0..=1.
pub struct Image<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub components: usize,
    pub bits: usize,
    pub predictor: Predictor,
    pub decode: Option<&'a [(f64, f64)]>,
}

/// Where the image lies on a grid of `width x height` pixels: the positions of its left and right edges, and of its
/// first and last row's outer edges. Reversed pairs mirror it.
pub struct Place {
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub width: usize,
    pub height: usize,
}

/// - `values`: The mean colour of what each pixel shows of the image, in the image's own components.
/// - `coverage`: How much of each pixel the image covers.
pub struct Reduced {
    pub values: Vec<f32>,
    pub coverage: Vec<f32>,
}

struct Span {
    pixel: usize,
    first: usize,
    last: usize,
    head: f64,
    tail: f64,
}

impl Span {
    fn begin(&self) -> usize {
        self.first - usize::from(self.head > 0.0)
    }

    fn end(&self) -> usize {
        self.last + usize::from(self.tail > 0.0)
    }

    fn length(&self) -> f64 {
        (self.last - self.first) as f64 + self.head + self.tail
    }
}

fn spans(from: f64, to: f64, n: usize, pixels: usize) -> Option<(Vec<Span>, f64)> {
    let per = n as f64 / (to - from);
    if !(per.is_finite() && per.abs() >= 1.0) {
        return None;
    }
    let mut out = Vec::new();
    for pixel in 0..pixels {
        let (p, q) = (
            (pixel as f64 - from) * per,
            ((pixel + 1) as f64 - from) * per,
        );
        let (a, b) = (p.min(q).clamp(0.0, n as f64), p.max(q).clamp(0.0, n as f64));
        if b - a < 1e-9 {
            continue;
        }
        let (start, stop) = (a.ceil(), b.floor());
        out.push(if stop < start {
            Span {
                pixel,
                first: start as usize,
                last: start as usize,
                head: b - a,
                tail: 0.0,
            }
        } else {
            Span {
                pixel,
                first: start as usize,
                last: stop as usize,
                head: start - a,
                tail: b - stop,
            }
        });
    }
    if per < 0.0 {
        out.reverse();
    }
    Some((out, per.abs()))
}

/// Draws `image` reduced to `place`. `None` when it is enlarged in either direction, when its parameters are not those
/// described above, or when its data is damaged or short: the caller's own decoder may still make something of it.
pub fn reduce(image: &Image, place: &Place) -> Option<Reduced> {
    reduce_in_pieces(image, place, None)
}

/// The same from the whole image, decoded first and in order on one thread. For comparison only.
#[doc(hidden)]
pub fn reduce_in_order(image: &Image, place: &Place) -> Option<Reduced> {
    reduce_by(image, place, |data, _, reader| {
        let all = inflate::inflate(data, usize::MAX).ok()?;
        reader(vec![all]).ok().map(|_| ())
    })
}

fn reduce_in_pieces(image: &Image, place: &Place, piece: Option<usize>) -> Option<Reduced> {
    reduce_by(image, place, |data, usual, reader| {
        inflate::stream(data, piece.unwrap_or(usual), reader).ok()
    })
}

type Round<'a> = &'a mut dyn FnMut(Vec<Vec<u8>>) -> Result<bool, inflate::Broken>;

fn reduce_by(
    image: &Image,
    place: &Place,
    unpack: impl FnOnce(&[u8], usize, Round) -> Option<()>,
) -> Option<Reduced> {
    let Image {
        width,
        height,
        components: n,
        ..
    } = *image;
    let known = matches!(n, 1 | 3 | 4)
        && matches!(image.bits, 1 | 2 | 4 | 8 | 16)
        && width > 0
        && height > 0;
    let decode = image.decode.unwrap_or(&[(0.0, 1.0); 4][..n.min(4)]);
    let linear = decode.len() == n
        && decode
            .iter()
            .all(|(a, b)| (0.0..=1.0).contains(a) && (0.0..=1.0).contains(b));
    if !known || !linear || image.predictor == Predictor::Tiff && image.bits < 8 {
        return None;
    }
    let (columns, across) = spans(place.x.0, place.x.1, width, place.width)?;
    let (lines, down) = spans(place.y.0, place.y.1, height, place.height)?;
    let pixels = place.width.checked_mul(place.height)?;
    let mut out = Reduced {
        values: vec![0.0; pixels.checked_mul(n)?],
        coverage: vec![0.0; pixels],
    };
    let (Some(_), Some(bottom)) = (columns.first(), lines.last()) else {
        return Some(out);
    };
    let layout = rows::Layout::new(image, bottom.end())?;
    let ratio = image.data.len() as f64 / (layout.stride as f64 * height as f64);
    let piece =
        (ratio * f64::from(8 << 20)).clamp(f64::from(32 << 10), f64::from(1 << 20)) as usize;
    let top = (1u32 << image.bits) - 1;
    let mut finished = |line: &Span, sums: &rows::Sums| {
        for (i, column) in columns.iter().enumerate() {
            let at = line.pixel * place.width + column.pixel;
            let area = column.length() * line.length();
            out.coverage[at] = (area / (across * down)) as f32;
            for (c, (d0, d1)) in decode.iter().enumerate() {
                let mean = sums.total(i * n + c, column) / (area * f64::from(top));
                out.values[at * n + c] = (d0 + mean * (d1 - d0)) as f32;
            }
        }
    };
    let mut reader = rows::Reader::new(layout, &columns, &lines);
    unpack(image.data, piece, &mut |parts| {
        reader.round(parts, &mut finished)
    })?;
    reader.is_done().then_some(out)
}
