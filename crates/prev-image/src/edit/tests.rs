use super::*;
use image::Rgba;
use std::time::Duration;

/// A 3x2 image whose pixels encode their position in red and green.
fn sample() -> Frame {
    let image = RgbaImage::from_fn(3, 2, |x, y| Rgba([x as u8 * 10, y as u8 * 10, 99, 255]));
    Frame {
        width: 3,
        height: 2,
        pixels: image.into_raw(),
        delay: Duration::ZERO,
    }
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    frame.pixels[offset..offset + 4].try_into().unwrap()
}

fn apply(operations: &[Operation]) -> Frame {
    let mut stack = EditStack::default();
    for operation in operations {
        stack.push(*operation);
    }
    stack.apply(&sample())
}

#[test]
fn rotation_and_flips_move_pixels() {
    let rotated = apply(&[Operation::Rotate(1)]);
    assert_eq!((rotated.width, rotated.height), (2, 3));
    // The bottom-left pixel ends up top-left after a clockwise turn.
    assert_eq!(pixel(&rotated, 0, 0), [0, 10, 99, 255]);
    let flipped = apply(&[Operation::FlipHorizontal]);
    assert_eq!(pixel(&flipped, 0, 0), [20, 0, 99, 255]);
    let flipped = apply(&[Operation::FlipVertical]);
    assert_eq!(pixel(&flipped, 0, 0), [0, 10, 99, 255]);
    let round_trip = apply(&[Operation::Rotate(1), Operation::Rotate(3)]);
    assert_eq!(round_trip, sample());
}

/// Photos of every shape turn as the image library turns them, whether
/// they fit in one square of the copy or are shared among cores.
#[test]
fn photos_stand_upright_for_every_orientation() {
    for (width, height) in [(3, 2), (130, 65), (1300, 900)] {
        let image = RgbaImage::from_fn(width, height, |x, y| {
            Rgba([x as u8, (x >> 8) as u8, y as u8, (y >> 8) as u8 + 100])
        });
        for number in 1..=8 {
            let orientation = Orientation::from_exif(number).unwrap();
            let mut expected = image::DynamicImage::ImageRgba8(image.clone());
            expected.apply_orientation(orientation);
            assert!(
                upright(image.clone(), orientation) == expected.into_rgba8(),
                "{width}x{height}, orientation {number}"
            );
        }
    }
}

#[test]
fn crop_and_resize_change_size() {
    let cropped = apply(&[Operation::Crop(CropRect {
        x: 1,
        y: 1,
        width: 2,
        height: 1,
    })]);
    assert_eq!((cropped.width, cropped.height), (2, 1));
    assert_eq!(pixel(&cropped, 0, 0), [10, 10, 99, 255]);
    let clamped = apply(&[Operation::Crop(CropRect {
        x: 2,
        y: 0,
        width: 50,
        height: 50,
    })]);
    assert_eq!((clamped.width, clamped.height), (1, 2));
    let resized = apply(&[Operation::Resize {
        width: 6,
        height: 4,
    }]);
    assert_eq!((resized.width, resized.height), (6, 4));
}

#[test]
fn a_smaller_copy_keeps_the_colors_beside_clear_dots() {
    let image = RgbaImage::from_fn(12, 4, |x, _| match x {
        0..5 => Rgba([255; 4]),
        _ => Rgba([0; 4]),
    });
    let half = Operation::Resize {
        width: 6,
        height: 2,
    };
    let small = half.apply(image);
    assert!(small.pixels().any(|dot| (1..255).contains(&dot[3])));
    for dot in small.pixels().filter(|dot| dot[3] > 0) {
        assert_eq!(dot.0[..3], [255; 3], "{dot:?}");
    }
}

#[test]
fn output_size_follows_the_operations() {
    let mut stack = EditStack::default();
    stack.push(Operation::Rotate(1));
    stack.push(Operation::Crop(CropRect {
        x: 0,
        y: 0,
        width: 10,
        height: 20,
    }));
    stack.push(Operation::Resize {
        width: 5,
        height: 10,
    });
    assert_eq!(stack.output_size((100, 50)), (5, 10));
    stack.undo();
    assert_eq!(stack.output_size((100, 50)), (10, 20));
}

#[test]
fn default_color_changes_nothing() {
    assert_eq!(apply(&[Operation::Color(ColorAdjust::default())]), sample());
}

