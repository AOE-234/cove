//! Reconstruct color and coverage without flattening either against paper.
//! Resolution comes from the size of this draw on the page. A PDF's embedded
//! "DPI" is often a placeholder, and the same resource can appear at two sizes.

use super::{ImageId, Strength};
use mupdf::{ColorParams, Colorspace, Device, Error, Image, Matrix, Pixmap};

#[path = "reconstruct.rs"]
pub(super) mod reconstruct;

fn scale_for(w: usize, h: usize, id: ImageId) -> Result<usize, Error> {
    if w == 0 || h == 0 || w.max(h) > 65_536 || w * h > 48_000_000 {
        return Err(Error::InvalidArgument(
            "Image is too large to sharpen safely.".into(),
        ));
    }
    let [a, b, c, d, ..] = id.transform;
    let points_per_sample = (a.hypot(b) / w as f32).max(c.hypot(d) / h as f32);
    let mut scale = (points_per_sample * (330. / 72.)).ceil().clamp(1., 4.) as usize;
    while scale > 1 && (w * h * scale * scale > 9_000_000 || w.max(h) * scale > 16_384) {
        scale -= 1;
    }
    Ok(scale.max(1))
}

pub(super) fn restore(image: &Image, id: ImageId, strength: Strength) -> Result<Image, Error> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let scale = scale_for(w, h, id)?;
    // Use exactly the same ICC/CMYK conversion as page rendering. The
    // independent PDF mask is a clip, not part of this fill.
    let intrinsic = image.may_have_alpha();
    let rgb = Colorspace::device_rgb();
    let mut src = Pixmap::new_with_w_h(&rgb, w as i32, h as i32, intrinsic)?;
    if intrinsic {
        src.clear()?;
    } else {
        src.clear_with(255)?;
    }
    Device::from_pixmap(&src)?.fill_image(
        image,
        &Matrix::new_scale(w as f32, h as f32),
        1.,
        ColorParams::default(),
    )?;
    let mut mask = if let Some(mask) = image.mask() {
        scale_for(mask.width() as usize, mask.height() as usize, id)?;
        let plane = mask.to_pixmap()?;
        if plane.n() != 1 || plane.stride() != plane.width() as isize {
            return Err(Error::InvalidArgument("Unsupported image mask.".into()));
        }
        Some(plane)
    } else {
        None
    };
    if intrinsic {
        let mut colors = Pixmap::new_with_w_h(&rgb, w as i32, h as i32, false)?;
        let mut alpha = Pixmap::new_alpha(w as i32, h as i32)?;
        for ((color, coverage), &[r, g, b, a]) in colors
            .samples_mut()
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(alpha.samples_mut())
            .zip(src.samples().as_chunks::<4>().0)
        {
            *coverage = a;
            *color = [r, g, b].map(|c| {
                let a = u16::from(a.max(1));
                ((u16::from(c) * 255 + a / 2) / a).min(255) as u8
            });
        }
        if alpha.samples().iter().any(|&v| v != 255) {
            if let Some(other) = &mask {
                if other.width() != image.width() || other.height() != image.height() {
                    return Err(Error::InvalidArgument(
                        "Incompatible transparency layers.".into(),
                    ));
                }
                for (a, &b) in alpha.samples_mut().iter_mut().zip(other.samples()) {
                    *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
                }
            }
            mask = Some(alpha);
        }
        src = colors;
    }
    if let Some(mask) = &mask
        && (mask.width(), mask.height()) == id.size
    {
        extend_colors(src.samples_mut().as_chunks_mut::<3>().0, mask.samples(), w);
    }
    let mut colors = Pixmap::new_with_w_h(&rgb, (w * scale) as i32, (h * scale) as i32, false)?;
    reconstruct::plane::<3>(src.samples(), colors.samples_mut(), w, scale, strength);
    drop(src);
    let coverage = if let Some(mask) = mask {
        let (mw, mh) = (mask.width() as usize, mask.height() as usize);
        let ms = scale_for(mw, mh, id)?;
        let mut out = Pixmap::new_alpha((mw * ms) as i32, (mh * ms) as i32)?;
        reconstruct::plane::<1>(mask.samples(), out.samples_mut(), mw, ms, strength);
        Some(out)
    } else {
        None
    };
    Image::from_samples(&colors, coverage.as_ref())
}

/// The RGB of a transparent pixel is undefined. Extend nearby visible
/// colors under the clip so that cubic filtering cannot pull a black or
/// white fringe into a colored outline. Never sample a pixel we wrote.
fn extend_colors(rgb: &mut [[u8; 3]], alpha: &[u8], w: usize) {
    let h = alpha.len() / w;
    for (i, &a) in alpha.iter().enumerate() {
        if a != 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let mut sum = [0u32; 3];
        let mut weight = 0;
        for row in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for col in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = row * w + col;
                let k = u32::from(alpha[j]) * if row == y || col == x { 2 } else { 1 };
                for (s, c) in sum.iter_mut().zip(rgb[j]) {
                    *s += k * u32::from(c);
                }
                weight += k;
            }
        }
        if weight > 0 {
            rgb[i] = sum.map(|s| ((s + weight / 2) / weight) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_depends_on_page_placement_and_has_a_memory_limit() {
        let mut id = ImageId {
            copy_only: false,
            ordinal: 0,
            size: (640, 320),
            transform: [460.8, 0., 0., 230.4, 0., 0.],
        };
        assert_eq!(scale_for(640, 320, id).unwrap(), 4);
        id.transform = [0., 240., -120., 0., 0., 0.];
        assert_eq!(scale_for(640, 320, id).unwrap(), 2);
        id.transform = [0., 125., -62., 0., 0., 0.];
        assert_eq!(scale_for(640, 320, id).unwrap(), 1);
        id.transform = [12000., 0., 0., 6000., 0., 0.];
        assert_eq!(scale_for(3000, 1500, id).unwrap(), 1);
        assert!(scale_for(8000, 8000, id).is_err());
        assert!(scale_for(0, 1, id).is_err());
    }
}
