//! Decode a picture as the page shows it, without flattening its color
//! against paper. Resolution comes from the size of this draw on the page. A
//! PDF's embedded "DPI" is often a placeholder, and the same resource can
//! appear at two sizes.

use super::ImageId;
use mupdf::{ColorParams, Colorspace, Device, Error, Image, Matrix, Pixmap};

/// Samples in rows without gaps, `n` bytes each.
#[derive(Clone, Hash)]
pub(super) struct Samples {
    pub w: usize,
    pub h: usize,
    pub n: usize,
    pub bytes: Vec<u8>,
}

pub(super) struct Decoded {
    /// Red, green and blue, or how much a stencil covers.
    pub color: Samples,
    /// How much shows, in a resolution of its own.
    pub mask: Option<Samples>,
}

fn checked(w: usize, h: usize) -> Result<(), Error> {
    if w == 0 || h == 0 || w.max(h) > 65_536 || w * h > 48_000_000 {
        return Err(Error::InvalidArgument(
            "Image is too large to sharpen safely.".into(),
        ));
    }
    Ok(())
}

/// How much finer this draw should become to look crisp when printed.
pub(super) fn scale_for(w: usize, h: usize, id: ImageId) -> usize {
    let [a, b, c, d, ..] = id.transform;
    let points_per_sample = (a.hypot(b) / w as f32).max(c.hypot(d) / h as f32);
    (points_per_sample * (330. / 72.)).ceil().clamp(1., 4.) as usize
}

pub(super) fn stencil(image: &Image) -> Result<Samples, Error> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    checked(w, h)?;
    coverage(&image.to_pixmap()?)
}

fn coverage(plane: &Pixmap) -> Result<Samples, Error> {
    if plane.n() != 1 || plane.stride() != plane.width() as isize {
        return Err(Error::InvalidArgument("Unsupported image mask.".into()));
    }
    Ok(Samples {
        w: plane.width() as usize,
        h: plane.height() as usize,
        n: 1,
        bytes: plane.samples().to_vec(),
    })
}

pub(super) fn picture(image: &Image) -> Result<Decoded, Error> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    checked(w, h)?;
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
        checked(mask.width() as usize, mask.height() as usize)?;
        Some(coverage(&mask.to_pixmap()?)?)
    } else {
        None
    };
    if intrinsic {
        let mut colors = Pixmap::new_with_w_h(&rgb, w as i32, h as i32, false)?;
        let mut alpha = vec![0; w * h];
        for ((color, coverage), &[r, g, b, a]) in colors
            .samples_mut()
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(&mut alpha)
            .zip(src.samples().as_chunks::<4>().0)
        {
            *coverage = a;
            *color = [r, g, b].map(|c| {
                let a = u16::from(a.max(1));
                ((u16::from(c) * 255 + a / 2) / a).min(255) as u8
            });
        }
        if alpha.iter().any(|&v| v != 255) {
            if let Some(other) = &mask {
                if (other.w, other.h) != (w, h) {
                    return Err(Error::InvalidArgument(
                        "Incompatible transparency layers.".into(),
                    ));
                }
                for (a, &b) in alpha.iter_mut().zip(&other.bytes) {
                    *a = ((u16::from(*a) * u16::from(b) + 127) / 255) as u8;
                }
            }
            mask = Some(Samples {
                w,
                h,
                n: 1,
                bytes: alpha,
            });
        }
        src = colors;
    }
    let mut color = Samples {
        w,
        h,
        n: 3,
        bytes: src.samples().to_vec(),
    };
    if let Some(mask) = &mask
        && (mask.w, mask.h) == (w, h)
    {
        prev_sharpen::extend_colors(color.bytes.as_chunks_mut::<3>().0, &mask.bytes, w);
    }
    Ok(Decoded { color, mask })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_depends_on_page_placement() {
        let mut id = ImageId {
            kind: mupdf::pdf::ImageUse::Picture,
            ordinal: 0,
            size: (640, 320),
            transform: [460.8, 0., 0., 230.4, 0., 0.],
        };
        assert_eq!(scale_for(640, 320, id), 4);
        id.transform = [0., 240., -120., 0., 0., 0.];
        assert_eq!(scale_for(640, 320, id), 2);
        id.transform = [0., 125., -62., 0., 0., 0.];
        assert_eq!(scale_for(640, 320, id), 1);
        assert!(checked(8000, 8000).is_err());
        assert!(checked(0, 1).is_err());
    }
}