#[test]
fn color_controls_move_in_the_right_direction() {
    let gray = |value: u8| Frame {
        width: 1,
        height: 1,
        pixels: vec![value, value, value, 255],
        delay: Duration::ZERO,
    };
    let run = |adjust: ColorAdjust, frame: &Frame| {
        let mut stack = EditStack::default();
        stack.push(Operation::Color(adjust));
        stack.apply(frame)
    };
    let brighter = run(
        ColorAdjust {
            exposure: 1.0,
            ..Default::default()
        },
        &gray(100),
    );
    assert!(brighter.pixels[0] > 120, "{:?}", brighter.pixels);
    let contrast = run(
        ColorAdjust {
            contrast: 0.5,
            ..Default::default()
        },
        &gray(60),
    );
    assert!(contrast.pixels[0] < 60);
    let levels = run(
        ColorAdjust {
            black: 0.2,
            white: 0.8,
            ..Default::default()
        },
        &gray(204),
    );
    assert_eq!(levels.pixels[0], 255, "the white point maps to white");
    let red = Frame {
        width: 1,
        height: 1,
        pixels: vec![200, 40, 40, 255],
        delay: Duration::ZERO,
    };
    let desaturated = run(
        ColorAdjust {
            saturation: 0.0,
            ..Default::default()
        },
        &red,
    );
    assert_eq!(desaturated.pixels[0], desaturated.pixels[1]);
    assert_eq!(desaturated.pixels[1], desaturated.pixels[2]);
    let warm = run(
        ColorAdjust {
            temperature: 1.0,
            ..Default::default()
        },
        &gray(128),
    );
    assert!(
        warm.pixels[0] > warm.pixels[2],
        "warmer means more red than blue"
    );
    assert_eq!(warm.pixels[3], 255, "alpha is untouched");
}

fn sharpen(strength: Strength) -> Option<Sharpen> {
    Some(Sharpen {
        strength,
        ..Default::default()
    })
}

/// A soft edge between two shades, partly see-through.
fn soft_edge() -> Frame {
    let image = RgbaImage::from_fn(96, 64, |x, y| {
        let v = 40. + 180. / (1. + (-(f64::from(x) - 47.5) / 1.6).exp());
        Rgba([v as u8, v as u8, v as u8, if y < 8 { 0 } else { 255 }])
    });
    Frame {
        width: 96,
        height: 64,
        pixels: image.into_raw(),
        delay: Duration::ZERO,
    }
}

/// The largest step from one pixel to the next in the middle row.
fn steepest(frame: &Frame) -> u8 {
    let y = frame.height / 2;
    (1..frame.width)
        .map(|x| pixel(frame, x, y)[0].abs_diff(pixel(frame, x - 1, y)[0]))
        .max()
        .unwrap()
}

#[test]
fn sharpening_is_its_own_undo_step_beside_color_and_never_adds_up() {
    let source = soft_edge();
    let mut stack = EditStack::default();
    let color = ColorAdjust {
        exposure: 0.25,
        sharpness: 0.25,
        ..Default::default()
    };
    stack.set_color(color);
    let before = stack.apply(&source);
    assert!(stack.sharpen(sharpen(Strength::Standard)));
    // The color controls still show what was set there.
    assert_eq!(stack.current_color(), color);
    let once = stack.apply(&source);
    assert_eq!((once.width, once.height), stack.output_size((96, 64)));
    assert_eq!(once.width, 192, "a small picture gets finer pixels");
    // Each step is now half a pixel wide.
    let slope = 2 * u32::from(steepest(&once));
    assert!(
        slope > u32::from(steepest(&before)) * 13 / 10,
        "{slope} {}",
        steepest(&before)
    );
    assert!(!stack.sharpen(sharpen(Strength::Standard)), "nothing new");

    // Another choice replaces the first. It never sharpens it again.
    assert!(stack.sharpen(sharpen(Strength::Max)));
    let most = stack.apply(&source);
    let mut direct = EditStack::default();
    direct.set_color(color);
    direct.sharpen(sharpen(Strength::Max));
    assert!(most != once && most == direct.apply(&source));

    assert!(stack.undo());
    assert!(stack.apply(&source) == once);
    assert!(stack.undo());
    assert!(stack.apply(&source) == before);
    assert!(stack.redo());
    assert!(stack.apply(&source) == once);
    assert!(stack.sharpen(None));
    assert_eq!(stack.sharpening(), None);
    assert!(stack.apply(&source) == before);
    // See-through stays see-through.
    assert_eq!((pixel(&once, 3, 3)[3], pixel(&once, 3, 100)[3]), (0, 255));
}

