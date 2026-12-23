//! Camera RAW through rawler: decode the sensor data, develop it to linear
//! light with demosaicing, white balance and camera calibration, then give
//! it the camera's own look with a tone curve matched to the JPEG preview
//! the camera embeds in the file.

use std::sync::Arc;

use image::metadata::Orientation;
use image::{GenericImageView, RgbaImage, SubImage};
use rawler::decoders::RawDecodeParams;
use rawler::imgop::develop::{Intermediate, ProcessingStep, RawDevelop};
use rawler::rawsource::RawSource;

use super::tone::ToneCurve;
use crate::decode::{DecodeError, Decoded, upright};
use crate::srgb_encode;

/// Pixels sampled from each image to build the histograms.
const SAMPLES: usize = 1 << 20;

/// Whether the bytes hold what a camera's sensor saw. The camera's name is
/// not enough: a TIFF made from a Canon photo still has it.
pub fn is_raw(bytes: &[u8]) -> bool {
    rawler::decode_dummy(&RawSource::new_from_slice(bytes)).is_ok()
}

pub fn decode(bytes: Vec<u8>) -> Result<Decoded, DecodeError> {
    let invalid = |error: rawler::RawlerError| DecodeError::Invalid(error.to_string());
    let source = RawSource::new_from_shared_vec(Arc::new(bytes));
    if rawler::get_decoder(&source).is_err() {
        return Err(DecodeError::Unsupported(crate::ImageFormat::Raw));
    }
    let params = RawDecodeParams { image_index: 0 };
    let raw = rawler::decode(&source, &params).map_err(invalid)?;
    // Everything but the final sRGB encoding: the curve does that.
    let linear = RawDevelop::new_with(&[
        ProcessingStep::Rescale,
        ProcessingStep::Demosaic,
        ProcessingStep::FujiRotate,
        ProcessingStep::CropActiveArea,
        ProcessingStep::WhiteBalance,
        ProcessingStep::Calibrate,
        ProcessingStep::CropDefault,
    ])
    .develop_intermediate(&raw)
    .map_err(invalid)?;
    let orientation = orientation(raw.orientation);
    drop(raw);
    let (width, height, pixels) = match linear {
        Intermediate::ThreeColor(pixels) => (pixels.width, pixels.height, pixels.data),
        Intermediate::Monochrome(pixels) => (
            pixels.width,
            pixels.height,
            pixels.data.into_iter().map(|value| [value; 3]).collect(),
        ),
        Intermediate::FourColor(_) => {
            return Err(DecodeError::Invalid(
                "four color sensors are not supported".into(),
            ));
        }
    };
    let curves = camera_preview(&source, &params)
        .and_then(|preview| {
            let step = step(pixels.len());
            let pixels: Vec<_> = pixels.iter().step_by(step).copied().collect();
            matched_curves(&pixels, &preview)
        })
        .unwrap_or_else(|| {
            [
                ToneCurve::standard(),
                ToneCurve::standard(),
                ToneCurve::standard(),
            ]
        });
    let mut rgba = vec![0; pixels.len() * 4];
    let band = pixels
        .len()
        .div_ceil(crate::threads_for(pixels.len()))
        .max(1);
    std::thread::scope(|scope| {
        for (from, to) in pixels.chunks(band).zip(rgba.chunks_mut(band * 4)) {
            let curves = &curves;
            scope.spawn(move || {
                for (pixel, out) in from.iter().zip(to.as_chunks_mut::<4>().0) {
                    let [red, green, blue] = [0, 1, 2].map(|channel| {
                        (curves[channel].at(srgb_encode(pixel[channel])) * 255.0 + 0.5) as u8
                    });
                    *out = [red, green, blue, 255];
                }
            });
        }
    });
    drop(pixels);
    let image = RgbaImage::from_raw(width as u32, height as u32, rgba)
        .ok_or_else(|| DecodeError::Invalid("developed image has an unexpected size".into()))?;
    Ok(Decoded {
        frames: vec![upright(super::whole(image), orientation)],
        display_profile: None,
    })
}

/// A curve per channel, each matching the channel's histogram to the
/// camera's: they carry the camera's brightness, contrast and color
/// balance. Measured against the camera JPEGs of sample files, this comes
/// closer than one curve for all channels or a brightness curve alone.
fn matched_curves(raw: &[[f32; 3]], camera: &[[u8; 3]]) -> Option<[ToneCurve; 3]> {
    let curve = |channel: usize| {
        ToneCurve::matched_channel(
            raw.iter().map(|pixel| pixel[channel]),
            camera.iter().map(|pixel| pixel[channel]),
        )
    };
    Some([curve(0)?, curve(1)?, curve(2)?])
}

