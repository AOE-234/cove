//! A 2:1 Triangle filter has four fixed weights, 1/8, 3/8, 3/8, 1/8.
//! Match image::resize, including edge normalization and alpha, but keep
//! one intermediate row per worker instead of half an image of RGBA floats (372 MiB
//! on a 48 MP still). Both passes sample from top/left to bottom/right.
use super::{Handle, rgba_handle};

fn taps(n: usize, size: usize) -> (usize, [f32; 4]) {
    if n == 0 {
        (0, [3. / 7., 3. / 7., 1. / 7., 0.])
    } else if n + 2 == size {
        (n - 2, [0., 1. / 7., 3. / 7., 3. / 7.])
    } else {
        (n - 1, [0.125, 0.375, 0.375, 0.125])
    }
}

pub(super) fn resize(pixels: &[u8], width: u32, height: u32) -> Option<Handle> {
    let parallel = u64::from(width) * u64::from(height) >= super::LARGE_STILL;
    resize_with(pixels, width, height, parallel)
        .map(|out| rgba_handle(width / 2, height / 2, out.into()))
}

pub(in super::super) fn preview(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    resize_with(
        pixels,
        width,
        height,
        u64::from(width) * u64::from(height) >= 1_000_000,
    )
}

fn resize_with(pixels: &[u8], width: u32, height: u32, parallel: bool) -> Option<Vec<u8>> {
    if width < 4 || height < 4 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    let (w, h) = (width as usize, height as usize);
    let stride = w * 4;
    if stride.checked_mul(h)? != pixels.len() {
        return None;
    }
    let mut out = vec![0u8; w * h];
    // Split only the destination. Each worker samples the same immutable
    // rows across the join and keeps its own scratch row.
    let rows = |dest: &mut [u8], y| resize_rows(pixels, w, h, dest, y);
    let done = parallel
        && std::thread::scope(|scope| {
            let strip = (h / 2).div_ceil(4);
            let mut chunks = out.chunks_mut(strip * (stride / 2));
            let first = chunks.next().unwrap();
            for (n, dest) in chunks.enumerate() {
                if std::thread::Builder::new()
                    .spawn_scoped(scope, move || rows(dest, (n + 1) * strip))
                    .is_err()
                {
                    return false;
                }
            }
            rows(first, 0);
            true
        });
    // Keep the serial fallback if the system cannot create a worker.
    if !done {
        rows(&mut out, 0);
    }
    Some(out)
}

fn resize_rows(pixels: &[u8], w: usize, h: usize, out: &mut [u8], offset: usize) {
    let stride = w * 4;
    let mut row = vec![0f32; stride];
    for (y, dest) in out.chunks_exact_mut(stride / 2).enumerate() {
        let (first, weights) = taps((offset + y) * 2, h);
        row.fill(0.);
        for (src, weight) in pixels[first * stride..].chunks_exact(stride).zip(weights) {
            for (v, &pixel) in row.iter_mut().zip(src) {
                *v += f32::from(pixel) * weight;
            }
        }
        for (x, pixel) in dest.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (first, [a, b, c, d]) = taps(x * 2, w);
            let src = &row[first * 4..][..16];
            for i in 0..4 {
                let v = src[i] * a + src[i + 4] * b + src[i + 8] * c + src[i + 12] * d;
                pixel[i] = v.round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops::{FilterType, resize as reference};

    #[test]
    fn a_single_translucent_pixel_is_found_in_full_and_partial_groups() {
        use prev_image::decode::{Decoded, Frame};
        for width in 1..=9 {
            for position in 0..=width {
                let mut pixels = vec![255; width * 4];
                // The color channels are not part of the transparency test.
                pixels[0] = 0;
                if position < width {
                    pixels[position * 4 + 3] = 254;
                }
                let image = Decoded {
                    display_profile: None,
                    frames: vec![Frame {
                        width: width as u32,
                        height: 1,
                        pixels,
                        delay: std::time::Duration::ZERO,
                    }],
                };
                assert_eq!(
                    super::super::loaded_raster(image, None).transparent,
                    position < width
                );
            }
        }
    }

    #[test]
    fn large_thumbnail_matches_one_pass_with_transparency() {
        let image = image::RgbaImage::from_fn(2400, 1800, |x, y| {
            image::Rgba([x as u8, y as u8, x.wrapping_mul(y) as u8, (x ^ y) as u8])
        });
        let expected = image::imageops::thumbnail(&image, 480, 360);
        let photo = prev_image::decode::Frame {
            width: 2400,
            height: 1800,
            pixels: image.into_raw(),
            delay: std::time::Duration::ZERO,
        };
        let Handle::Rgba { pixels, .. } = super::super::thumbnail_of(&photo) else {
            panic!("missing thumbnail")
        };
        assert!(pixels.as_ref() == expected.as_raw());
    }

    #[test]
    fn quarter_size_reuses_the_half_size_filter() {
        compare_quarter(96, 64);
    }

    #[test]
    #[ignore = "large photo memory check"]
    fn quarter_size_on_a_48mp_photo() {
        compare_quarter(8064, 6048);
    }

    fn compare_quarter(w: u32, h: u32) {
        let image = image::RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 63, 255])
        });
        let old = reference(&image, w / 4, h / 4, FilterType::Triangle);
        let Handle::Rgba {
            pixels,
            width,
            height,
            ..
        } = super::super::downscale(image.as_raw(), w, h, 4).unwrap()
        else {
            unreachable!()
        };
        assert_eq!((width, height), old.dimensions());
        let error: u64 = pixels
            .iter()
            .zip(old.as_raw())
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        assert!(error < pixels.len() as u64);
    }

    #[test]
    fn matches_triangle_at_all_edges_and_across_translucent_pixels() {
        let mut sample = 42u32;
        for (w, h) in [(4, 4), (4, 14), (106, 8), (840, 642)] {
            let image = image::RgbaImage::from_fn(w, h, |_, _| {
                sample = sample.wrapping_mul(1664525).wrapping_add(1013904223);
                image::Rgba(sample.to_le_bytes())
            });
            let expected = reference(&image, w / 2, h / 2, FilterType::Triangle);
            for parallel in [false, true] {
                let pixels = resize_with(image.as_raw(), w, h, parallel).unwrap();
                assert_eq!(pixels.len(), expected.len());
                assert_eq!(
                    pixels
                        .iter()
                        .zip(expected.as_raw())
                        .position(|(a, b)| a != b),
                    None,
                    "source {w}×{h}, parallel {parallel}"
                );
            }
        }
        assert!(resize(&[0; 80], 5, 4).is_none());
        assert!(resize(&[0; 32], 2, 4).is_none());
    }
}