#[test]
fn a_crop_keeps_its_place_when_the_sharpening_changes_afterwards() {
    let source = soft_edge();
    let mut stack = EditStack::default();
    stack.sharpen(sharpen(Strength::Standard));
    // Made on the finer pixels: 20 of them either side of the edge.
    stack.push(Operation::Crop(CropRect {
        x: 76,
        y: 40,
        width: 40,
        height: 60,
    }));
    let edge = |frame: &Frame| {
        assert_eq!((frame.width, frame.height), (40, 60));
        (0..40).find(|x| pixel(frame, *x, 30)[0] > 130).unwrap()
    };
    assert_eq!(edge(&stack.apply(&source)), 20);
    for later in [
        sharpen(Strength::Strong),
        Some(Sharpen {
            upscale: Upscale::Four,
            ..Default::default()
        }),
        None,
    ] {
        stack.sharpen(later);
        assert_eq!(stack.output_size((96, 64)), (40, 60), "{later:?}");
        assert_eq!(edge(&stack.apply(&source)), 20, "{later:?}");
    }
}

#[test]
fn color_after_sharpening_reuses_it_and_a_newer_edit_stops_it() {
    let source = soft_edge();
    let mut stack = EditStack::default();
    stack.sharpen(sharpen(Strength::Standard));
    let run = |stack: &EditStack, stop: bool, kept: &Sharpened| {
        let stop = AtomicBool::new(stop);
        stack.apply_until(96, 64, &source.pixels, Duration::ZERO, &stop, kept)
    };
    let kept = Sharpened::remembering();
    assert!(run(&stack, true, &kept).is_none(), "stopped");
    assert!(run(&stack, false, &kept).is_some());
    for exposure in [0.1, 0.4] {
        stack.set_color(ColorAdjust {
            exposure,
            ..Default::default()
        });
        // Even when told to stop: there is nothing left to sharpen.
        let quick = run(&stack, true, &kept).expect("remembered");
        assert!(quick == stack.apply(&source));
    }
    // A turn before it is another picture to sharpen.
    let mut turned = EditStack::default();
    turned.push(Operation::Rotate(1));
    turned.sharpen(sharpen(Strength::Standard));
    assert!(run(&turned, true, &kept).is_none());
    assert!(run(&turned, false, &kept).unwrap() == turned.apply(&source));
}

/// A photo-like picture with soft ramps, hard edges and see-through pixels.
fn textured(width: u32, height: u32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let noise = x.wrapping_mul(2_654_435_761).wrapping_add(y * 7919) >> 27;
        let edge = if (x / 9 + y / 7) % 2 == 0 { 60 } else { 0 };
        let alpha = if x % 41 == 0 { 128 } else { 255 };
        Rgba([
            (x / 5 % 150 + edge + noise) as u8,
            (y / 3 % 150 + edge) as u8,
            ((x + y) % 190 + noise) as u8,
            alpha,
        ])
    })
}

#[test]
fn sharpening_shared_among_cores_is_the_same_picture() {
    for (width, height) in [(1, 1), (97, 5), (64, 100), (251, 333)] {
        let mut whole = textured(width, height);
        sharpen_in_bands(&mut whole, 0.8, 1);
        if width > 1 {
            assert!(
                whole != textured(width, height),
                "{width}x{height} was sharpened"
            );
        }
        for bands in [2, 3, 7, 12, 40] {
            let mut banded = textured(width, height);
            sharpen_in_bands(&mut banded, 0.8, bands);
            assert!(banded == whole, "{width}x{height} in {bands} bands");
        }
    }
}

#[test]
fn undo_redo_and_color_sessions() {
    let mut stack = EditStack::default();
    stack.push(Operation::Rotate(1));
    stack.set_color(ColorAdjust {
        exposure: 0.5,
        ..Default::default()
    });
    stack.set_color(ColorAdjust {
        exposure: 1.0,
        ..Default::default()
    });
    assert_eq!(
        stack.operations().len(),
        2,
        "slider steps merge into one edit"
    );
    assert_eq!(stack.current_color().exposure, 1.0);
    assert!(stack.undo());
    assert_eq!(stack.operations(), &[Operation::Rotate(1)]);
    assert!(stack.redo());
    assert!(!stack.redo());
    stack.undo();
    stack.push(Operation::FlipHorizontal);
    assert!(!stack.redo(), "a new edit drops the undone ones");
    assert_eq!(
        stack.operations(),
        &[Operation::Rotate(1), Operation::FlipHorizontal]
    );
}