/// Which of so many pixels to take, every nth, for about `SAMPLES` of them.
fn step(count: usize) -> usize {
    (count / SAMPLES).max(1)
}

/// Pixels of the larger JPEG the camera stored with the RAW, without black
/// bars around it.
fn camera_preview(source: &RawSource, params: &RawDecodeParams) -> Option<Vec<[u8; 3]>> {
    let decoder = rawler::get_decoder(source).ok()?;
    let preview = [
        decoder.preview_image(source, params),
        decoder.thumbnail_image(source, params),
    ]
    .into_iter()
    .filter_map(|image| image.ok().flatten())
    .max_by_key(|image| u64::from(image.width()) * u64::from(image.height()))?
    .into_rgb8();
    let image = trim_black_bars(&preview);
    let (width, height) = image.dimensions();
    let count = width as usize * height as usize;
    // Tiny thumbnails say little about the curve.
    (count >= 160 * 120).then(|| {
        (0..count)
            .step_by(step(count))
            .map(|at| image.get_pixel(at as u32 % width, at as u32 / width).0)
            .collect()
    })
}

/// Crops rows and columns along the edges that are all but black, which
/// some cameras add to fit a preview to the screen's shape.
fn trim_black_bars(image: &image::RgbImage) -> SubImage<&image::RgbImage> {
    let dark = |pixel: &image::Rgb<u8>| pixel.0.iter().all(|channel| *channel < 12);
    let (width, height) = image.dimensions();
    let row_dark = |y: u32| (0..width).all(|x| dark(image.get_pixel(x, y)));
    let column_dark =
        |x: u32, top: u32, bottom: u32| (top..bottom).all(|y| dark(image.get_pixel(x, y)));
    let mut top = 0;
    while top < height / 3 && row_dark(top) {
        top += 1;
    }
    let mut bottom = height;
    while bottom > height * 2 / 3 && row_dark(bottom - 1) {
        bottom -= 1;
    }
    let mut left = 0;
    while left < width / 3 && column_dark(left, top, bottom) {
        left += 1;
    }
    let mut right = width;
    while right > width * 2 / 3 && column_dark(right - 1, top, bottom) {
        right -= 1;
    }
    image.view(left, top, right - left, bottom - top)
}

fn orientation(orientation: rawler::Orientation) -> Orientation {
    use rawler::Orientation as Raw;
    match orientation {
        Raw::Normal | Raw::Unknown => Orientation::NoTransforms,
        Raw::HorizontalFlip => Orientation::FlipHorizontal,
        Raw::Rotate180 => Orientation::Rotate180,
        Raw::VerticalFlip => Orientation::FlipVertical,
        Raw::Transpose => Orientation::Rotate90FlipH,
        Raw::Rotate90 => Orientation::Rotate90,
        Raw::Transverse => Orientation::Rotate270FlipH,
        Raw::Rotate270 => Orientation::Rotate270,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_is_an_error() {
        assert!(matches!(
            decode(b"II*\0 not really a raw file".to_vec()),
            Err(DecodeError::Unsupported(_))
        ));
    }

    #[test]
    fn matched_curves_take_on_the_camera_color_balance() {
        // A RAW with a blue cast, and a camera JPEG of the same gray ramp
        // rendered neutral: after the curves, the channels agree.
        let raw: Vec<[f32; 3]> = (0..10_000)
            .map(|index| {
                let value = (index % 500) as f32 / 499.0 * 0.8;
                [value * 0.8, value, value * 1.2]
            })
            .collect();
        let camera: Vec<[u8; 3]> = raw
            .iter()
            .map(|pixel| {
                let byte = (srgb_encode(pixel[1]) * 255.0).round() as u8;
                [byte; 3]
            })
            .collect();
        let curves = matched_curves(&raw, &camera).unwrap();
        for pixel in raw.iter().step_by(97) {
            let out = [0, 1, 2].map(|channel| curves[channel].at(srgb_encode(pixel[channel])));
            assert!((out[0] - out[2]).abs() < 0.04, "{out:?} for {pixel:?}");
        }
    }

    #[test]
    fn black_bars_are_trimmed() {
        let mut image = image::RgbImage::from_pixel(100, 60, image::Rgb([0, 0, 0]));
        for y in 10..50 {
            for x in 0..100 {
                image.put_pixel(x, y, image::Rgb([200, 120, 40]));
            }
        }
        let trimmed = trim_black_bars(&image);
        assert_eq!(trimmed.dimensions(), (100, 40));
    }
}
